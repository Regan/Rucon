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
    io::{self, Read, Write},
    path::Path,
};

const SCHEMA: u32 = 1;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Envelope<T> {
    schema: u32,
    data: T,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct EnvelopeHeader {
    schema: u32,
    data: serde::de::IgnoredAny,
}

/// Legacy caches were plain maps or arrays. Accept those on read and upgrade
/// on the next successful write. Never interpret a future schema as legacy.
fn decode<T: DeserializeOwned>(raw: &[u8]) -> Option<T> {
    let is_object = raw
        .iter()
        .copied()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| b == b'{');
    if is_object {
        if let Ok(envelope) = serde_json::from_slice::<Envelope<T>>(raw) {
            return (envelope.schema == SCHEMA).then_some(envelope.data);
        }
        if serde_json::from_slice::<EnvelopeHeader>(raw).is_ok() {
            return None;
        }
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

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> bool {
    if let Err(error) = persist(path, value) {
        let kind = if error.kind() == io::ErrorKind::PermissionDenied {
            "cache_permission_denied"
        } else {
            "cache_write_error"
        };
        diagnostics::record(kind);
        return false;
    }
    true
}

fn persist<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    rucon_storage::write_atomic(path, |writer| {
        serde_json::to_writer(
            &mut *writer,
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
    })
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
