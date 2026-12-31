//! Atomic file replacement with brief Windows `PermissionDenied` rename retries
//! to ride out transient antivirus or file-indexer locks.

use std::{
    fs,
    io::{self, BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};

/// Flush a complete file and replace the destination only after writing succeeds.
pub fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<fs::File>) -> io::Result<()>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let file = fs::File::create_new(&tmp)?;
    let write_res = (|| -> io::Result<()> {
        let mut writer = BufWriter::with_capacity(32 * 1024, file);
        write(&mut writer)?;
        writer.flush()
    })();
    let result = write_res.and_then(|()| rename_with_retry(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn rename_with_retry(src: &Path, dst: &Path) -> io::Result<()> {
    const RETRIES: usize = 3;
    for attempt in 0..RETRIES {
        match fs::rename(src, dst) {
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied && attempt + 1 < RETRIES => {
                thread::sleep(Duration::from_millis(25));
            }
            other => return other,
        }
    }
    unreachable!()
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
}
