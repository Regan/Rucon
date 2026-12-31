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
use std::{
    collections::HashSet,
    sync::{Condvar, Mutex},
};

pub(super) enum NameStatus {
    Pending,
    Unavailable,
    Resolved(RiotId),
}

pub(crate) struct NameDirectory {
    entries: Mutex<Lru<String, Option<RiotId>>>,
    pending: Mutex<HashSet<String>>,
    ready: Condvar,
    cfg: RiotConfig,
    cancel: CancelToken,
}

impl NameDirectory {
    pub(crate) fn new(cfg: RiotConfig, cancel: CancelToken) -> Self {
        Self {
            entries: Mutex::new(Lru::new(cfg.max_cached_players)),
            pending: Mutex::default(),
            ready: Condvar::new(),
            cfg,
            cancel,
        }
    }

    pub(crate) fn get(&self, puuid: &str) -> Option<RiotId> {
        match self.status(puuid) {
            NameStatus::Resolved(id) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn known(&self, id: &str) -> bool {
        self.entries.lock().unwrap().get(id).is_some()
    }

    pub(super) fn status(&self, id: &str) -> NameStatus {
        match self.entries.lock().unwrap().get(id) {
            Some(Some(id)) => NameStatus::Resolved(id.clone()),
            Some(None) => NameStatus::Unavailable,
            None => NameStatus::Pending,
        }
    }

    pub(crate) fn remember(&self, puuid: String, id: RiotId) {
        let mut entries = self.entries.lock().unwrap();
        if !matches!(entries.get(&puuid), Some(Some(_))) {
            entries.insert(puuid, Some(id));
        }
    }

    pub(crate) fn missing<'a>(&self, ids: impl Iterator<Item = &'a str>) -> Vec<String> {
        let mut entries = self.entries.lock().unwrap();
        ids.filter(|id| entries.get(*id).is_none())
            .map(str::to_owned)
            .collect()
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
        let _pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.ready.notify_all();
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
        if self.cancel.is_cancelled() {
            return;
        }
        // Claim only the IDs we own. Disjoint batches can make progress independently.
        let (owned, shared): (Vec<_>, Vec<_>) = {
            let mut pending = self.pending.lock().unwrap();
            self.missing(puuids.iter().map(String::as_str))
                .into_iter()
                .partition(|id| pending.insert(id.clone()))
        };
        if !owned.is_empty() {
            struct PendingGuard<'a> {
                dir: &'a NameDirectory,
                owned: Vec<String>,
            }
            impl Drop for PendingGuard<'_> {
                fn drop(&mut self) {
                    if let Ok(mut pending) = self.dir.pending.lock() {
                        for id in self.owned.drain(..) {
                            pending.remove(&id);
                        }
                        self.dir.ready.notify_all();
                    }
                }
            }
            let guard = PendingGuard { dir: self, owned };
            if !self.cancel.is_cancelled()
                && let Ok(resolved) = fetch(&guard.owned)
            {
                let mut entries = self.entries.lock().unwrap();
                for entry in resolved {
                    if guard.owned.contains(&entry.subject) {
                        entries.insert(
                            entry.subject,
                            RiotId::new(&entry.game_name, &entry.tag_line),
                        );
                    }
                }
                for id in &guard.owned {
                    if entries.get(id).is_none() {
                        entries.insert(id.clone(), None);
                    }
                }
            }
            drop(guard);
        }
        if !shared.is_empty() {
            let mut pending = self.pending.lock().unwrap();
            while !self.cancel.is_cancelled() && shared.iter().any(|id| pending.contains(id)) {
                pending = self.ready.wait(pending).unwrap();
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
        assert!(dir.known("omitted") && matches!(dir.status("omitted"), NameStatus::Unavailable));
        assert!(dir.missing(ids.iter().map(String::as_str)).is_empty());

        // Learning a real RiotId later (e.g. from match details) must replace Unavailable.
        dir.remember("omitted".into(), RiotId::parse("Recovered#999").unwrap());
        assert_eq!(dir.get("omitted"), RiotId::parse("Recovered#999"));
    }

    #[test]
    fn independent_batches_start_before_overlapping_names_finish() {
        let dir = NameDirectory::new(RiotConfig::default(), CancelToken::default());
        let (started, ready) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let dir = &dir;
            scope.spawn(move || {
                dir.resolve_missing_with(&["history".into()], |_| {
                    started.send(()).unwrap();
                    wait.recv_timeout(std::time::Duration::from_secs(3))
                        .unwrap();
                    Ok(vec![])
                });
            });
            ready.recv().unwrap();
            dir.resolve_missing_with(&["history".into(), "live".into()], |ids| {
                assert_eq!(ids, ["live"]);
                release.send(()).unwrap();
                Ok(vec![])
            });
        });
        assert!(dir.known("history") && dir.known("live"));
    }

    #[test]
    fn cancel_unblocks_waiters_on_shared_ids() {
        let dir = NameDirectory::new(RiotConfig::default(), CancelToken::default());
        let (started, ready) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let (waiter_done_tx, waiter_done_rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let dir = &dir;
            scope.spawn(move || {
                dir.resolve_missing_with(&["shared".into()], |_| {
                    started.send(()).unwrap();
                    let _ = wait.recv_timeout(std::time::Duration::from_secs(3));
                    Ok(vec![])
                });
            });
            ready.recv().unwrap();
            scope.spawn(move || {
                dir.resolve_missing_with(&["shared".into()], |_| {
                    panic!("shared waiter should not fetch")
                });
                waiter_done_tx.send(()).unwrap();
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
            dir.cancel();
            waiter_done_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("cancel must wake shared name waiters");
            release.send(()).unwrap();
        });
        assert!(dir.pending.lock().unwrap().is_empty());
    }
}
