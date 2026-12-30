//! Shared PUUID -> RiotId directory backed by `/name-service/v2/players`.
//!
//! Shared across both live sessions and match history so resolved (or server-masked)
//! PUUIDs are never redundantly queried.

use crate::{
    dto::match_data::NameEntry,
    transport::{RiotClient, with_rate_limit_retry},
};
use ruvealer_core::RiotId;
use std::{collections::HashMap, sync::Mutex, time::Duration};

#[derive(Default)]
pub(crate) struct NameDirectory {
    entries: Mutex<HashMap<String, Option<RiotId>>>,
}

impl NameDirectory {
    pub(crate) fn get(&self, puuid: &str) -> Option<RiotId> {
        self.entries
            .lock()
            .unwrap()
            .get(puuid)
            .and_then(Clone::clone)
    }

    pub(crate) fn remember(&self, puuid: String, id: RiotId) {
        self.entries
            .lock()
            .unwrap()
            .entry(puuid)
            .or_insert(Some(id));
    }

    /// Batch-resolves any PUUIDs not yet present in the directory.
    pub(crate) fn resolve_missing(&self, client: &RiotClient, puuids: &[String]) {
        let missing: Vec<String> = {
            let guard = self.entries.lock().unwrap();
            puuids
                .iter()
                .filter(|id| !guard.contains_key(*id))
                .cloned()
                .collect()
        };
        if missing.is_empty() {
            return;
        }
        if let Ok(resolved) = with_rate_limit_retry(2, Duration::from_secs(6), || {
            client.pd_put::<Vec<NameEntry>>("/name-service/v2/players", &missing)
        }) {
            let mut guard = self.entries.lock().unwrap();
            for entry in resolved {
                let id = RiotId::new(&entry.game_name, &entry.tag_line);
                guard.insert(entry.subject, id);
            }
        }
    }
}
