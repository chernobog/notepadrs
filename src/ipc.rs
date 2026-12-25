//! Secure cross-platform single-instance IPC for NotepadRS.
//!
//! Uses an ephemeral loopback TCP listener (`127.0.0.1:0`) authenticated with a
//! per-session 256-bit CSPRNG token stored in `<data_dir>/instance.lock` with
//! owner-only (`0o600`) permissions on Unix. No external crates or `unsafe` code
//! are needed, and other OS users cannot authenticate to the running instance.

use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::fs_util::{atomic_write_private, read_regular_file_bounded};

const INSTANCE_LOCK_FILE: &str = "instance.lock";
const MAX_LOCK_BYTES: u64 = 4 * 1024;
const MAX_IPC_REQUEST_BYTES: u64 = 64 * 1024;
const MAX_PATHS_PER_REQUEST: usize = 64;
const IPC_IO_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InstanceLock {
    port: u16,
    token: String,
    pid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OpenPathsRequest {
    token: String,
    paths: Vec<String>,
}

/// Active primary-instance IPC guard. Cleans up `instance.lock` on drop if still owned.
pub struct SingleInstanceServer {
    lock_path: PathBuf,
    token: String,
    pub rx: mpsc::Receiver<Vec<PathBuf>>,
}

impl Drop for SingleInstanceServer {
    fn drop(&mut self) {
        if let Ok(bytes) = read_regular_file_bounded(&self.lock_path, MAX_LOCK_BYTES) {
            if let Ok(lock) = serde_json::from_slice::<InstanceLock>(&bytes) {
                if constant_time_eq(lock.token.as_bytes(), self.token.as_bytes()) {
                    let _ = fs::remove_file(&self.lock_path);
                }
            }
        }
    }
}

/// Attempts to forward `paths` to an already-running NotepadRS instance rooted at `data_dir`.
/// Returns `true` if a live instance authenticated and accepted the handoff (caller should exit).
pub fn try_forward_to_existing(data_dir: &Path, paths: &[PathBuf]) -> bool {
    let lock_path = data_dir.join(INSTANCE_LOCK_FILE);
    let Ok(bytes) = read_regular_file_bounded(&lock_path, MAX_LOCK_BYTES) else {
        return false;
    };
    let Ok(lock) = serde_json::from_slice::<InstanceLock>(&bytes) else {
        return false;
    };
    if lock.port == 0 || lock.token.len() != 64 {
        return false;
    }

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), lock.port);
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));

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
        token: lock.token,
        paths: abs_paths,
    };
    let Ok(payload) = serde_json::to_vec(&req) else {
        return false;
    };
    if (payload.len() as u64) > MAX_IPC_REQUEST_BYTES {
        return false;
    }

    if stream.write_all(&payload).is_err() {
        return false;
    }
    let _ = stream.shutdown(std::net::Shutdown::Write);

    let mut ack = [0u8; 4];
    matches!(stream.read(&mut ack), Ok(n) if n >= 2 && &ack[..2] == b"OK")
}

/// Starts the primary-instance loopback IPC listener and atomically writes `instance.lock` (`0o600`).
pub fn start_server(data_dir: &Path) -> std::io::Result<SingleInstanceServer> {
    let mut raw_token = [0u8; 32];
    getrandom::fill(&mut raw_token)
        .map_err(|e| std::io::Error::other(format!("CSPRNG failed: {e}")))?;
    let token = hex::encode(raw_token);

    let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
    let port = listener.local_addr()?.port();

    let lock = InstanceLock {
        port,
        token: token.clone(),
        pid: std::process::id(),
    };
    let lock_json = serde_json::to_vec_pretty(&lock)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let lock_path = data_dir.join(INSTANCE_LOCK_FILE);
    atomic_write_private(&lock_path, &lock_json)?;

    let (tx, rx) = mpsc::channel();
    let expected_token = token.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            handle_client(stream, &expected_token, &tx);
        }
    });

    Ok(SingleInstanceServer {
        lock_path,
        token,
        rx,
    })
}

fn handle_client(mut stream: TcpStream, expected_token: &str, tx: &mpsc::Sender<Vec<PathBuf>>) {
    let _ = stream.set_read_timeout(Some(IPC_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IPC_IO_TIMEOUT));

    let mut buf = Vec::new();
    let Ok(_) = Read::by_ref(&mut stream)
        .take(MAX_IPC_REQUEST_BYTES + 1)
        .read_to_end(&mut buf)
    else {
        return;
    };
    if (buf.len() as u64) > MAX_IPC_REQUEST_BYTES {
        let _ = stream.write_all(b"ERR");
        return;
    }

    let Ok(req) = serde_json::from_slice::<OpenPathsRequest>(&buf) else {
        let _ = stream.write_all(b"ERR");
        return;
    };
    if !constant_time_eq(req.token.as_bytes(), expected_token.as_bytes()) {
        let _ = stream.write_all(b"NO");
        return;
    }

    let paths: Vec<PathBuf> = req
        .paths
        .into_iter()
        .take(MAX_PATHS_PER_REQUEST)
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .map(PathBuf::from)
        .collect();

    if tx.send(paths).is_ok() {
        let _ = stream.write_all(b"OK");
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

    #[test]
    fn forwards_paths_with_valid_token_and_rejects_wrong_token_or_oversized() {
        let dir = tempdir().unwrap();
        let server = start_server(dir.path()).unwrap();

        // 1. Valid client handoff succeeds and delivers paths.
        let sample = dir.path().join("hello.rs");
        assert!(try_forward_to_existing(
            dir.path(),
            std::slice::from_ref(&sample)
        ));
        let received = server.rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(received, vec![sample]);

        // 2. Attacker with wrong token is rejected and nothing is sent to app.
        let lock_bytes = fs::read(dir.path().join(INSTANCE_LOCK_FILE)).unwrap();
        let lock: InstanceLock = serde_json::from_slice(&lock_bytes).unwrap();
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), lock.port);

        let mut bad_stream = TcpStream::connect(addr).unwrap();
        let bad_payload = serde_json::to_vec(&OpenPathsRequest {
            token: "0".repeat(64),
            paths: vec!["/etc/passwd".to_owned()],
        })
        .unwrap();
        bad_stream.write_all(&bad_payload).unwrap();
        let _ = bad_stream.shutdown(std::net::Shutdown::Write);
        let mut resp = [0u8; 8];
        let n = bad_stream.read(&mut resp).unwrap();
        assert_eq!(&resp[..n], b"NO");
        assert!(server.rx.try_recv().is_err());

        // 3. Oversized payload (>64 KB) is rejected without allocating unbounded memory.
        let mut big_stream = TcpStream::connect(addr).unwrap();
        let _ = big_stream.write_all(&vec![b'A'; (MAX_IPC_REQUEST_BYTES as usize) + 128]);
        let _ = big_stream.shutdown(std::net::Shutdown::Write);
        let mut resp2 = [0u8; 8];
        let n2 = big_stream.read(&mut resp2).unwrap_or(0);
        assert_ne!(&resp2[..n2], b"OK");
        assert!(server.rx.try_recv().is_err());

        // 4. Stale lockfile recovers cleanly when no server is listening.
        drop(server);
        assert!(!dir.path().join(INSTANCE_LOCK_FILE).exists());
        let stale = InstanceLock {
            port: 1,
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
