//! Local disk persistence adapters for static catalogs, video settings, and match caches.

pub(crate) mod catalog;
pub(crate) mod display_mode;
pub(crate) mod history_cache;
pub(crate) mod match_cache;

pub(crate) use catalog::Catalog;
pub(crate) use display_mode::DisplayModeWatcher;
pub(crate) use history_cache::HistoryCacheStorage;
pub(crate) use match_cache::{CachedMatch, MatchCacheStorage};

use crate::diagnostics;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{self, BufWriter, Read, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const SCHEMA: u32 = 1;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Envelope<T> {
    schema: u32,
    data: T,
}

/// Legacy caches were plain maps or arrays. Accept those on read and upgrade
/// on the next successful write. Never interpret a future schema as legacy.
fn decode<T: DeserializeOwned>(raw: &[u8]) -> Option<T> {
    if let Ok(cache) = serde_json::from_slice::<Envelope<T>>(raw) {
        return (cache.schema == SCHEMA).then_some(cache.data);
    }
    serde_json::from_slice(raw).ok()
}

fn read_cache<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let mut bytes = Vec::new();
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => {
            diagnostics::record("cache_open_error");
            return None;
        }
    };
    if file
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_FILE_BYTES
    {
        diagnostics::record("cache_read_error");
        return None;
    }
    let data = decode(&bytes);
    if data.is_none() {
        diagnostics::record("cache_invalid");
    }
    data
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) {
    if let Err(error) = persist(path, value) {
        let kind = if error.kind() == io::ErrorKind::PermissionDenied {
            "cache_permission_denied"
        } else {
            "cache_write_error"
        };
        diagnostics::record(kind);
    }
}

fn persist<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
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
    let result = (|| -> io::Result<()> {
        let mut writer = BufWriter::with_capacity(32 * 1024, file);
        serde_json::to_writer(
            &mut writer,
            &Envelope {
                schema: SCHEMA,
                data: value,
            },
        )?;
        writer.flush()?;
        if writer.get_ref().metadata()?.len() > MAX_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cache size exceeds limit",
            ));
        }
        Ok(())
    })();
    let result = result.and_then(|()| rename_with_retry(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

/// Retries atomic rename briefly on Windows to ride out transient AV/indexer locks.
fn rename_with_retry(src: &Path, dst: &Path) -> io::Result<()> {
    const RETRIES: usize = 3;
    for attempt in 0..RETRIES {
        match fs::rename(src, dst) {
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied && attempt + 1 < RETRIES => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            other => return other,
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_legacy_files_and_rejects_unknown_or_malformed_envelopes() {
        assert_eq!(decode::<Vec<u8>>(b"[1,2]"), Some(vec![1, 2]));
        assert_eq!(
            decode::<Vec<u8>>(br#"{"schema":1,"data":[1,2]}"#),
            Some(vec![1, 2])
        );
        assert_eq!(decode::<Vec<u8>>(br#"{"schema":2,"data":[1]}"#), None);
        assert_eq!(decode::<Vec<u8>>(b"{"), None);
    }

    #[test]
    fn save_replaces_a_legacy_file_only_after_complete_serialization() {
        let path =
            std::env::temp_dir().join(format!("rucon-atomic-test-{}.json", std::process::id()));
        fs::write(&path, b"[1]").unwrap();
        assert_eq!(read_cache::<Vec<u8>>(&path), Some(vec![1]));
        persist(&path, &vec![2u8]).unwrap();
        let invalid = std::collections::HashMap::from([((1, 2), 3)]);
        assert!(persist(&path, &invalid).is_err());
        assert_eq!(read_cache::<Vec<u8>>(&path), Some(vec![2]));
        fs::remove_file(path).unwrap();
    }
}
