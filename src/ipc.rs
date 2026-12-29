//! Secure cross-platform single-instance IPC for NotepadRS.
//!
//! - On Unix, prefers an owner-only (`0o600`) Unix domain socket inside the `0o700`
//!   `<data_dir>` directory so the OS kernel blocks connections from other local users
//!   at the filesystem boundary, falling back to loopback TCP (`127.0.0.1:0`) if the
//!   socket path exceeds the platform `sun_path` limit or the filesystem disallows sockets.
//! - On Windows (and Unix fallback), uses an ephemeral loopback TCP listener (`127.0.0.1:0`).
//! - In all modes, requests must authenticate with a per-session 256-bit CSPRNG token stored
//!   in `<data_dir>/instance.lock` (`0o600`), connections are handled concurrently up to a
//!   strict cap so a stalled client cannot block legitimate handoffs, and token buffers are
//!   zeroized after use.

use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::fs_util::{atomic_write_private, ensure_private_dir, read_regular_file_bounded};

const INSTANCE_LOCK_FILE: &str = "instance.lock";
#[cfg(unix)]
const INSTANCE_SOCK_FILE: &str = "instance.sock";
#[cfg(unix)]
const MAX_UNIX_SOCK_PATH_BYTES: usize = 96;
const MAX_LOCK_BYTES: u64 = 4 * 1024;
const MAX_IPC_REQUEST_BYTES: u64 = 64 * 1024;
const MAX_PATHS_PER_REQUEST: usize = 64;
const MAX_CONCURRENT_IPC_CONNS: usize = 4;
const IPC_IO_TIMEOUT: Duration = Duration::from_millis(750);

type WakeupHook = Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;

struct ZeroizingToken(String);

impl Drop for ZeroizingToken {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InstanceLock {
    #[serde(default)]
    port: u16,
    #[serde(default)]
    unix_socket: Option<String>,
    token: String,
    pid: u32,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OpenPathsRequest {
    token: String,
    paths: Vec<String>,
}

impl Drop for OpenPathsRequest {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

struct ActiveConnGuard(Arc<AtomicUsize>);

impl ActiveConnGuard {
    fn try_acquire(counter: &Arc<AtomicUsize>) -> Option<Self> {
        let mut cur = counter.load(Ordering::Acquire);
        loop {
            if cur >= MAX_CONCURRENT_IPC_CONNS {
                return None;
            }
            match counter.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(Self(Arc::clone(counter))),
                Err(next) => cur = next,
            }
        }
    }
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Active primary-instance IPC guard. Cleans up `instance.lock` (and `instance.sock`) on drop
/// if still owned by this instance.
pub struct SingleInstanceServer {
    lock_path: PathBuf,
    sock_path: Option<PathBuf>,
    token: String,
    on_request: WakeupHook,
    pub rx: mpsc::Receiver<Vec<PathBuf>>,
}

impl SingleInstanceServer {
    /// Registers an optional callback invoked on the IPC handler thread immediately after
    /// authenticated paths are queued (e.g., `ctx.request_repaint()`), avoiding idle polling.
    pub fn set_on_request<F>(&self, callback: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        if let Ok(mut guard) = self.on_request.lock() {
            *guard = Some(Box::new(callback));
        }
    }
}

impl Drop for SingleInstanceServer {
    fn drop(&mut self) {
        if let Ok(mut bytes) = read_regular_file_bounded(&self.lock_path, MAX_LOCK_BYTES) {
            let owned = serde_json::from_slice::<InstanceLock>(&bytes)
                .map(|lock| constant_time_eq(lock.token.as_bytes(), self.token.as_bytes()))
                .unwrap_or(false);
            bytes.zeroize();
            if owned {
                let _ = fs::remove_file(&self.lock_path);
                if let Some(ref sp) = self.sock_path {
                    if let Ok(meta) = fs::symlink_metadata(sp) {
                        if !meta.file_type().is_symlink() {
                            let _ = fs::remove_file(sp);
                        }
                    }
                }
            }
        }
        self.token.zeroize();
    }
}

/// Attempts to forward `paths` to an already-running NotepadRS instance rooted at `data_dir`.
/// Returns `true` if a live instance authenticated and accepted the handoff (caller should exit).
pub fn try_forward_to_existing(data_dir: &Path, paths: &[PathBuf]) -> bool {
    let lock_path = data_dir.join(INSTANCE_LOCK_FILE);
    let Ok(mut bytes) = read_regular_file_bounded(&lock_path, MAX_LOCK_BYTES) else {
        return false;
    };
    let parsed = serde_json::from_slice::<InstanceLock>(&bytes);
    bytes.zeroize();
    let Ok(lock) = parsed else {
        return false;
    };
    if lock.token.len() != 64 {
        return false;
    }

    let abs_paths: Vec<String> = paths
        .iter()
        .take(MAX_PATHS_PER_REQUEST)
        .map(|p| {
            let resolved = if p.is_absolute() {
                p.clone()
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(p))
                    .unwrap_or_else(|_| p.clone())
            };
            resolved.to_string_lossy().into_owned()
        })
        .collect();

