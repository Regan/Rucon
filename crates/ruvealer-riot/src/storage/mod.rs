//! Local disk persistence adapters for static catalogs, video settings, and match caches.

pub(crate) mod catalog;
pub(crate) mod display_mode;
pub(crate) mod match_cache;

pub(crate) use catalog::Catalog;
pub(crate) use display_mode::DisplayModeWatcher;
pub(crate) use match_cache::{CachedMatch, MatchCacheStorage};
