//! Shared PUUID -> RiotId directory backed by `/name-service/v2/players`.
//!
//! Shared across both live sessions and match history so resolved (or server-masked)
//! PUUIDs are never redundantly queried.

use crate::{
    cache::Lru,
    config::RiotConfig,
    dto::match_data::NameEntry,
    transport::{RiotClient, with_rate_limit_retry},
};
use rucon_core::RiotId;
use std::sync::Mutex;

pub(crate) struct NameDirectory {
    entries: Mutex<Lru<String, Option<RiotId>>>,
    batch: Mutex<()>,
    cfg: RiotConfig,
}

impl NameDirectory {
    pub(crate) fn new(cfg: RiotConfig) -> Self {
        Self {
            entries: Mutex::new(Lru::new(cfg.max_cached_players)),
            batch: Mutex::new(()),
            cfg,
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
    pub(crate) fn resolve_missing(&self, client: &RiotClient, puuids: &[String]) {
        let _batch = self.batch.lock().unwrap();
        let missing = self.missing(puuids.iter().map(String::as_str));
        if missing.is_empty() {
            return;
        }
        if let Ok(resolved) =
            with_rate_limit_retry(self.cfg.retry_attempts, self.cfg.name_retry_wait, || {
                client.pd_put::<Vec<NameEntry>>("/name-service/v2/players", &missing)
            })
        {
            let mut guard = self.entries.lock().unwrap();
            for entry in resolved {
                let id = RiotId::new(&entry.game_name, &entry.tag_line);
                guard.insert(entry.subject, id);
            }
        }
    }
}