    let req = OpenPathsRequest {
        token: lock.token.clone(),
        paths: abs_paths,
    };
    let Ok(mut payload) = serde_json::to_vec(&req) else {
        return false;
    };
    if (payload.len() as u64) > MAX_IPC_REQUEST_BYTES {
        payload.zeroize();
        return false;
    }

    #[cfg(unix)]
    if lock.unix_socket.as_deref() == Some(INSTANCE_SOCK_FILE) {
        let sock_path = data_dir.join(INSTANCE_SOCK_FILE);
        if let Ok(meta) = fs::symlink_metadata(&sock_path) {
            if !meta.file_type().is_symlink() {
                if let Ok(mut stream) = UnixStream::connect(&sock_path) {
                    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));
                    let ok = send_and_read_ack(&mut stream, &payload, |s| {
                        let _ = s.shutdown(Shutdown::Write);
                    });
                    payload.zeroize();
                    return ok;
                }
            }
        }
    }

    if lock.port == 0 {
        payload.zeroize();
        return false;
    }

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), lock.port);
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        payload.zeroize();
        return false;
    };
    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));
    let ok = send_and_read_ack(&mut stream, &payload, |s| {
        let _ = s.shutdown(Shutdown::Write);
    });
    payload.zeroize();
    ok
}

fn send_and_read_ack<S: Read + Write>(
    stream: &mut S,
    payload: &[u8],
    shutdown_write: impl FnOnce(&mut S),
) -> bool {
    if stream.write_all(payload).is_err() {
        return false;
    }
    shutdown_write(stream);
    let mut ack = [0u8; 4];
    matches!(stream.read(&mut ack), Ok(n) if n >= 2 && &ack[..2] == b"OK")
}

#[cfg(unix)]
fn try_bind_unix_socket(data_dir: &Path) -> Option<(UnixListener, PathBuf)> {
    use std::os::unix::fs::PermissionsExt;

    ensure_private_dir(data_dir).ok()?;
    let sock_path = data_dir.join(INSTANCE_SOCK_FILE);
    if sock_path.as_os_str().len() > MAX_UNIX_SOCK_PATH_BYTES {
        return None;
    }
    if let Ok(meta) = fs::symlink_metadata(&sock_path) {
        if meta.file_type().is_symlink() {
            return None;
        }
        let _ = fs::remove_file(&sock_path);
    }
    let listener = UnixListener::bind(&sock_path).ok()?;
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
    Some((listener, sock_path))
}

