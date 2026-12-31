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
