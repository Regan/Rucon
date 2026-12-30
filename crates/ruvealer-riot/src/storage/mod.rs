//! Local disk persistence adapters for static catalogs and completed match caches.

pub(crate) mod catalog;
pub(crate) mod match_cache;

pub(crate) use catalog::Catalog;
pub(crate) use match_cache::{CachedMatch, MatchCacheStorage};