/// Starts the primary-instance IPC listener (owner-only Unix domain socket on Unix with
/// automatic loopback TCP fallback) and atomically writes `instance.lock` (`0o600`).
pub fn start_server(data_dir: &Path) -> std::io::Result<SingleInstanceServer> {
    let mut raw_token = [0u8; 32];
    getrandom::fill(&mut raw_token)
        .map_err(|e| std::io::Error::other(format!("CSPRNG failed: {e}")))?;
    let token = hex::encode(raw_token);
    raw_token.zeroize();

    ensure_private_dir(data_dir)?;

    let (tx, rx) = mpsc::channel();
    let on_request: WakeupHook = Arc::new(Mutex::new(None));
    let expected_token = Arc::new(ZeroizingToken(token.clone()));
    let active_conns = Arc::new(AtomicUsize::new(0));
    let shutdown_flag = Arc::new(AtomicBool::new(false));

    #[cfg(unix)]
    let unix_bound = try_bind_unix_socket(data_dir);

    #[cfg(unix)]
    let (lock, sock_path) = if let Some((listener, sock_path)) = unix_bound {
        let lock = InstanceLock {
            port: 0,
            unix_socket: Some(INSTANCE_SOCK_FILE.to_owned()),
            token: token.clone(),
            pid: std::process::id(),
        };
        let hook_clone = Arc::clone(&on_request);
        let tok_clone = Arc::clone(&expected_token);
        let conns_clone = Arc::clone(&active_conns);
        let shut_clone = Arc::clone(&shutdown_flag);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if shut_clone.load(Ordering::Acquire) {
                    break;
                }
                let Some(guard) = ActiveConnGuard::try_acquire(&conns_clone) else {
                    drop(stream);
                    continue;
                };
                let tx_c = tx.clone();
                let hook_c = Arc::clone(&hook_clone);
                let tok_c = Arc::clone(&tok_clone);
                let shut_c = Arc::clone(&shut_clone);
                std::thread::spawn(move || {
                    let _guard = guard;
                    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));
                    if !handle_client_stream(stream, &tok_c.0, &tx_c, &hook_c) {
                        shut_c.store(true, Ordering::Release);
                    }
                });
            }
        });
        (lock, Some(sock_path))
    } else {
        let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
        let port = listener.local_addr()?.port();
        let lock = InstanceLock {
            port,
            unix_socket: None,
            token: token.clone(),
            pid: std::process::id(),
        };
        spawn_tcp_accept_loop(
            listener,
            tx,
            Arc::clone(&on_request),
            expected_token,
            active_conns,
            shutdown_flag,
        );
        (lock, None)
    };

    #[cfg(not(unix))]
    let (lock, sock_path) = {
        let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
        let port = listener.local_addr()?.port();
        let lock = InstanceLock {
            port,
            unix_socket: None,
            token: token.clone(),
            pid: std::process::id(),
        };
        spawn_tcp_accept_loop(
            listener,
            tx,
            Arc::clone(&on_request),
            expected_token,
            active_conns,
            shutdown_flag,
        );
        (lock, None)
    };

    let mut lock_json = serde_json::to_vec_pretty(&lock)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let lock_path = data_dir.join(INSTANCE_LOCK_FILE);
    let write_res = atomic_write_private(&lock_path, &lock_json);
    lock_json.zeroize();
    write_res?;

    Ok(SingleInstanceServer {
        lock_path,
        sock_path,
        token,
        on_request,
        rx,
    })
}

fn spawn_tcp_accept_loop(
    listener: TcpListener,
    tx: mpsc::Sender<Vec<PathBuf>>,
    on_request: WakeupHook,
    expected_token: Arc<ZeroizingToken>,
    active_conns: Arc<AtomicUsize>,
    shutdown_flag: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if shutdown_flag.load(Ordering::Acquire) {
                break;
            }
            let Some(guard) = ActiveConnGuard::try_acquire(&active_conns) else {
                drop(stream);
                continue;
            };
            let tx_c = tx.clone();
            let hook_c = Arc::clone(&on_request);
            let tok_c = Arc::clone(&expected_token);
            let shut_c = Arc::clone(&shutdown_flag);
            std::thread::spawn(move || {
                let _guard = guard;
                let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));
                if !handle_client_stream(stream, &tok_c.0, &tx_c, &hook_c) {
                    shut_c.store(true, Ordering::Release);
                }
            });
        }
    });
}

