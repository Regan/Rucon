//! Atomic file replacement with Windows sharing/access rename retries
//! to ride out transient antivirus or file-indexer locks.

use std::{
    ffi::OsString,
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};

fn temp_path(path: &Path, seq: u64) -> io::Result<PathBuf> {
    let mut name = path
        .file_name()
        .map(OsString::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    name.push(format!(".{}.{seq}.tmp", std::process::id()));
    Ok(path.with_file_name(name))
}

fn create_temp_file(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    const MAX_ATTEMPTS: usize = 8;
    for attempt in 0..MAX_ATTEMPTS {
        let tmp = temp_path(path, NEXT.fetch_add(1, Ordering::Relaxed))?;
        match fs::File::create_new(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(err)
                if err.kind() == io::ErrorKind::AlreadyExists && attempt + 1 < MAX_ATTEMPTS => {}
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

struct TempCleanup(Option<PathBuf>);

impl Drop for TempCleanup {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Flush and sync a complete file and replace the destination only after writing succeeds.
pub fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<fs::File>) -> io::Result<()>,
) -> io::Result<()> {
    if path.file_name().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "destination path has no file name",
        ));
    }
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        fs::create_dir_all(dir)?;
    }
    let (tmp, file) = create_temp_file(path)?;
    let mut cleanup = TempCleanup(Some(tmp.clone()));
    {
        let mut writer = BufWriter::with_capacity(32 * 1024, file);
        write(&mut writer)?;
        writer.flush()?;
        writer.get_ref().sync_data()?;
    }
    rename_with_retry(&tmp, path)?;
    cleanup.0 = None;
    Ok(())
}

fn is_retryable_rename_error(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::PermissionDenied {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_SHARING_VIOLATION (32) and ERROR_LOCK_VIOLATION (33) are not
        // mapped to `ErrorKind::PermissionDenied` by Rust's Windows stdlib.
        matches!(err.raw_os_error(), Some(32 | 33))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn rename_with_retry(src: &Path, dst: &Path) -> io::Result<()> {
    const BACKOFF_MS: [u64; 3] = [25, 50, 100];
    for delay_ms in BACKOFF_MS {
        match fs::rename(src, dst) {
            Err(err) if is_retryable_rename_error(&err) => {
                thread::sleep(Duration::from_millis(delay_ms));
            }
            other => return other,
        }
    }
    fs::rename(src, dst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rucon-storage-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn temp_files(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "tmp"))
            .collect()
    }

    #[test]
    fn write_atomic_creates_and_replaces_file() {
        let dir = temp_dir("replace");
        let path = dir.join("nested").join("data.json");

        write_atomic(&path, |w| w.write_all(b"first")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");

        write_atomic(&path, |w| w.write_all(b"second")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert!(temp_files(path.parent().unwrap()).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_write_preserves_original_and_cleans_up_temp() {
        let dir = temp_dir("fail");
        let path = dir.join("data.json");

        write_atomic(&path, |w| w.write_all(b"original")).unwrap();
        let err = write_atomic(&path, |w| {
            w.write_all(b"partial")?;
            Err(io::Error::other("simulated failure"))
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Other);
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert!(temp_files(&dir).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn temp_path_preserves_original_extension_and_handles_bare_filenames() {
        let lock = temp_path(Path::new("dir/rucon.lock"), 0).unwrap();
        let wake = temp_path(Path::new("dir/rucon.wake"), 0).unwrap();
        assert_ne!(lock, wake);
        assert!(
            lock.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("rucon.lock.")
        );
        let bare = temp_path(Path::new("settings.json"), 7).unwrap();
        assert_eq!(bare.parent(), Some(Path::new("")));
        assert!(
            bare.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .ends_with(".7.tmp")
        );
    }

    #[test]
    fn rejects_nameless_destination_paths_immediately() {
        for invalid in [Path::new(""), Path::new("."), Path::new("/")] {
            let err = write_atomic(invalid, |w| w.write_all(b"x")).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn retries_sharing_and_permission_errors() {
        assert!(is_retryable_rename_error(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
        assert!(!is_retryable_rename_error(&io::Error::from(
            io::ErrorKind::NotFound
        )));
        #[cfg(windows)]
        {
            assert!(is_retryable_rename_error(&io::Error::from_raw_os_error(32)));
            assert!(is_retryable_rename_error(&io::Error::from_raw_os_error(33)));
        }
    }
}
