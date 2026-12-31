//! Shared PUUID -> RiotId directory backed by `/name-service/v2/players`.
//!
//! Shared across both live sessions and match history so resolved (or server-masked)
//! PUUIDs are never redundantly queried.

use crate::{
    cache::Lru,
    config::RiotConfig,
    dto::match_data::NameEntry,
    transport::{CancelToken, RiotApi, with_rate_limit_retry},
};
use rucon_core::RiotId;
use std::sync::Mutex;

pub(crate) struct NameDirectory {
    entries: Mutex<Lru<String, Option<RiotId>>>,
    batch: Mutex<()>,
    cfg: RiotConfig,
    cancel: CancelToken,
}

impl NameDirectory {
    pub(crate) fn new(cfg: RiotConfig, cancel: CancelToken) -> Self {
        Self {
            entries: Mutex::new(Lru::new(cfg.max_cached_players)),
            batch: Mutex::new(()),
            cfg,
            cancel,
        }
    }

    pub(crate) fn get(&self, puuid: &str) -> Option<RiotId> {
        self.entries
            .lock()
            .unwrap()
            .get(puuid)
            .and_then(Clone::clone)
    }

    pub(crate) fn remember(&self, puuid: String, id: RiotId) {
        let mut entries = self.entries.lock().unwrap();
        if entries.get(&puuid).is_none() {
            entries.insert(puuid, Some(id));
        }
    }

    pub(crate) fn missing<'a>(&self, ids: impl Iterator<Item = &'a str>) -> Vec<String> {
        let mut entries = self.entries.lock().unwrap();
        ids.filter(|id| entries.get(*id).is_none())
            .map(str::to_owned)
            .collect()
    }

    /// Batch-resolves any PUUIDs not yet present in the directory.
    pub(crate) fn resolve_missing(&self, client: &dyn RiotApi, puuids: &[String]) {
        self.resolve_missing_with(puuids, |missing| {
            with_rate_limit_retry(
                self.cfg.retry_attempts,
                self.cfg.name_retry_wait,
                &self.cancel,
                || client.resolve_names(missing),
            )
        });
    }

    fn resolve_missing_with(
        &self,
        puuids: &[String],
        fetch: impl FnOnce(&[String]) -> crate::error::Result<Vec<NameEntry>>,
    ) {
        let _batch = self.batch.lock().unwrap();
        let missing = self.missing(puuids.iter().map(String::as_str));
        if missing.is_empty() {
            return;
        }
        if let Ok(resolved) = fetch(&missing) {
            let mut guard = self.entries.lock().unwrap();
            let mut seen = std::collections::HashSet::with_capacity(resolved.len());
            for entry in resolved {
                let id = RiotId::new(&entry.game_name, &entry.tag_line);
                seen.insert(entry.subject.clone());
                guard.insert(entry.subject, id);
            }
            for id in missing {
                if !seen.contains(&id) {
                    guard.insert(id, None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_puuids_in_ok_response_are_negative_cached() {
        let dir = NameDirectory::new(RiotConfig::default(), CancelToken::default());
        let ids = vec!["found".to_owned(), "omitted".to_owned()];
        dir.resolve_missing_with(&ids, |missing| {
            assert_eq!(missing.len(), 2);
            Ok(vec![NameEntry {
                subject: "found".into(),
                game_name: "Ace".into(),
                tag_line: "001".into(),
            }])
        });
        assert_eq!(dir.get("found"), RiotId::parse("Ace#001"));
        assert_eq!(dir.get("omitted"), None);
        assert!(dir.missing(ids.iter().map(String::as_str)).is_empty());
    }
}
