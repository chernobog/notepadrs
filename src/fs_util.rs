use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// Ensures `dir` exists and restricts its permissions to owner-only (`0o700`) on Unix.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Atomically writes `data` to `path` using a unique `create_new` sibling temp file
/// with owner-only (`0o600`) permissions on Unix, preventing symlink races and
/// world-readable temporary files.
pub fn atomic_write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    ensure_private_dir(parent)?;

    // Reject writing directly over a symlink target.
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "refusing to overwrite symlink",
            ));
        }
    }

    let tmp_path = unique_temp_path(path)?;
    let write_res = (|| -> io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp_path)?;
        file.write_all(data)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

/// Atomically writes `data` to a user workspace file at `path` using a CSPRNG `create_new`
/// sibling temp file, refusing to overwrite symlinks and preserving existing Unix file mode
/// without changing the parent directory's permissions.
pub fn atomic_write_regular_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let existing_perms = match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "refusing to overwrite symlink",
                ));
            }
            if !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "target is not a regular file",
                ));
            }
            Some(meta.permissions())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };

    let tmp_path = unique_temp_path(path)?;
    let write_res = (|| -> io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        let mut file = opts.open(&tmp_path)?;
        file.write_all(data)?;
        file.sync_all()?;
        if let Some(perms) = existing_perms {
            let _ = fs::set_permissions(&tmp_path, perms);
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

/// Atomically creates a brand-new private file (`0o600` on Unix) without following symlinks
/// or overwriting an existing file (used for Ed25519 private key generation).
pub fn create_new_private_file(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

/// Reads a regular file up to `max_bytes`, rejecting symlinks, non-regular files,
/// and files exceeding `max_bytes` (including TOCTOU size growth during read).
pub fn read_regular_file_bounded(path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to follow symlink: {}", path.display()),
        ));
    }
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a regular file: {}", path.display()),
        ));
    }
    if meta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file exceeds maximum allowed size ({} > {} bytes)",
                meta.len(),
                max_bytes
            ),
        ));
    }

    let file = File::open(path)?;
    let mut buf = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file grew past maximum allowed size ({max_bytes} bytes)"),
        ));
    }
    Ok(buf)
}

/// Validates that `name` is a single safe filename component with no path separators,
/// traversal (`..`/`.`), control characters, or Windows-reserved tricks.
pub fn is_safe_single_filename(name: &str) -> bool {
    if name.is_empty() || name.len() > 255 || name == "." || name == ".." {
        return false;
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return false;
    }
    if name.chars().any(|c| c.is_control()) {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn unique_temp_path(target: &Path) -> io::Result<PathBuf> {
    let mut rand_bytes = [0u8; 8];
    getrandom::fill(&mut rand_bytes)
        .map_err(|e| io::Error::other(format!("CSPRNG failed: {e}")))?;
    let suffix = hex::encode(rand_bytes);
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    Ok(target.with_file_name(format!(".{file_name}.{suffix}.tmp")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn validates_single_filenames_strictly() {
        assert!(is_safe_single_filename("notes.md"));
        assert!(is_safe_single_filename("tab_42.txt"));
        assert!(!is_safe_single_filename(""));
        assert!(!is_safe_single_filename("."));
        assert!(!is_safe_single_filename(".."));
        assert!(!is_safe_single_filename("../secret.txt"));
        assert!(!is_safe_single_filename("sub/file.md"));
        assert!(!is_safe_single_filename(r"sub\file.md"));
        assert!(!is_safe_single_filename("bad\nname.md"));
    }

    #[test]
    fn read_regular_file_bounded_rejects_oversized_and_symlinks() {
        let dir = tempdir().unwrap();
        let big = dir.path().join("big.bin");
        fs::write(&big, vec![b'a'; 1024]).unwrap();
        assert!(read_regular_file_bounded(&big, 512).is_err());
        assert_eq!(read_regular_file_bounded(&big, 1024).unwrap().len(), 1024);

        #[cfg(unix)]
        {
            let link = dir.path().join("link.bin");
            std::os::unix::fs::symlink(&big, &link).unwrap();
            assert!(read_regular_file_bounded(&link, 4096).is_err());
        }
    }
}