/// Handles one incoming IPC stream. Returns `false` if the receiver side has closed.
fn handle_client_stream<S: Read + Write>(
    mut stream: S,
    expected_token: &str,
    tx: &mpsc::Sender<Vec<PathBuf>>,
    on_request: &WakeupHook,
) -> bool {
    let mut buf = Vec::new();
    let read_res = Read::by_ref(&mut stream)
        .take(MAX_IPC_REQUEST_BYTES + 1)
        .read_to_end(&mut buf);
    if read_res.is_err() {
        buf.zeroize();
        return true;
    }
    if (buf.len() as u64) > MAX_IPC_REQUEST_BYTES {
        buf.zeroize();
        let _ = stream.write_all(b"ERR");
        return true;
    }

    let parsed = serde_json::from_slice::<OpenPathsRequest>(&buf);
    buf.zeroize();
    let Ok(req) = parsed else {
        let _ = stream.write_all(b"ERR");
        return true;
    };
    if !constant_time_eq(req.token.as_bytes(), expected_token.as_bytes()) {
        let _ = stream.write_all(b"NO");
        return true;
    }

    let paths: Vec<PathBuf> = req
        .paths
        .iter()
        .take(MAX_PATHS_PER_REQUEST)
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .map(PathBuf::from)
        .collect();

    if tx.send(paths).is_ok() {
        if let Ok(guard) = on_request.lock() {
            if let Some(cb) = guard.as_ref() {
                cb();
            }
        }
        let _ = stream.write_all(b"OK");
        true
    } else {
        false
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn connect_test_client(_data_dir: &Path, lock: &InstanceLock) -> Box<dyn ReadWriteShutdown> {
        #[cfg(unix)]
        if lock.unix_socket.as_deref() == Some(INSTANCE_SOCK_FILE) {
            let s = UnixStream::connect(_data_dir.join(INSTANCE_SOCK_FILE)).unwrap();
            return Box::new(s);
        }
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), lock.port);
        Box::new(TcpStream::connect(addr).unwrap())
    }

    trait ReadWriteShutdown: Read + Write {
        fn shutdown_write(&mut self);
    }

    impl ReadWriteShutdown for TcpStream {
        fn shutdown_write(&mut self) {
            let _ = self.shutdown(Shutdown::Write);
        }
    }

    #[cfg(unix)]
    impl ReadWriteShutdown for UnixStream {
        fn shutdown_write(&mut self) {
            let _ = self.shutdown(Shutdown::Write);
        }
    }

    #[test]
    fn forwards_paths_with_valid_token_and_rejects_wrong_token_or_oversized() {
        let dir = tempdir().unwrap();
        let server = start_server(dir.path()).unwrap();
        let wakeups = Arc::new(AtomicUsize::new(0));
        let wakeups_clone = Arc::clone(&wakeups);
        server.set_on_request(move || {
            wakeups_clone.fetch_add(1, Ordering::SeqCst);
        });

        // 1. Valid client handoff succeeds, delivers paths, and invokes wakeup callback.
        let sample = dir.path().join("hello.rs");
        assert!(try_forward_to_existing(
            dir.path(),
            std::slice::from_ref(&sample)
        ));
        let received = server.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(received, vec![sample]);
        assert_eq!(wakeups.load(Ordering::SeqCst), 1);

        // 2. Attacker with wrong token is rejected and nothing is sent to app.
        let lock_bytes = fs::read(dir.path().join(INSTANCE_LOCK_FILE)).unwrap();
        let lock: InstanceLock = serde_json::from_slice(&lock_bytes).unwrap();

        let mut bad_stream = connect_test_client(dir.path(), &lock);
        let bad_payload = serde_json::to_vec(&OpenPathsRequest {
            token: "0".repeat(64),
            paths: vec!["/etc/passwd".to_owned()],
        })
        .unwrap();
        bad_stream.write_all(&bad_payload).unwrap();
        bad_stream.shutdown_write();
        let mut resp = [0u8; 8];
        let n = bad_stream.read(&mut resp).unwrap();
        assert_eq!(&resp[..n], b"NO");
        assert!(server.rx.try_recv().is_err());
        assert_eq!(wakeups.load(Ordering::SeqCst), 1);

        // 3. Oversized payload (>64 KB) is rejected without allocating unbounded memory.
        let mut big_stream = connect_test_client(dir.path(), &lock);
        let _ = big_stream.write_all(&vec![b'A'; (MAX_IPC_REQUEST_BYTES as usize) + 128]);
        big_stream.shutdown_write();
        let mut resp2 = [0u8; 8];
        let n2 = big_stream.read(&mut resp2).unwrap_or(0);
        assert_ne!(&resp2[..n2], b"OK");
        assert!(server.rx.try_recv().is_err());

        // 4. Stalled client holding a connection open does NOT block a legitimate handoff!
        let _stalled = connect_test_client(dir.path(), &lock);
        let sample2 = dir.path().join("concurrent.rs");
        assert!(try_forward_to_existing(
            dir.path(),
            std::slice::from_ref(&sample2)
        ));
        let received2 = server.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(received2, vec![sample2]);

        // 5. Stale lockfile recovers cleanly when no server is listening.
        drop(server);
        assert!(!dir.path().join(INSTANCE_LOCK_FILE).exists());
        #[cfg(unix)]
        assert!(!dir.path().join(INSTANCE_SOCK_FILE).exists());
        let stale = InstanceLock {
            port: 1,
            unix_socket: None,
            token: "f".repeat(64),
            pid: 999_999,
        };
        fs::write(
            dir.path().join(INSTANCE_LOCK_FILE),
            serde_json::to_vec(&stale).unwrap(),
        )
        .unwrap();
        assert!(!try_forward_to_existing(dir.path(), &[]));
    }
}
