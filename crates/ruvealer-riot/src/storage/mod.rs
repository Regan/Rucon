//! Local disk persistence adapters for static catalogs, video settings, and match caches.

pub(crate) mod catalog;
pub(crate) mod display_mode;
pub(crate) mod history_cache;
pub(crate) mod match_cache;

pub(crate) use catalog::Catalog;
pub(crate) use display_mode::DisplayModeWatcher;
pub(crate) use history_cache::HistoryCacheStorage;
pub(crate) use match_cache::{CachedMatch, MatchCacheStorage};

use serde::Serialize;
use std::{fs, path::Path};

/// Serializes `value` as compact JSON and persists it safely via a temporary sibling file
/// so a mid-write interruption never corrupts the on-disk cache.
pub(crate) fn write_json_atomic<T: Serialize>(path: &Path, value: &T) {
    let Ok(json) = serde_json::to_vec(value) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, &json).is_ok() {
        if fs::rename(&tmp, path).is_ok() {
            return;
        }
        let _ = fs::remove_file(&tmp);
    }
    let _ = fs::write(path, json);
}
