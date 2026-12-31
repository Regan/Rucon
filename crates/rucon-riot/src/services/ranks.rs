//! Shared PUUID -> `RankSummary` directory backed by `/mmr/v1/players/{puuid}`
//! and `/content-service/v3/content`.
//!
//! Shared between live career workers and match history scoreboards so ranks
//! fetched in one view are immediately available in the other.

use crate::{
    cache::Lru,
    config::RiotConfig,
    dto::mmr::{ContentResponse, RankSummary, SeasonIndex},
    error::{Result, RiotError},
    transport::{CancelToken, RiotApi, with_rate_limit_retry},
};
use std::{
    collections::HashSet,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

struct CachedRank {
    summary: RankSummary,
    updated: Instant,
    match_id: String,
}

struct RankStore {
    entries: Lru<String, CachedRank>,
    pending: HashSet<String>,
    retry_after: Lru<String, Instant>,
}

#[derive(Default)]
struct SeasonCache {
    loading: bool,
    index: Option<Arc<SeasonIndex>>,
    retry_after: Option<Instant>,
}

pub(crate) struct RankDirectory {
    cfg: RiotConfig,
    cancel: CancelToken,
    store: Mutex<RankStore>,
    completed: Condvar,
    seasons: Mutex<SeasonCache>,
    seasons_ready: Condvar,
}

impl RankDirectory {
    pub(crate) fn new(cfg: RiotConfig, cancel: CancelToken) -> Self {
        Self {
            cfg,
            cancel,
            completed: Condvar::new(),
            store: Mutex::new(RankStore {
                entries: Lru::new(cfg.max_cached_players),
                pending: HashSet::new(),
                retry_after: Lru::new(cfg.max_cached_players),
            }),
            seasons: Mutex::default(),
            seasons_ready: Condvar::new(),
        }
    }

    pub(crate) fn get(&self, puuid: &str) -> Option<RankSummary> {
        self.store
            .lock()
            .unwrap()
            .entries
            .get(puuid)
            .map(|entry| entry.summary)
    }

    pub(crate) fn release_claims(&self, players: Vec<String>) {
        if !players.is_empty() {
            let mut guard = self.store.lock().unwrap();
            for id in players {
                guard.pending.remove(&id);
            }
            self.completed.notify_all();
        }
    }

    pub(crate) fn cancel_pending(&self) {
        self.cancel.cancel();
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
            .clear();
        self.completed.notify_all();
        let _seasons = self
            .seasons
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.seasons_ready.notify_all();
    }

    /// Marks `puuid` as pending and returns `true` if a live refresh is needed.
    pub(crate) fn claim_if_stale(&self, puuid: &str, match_id: &str, fresh: Duration) -> bool {
        let mut guard = self.store.lock().unwrap();
        let needs_fetch = guard
            .retry_after
            .get(puuid)
            .is_none_or(|until| *until <= Instant::now())
            && !guard.pending.contains(puuid)
            && guard.entries.get(puuid).is_none_or(|entry| {
                (match_id.is_empty() || entry.match_id != match_id)
                    && entry.updated.elapsed() >= fresh
            });
        if needs_fetch {
            guard.pending.insert(puuid.to_owned());
        }
        needs_fetch
    }

    /// Fetches `/mmr/v1/players/{puuid}` with retry and stores the result.
    pub(crate) fn fetch_and_store(
        &self,
        client: &dyn RiotApi,
        puuid: &str,
        match_id: &str,
    ) -> Result<RankSummary> {
        let result = match self.seasons(client) {
            Some(seasons) => with_rate_limit_retry(
                self.cfg.retry_attempts,
                self.cfg.retry_max_wait,
                &self.cancel,
                || {
                    let mmr = client.mmr(puuid)?;
                    Ok(mmr.summarize(&seasons))
                },
            ),
            None => Err(RiotError::Http("season metadata unavailable".into())),
        };
        let mut guard = self.store.lock().unwrap();
        guard.pending.remove(puuid);
        if let Ok(summary) = result {
            guard.retry_after.remove(puuid);
            guard.entries.insert(
                puuid.to_owned(),
                CachedRank {
                    summary,
                    updated: Instant::now(),
                    match_id: match_id.to_owned(),
                },
            );
        } else if let Err(error) = &result {
            guard
                .retry_after
                .insert(puuid.into(), error.retry_at(self.cfg.career_retry));
        }
        self.completed.notify_all();
        result
    }

    /// Reuses a fresh summary and coalesces stale lookups with live requests.
    /// Returns `(summary, fresh)` where `fresh` is `false` when falling back to
    /// a stale cached entry after an error or backoff.
    pub(crate) fn get_or_fetch_fresh(
        &self,
        client: &dyn RiotApi,
        puuid: &str,
    ) -> Option<(RankSummary, bool)> {
        self.history_rank_checked(client, puuid, false)
    }

    pub(super) fn history_rank(
        &self,
        client: &dyn RiotApi,
        puuid: &str,
        force: bool,
    ) -> Option<RankSummary> {
        self.history_rank_checked(client, puuid, force)
            .map(|(summary, _)| summary)
    }

    fn history_rank_checked(
        &self,
        client: &dyn RiotApi,
        puuid: &str,
        force: bool,
    ) -> Option<(RankSummary, bool)> {
        let fresh = if force {
            Duration::ZERO
        } else {
            self.cfg.career_fresh
        };
        if !self.claim_if_stale(puuid, "", fresh) {
            // Only history workers wait. Live rendering reads the last available rank.
            let (mut store, _) = self
                .completed
                .wait_timeout_while(
                    self.store.lock().unwrap(),
                    self.cfg.remote_timeout,
                    |state| !self.cancel.is_cancelled() && state.pending.contains(puuid),
                )
                .unwrap();
            let entry = store.entries.get(puuid)?;
            let is_fresh = entry.updated.elapsed() < self.cfg.career_fresh;
            return Some((entry.summary, is_fresh));
        }
        match self.fetch_and_store(client, puuid, "") {
            Ok(summary) => Some((summary, true)),
            Err(_) => self.get(puuid).map(|summary| (summary, false)),
        }
    }

    /// Pre-warms active season metadata (`/content-service/v3/content`) and the
    /// local player's current rank/RR in parallel at startup.
    pub(super) fn needs_seasons(&self) -> bool {
        let guard = self.seasons.lock().unwrap();
        guard.index.is_none() && guard.retry_after.is_none_or(|at| Instant::now() >= at)
    }

    pub(super) fn seasons(&self, client: &dyn RiotApi) -> Option<Arc<SeasonIndex>> {
        self.seasons_with(|| {
            with_rate_limit_retry(
                self.cfg.retry_attempts,
                self.cfg.retry_max_wait,
                &self.cancel,
                || client.content(),
            )
        })
    }

    fn seasons_with(
        &self,
        fetch: impl FnOnce() -> Result<ContentResponse>,
    ) -> Option<Arc<SeasonIndex>> {
        let mut guard = self
            .seasons_ready
            .wait_while(self.seasons.lock().unwrap(), |s| {
                s.loading && !self.cancel.is_cancelled()
            })
            .unwrap();
        if let Some(s) = guard.index.as_ref() {
            return Some(s.clone());
        }
        if self.cancel.is_cancelled()
            || guard
                .retry_after
                .is_some_and(|until| until > Instant::now())
        {
            return None;
        }
        guard.loading = true;
        drop(guard);
        struct LoadingGuard<'a> {
            dir: &'a RankDirectory,
            active: bool,
        }
        impl Drop for LoadingGuard<'_> {
            fn drop(&mut self) {
                if self.active
                    && let Ok(mut guard) = self.dir.seasons.lock()
                {
                    guard.loading = false;
                    self.dir.seasons_ready.notify_all();
                }
            }
        }
        let mut loading_guard = LoadingGuard {
            dir: self,
            active: true,
        };
        let result = fetch();
        let mut guard = self.seasons.lock().unwrap();
        loading_guard.active = false;
        guard.loading = false;
        let out = match result {
            Ok(content) => {
                let index = SeasonIndex::from_content(&content);
                if index.current_act.is_none() {
                    guard.retry_after = Some(Instant::now() + self.cfg.career_retry);
                    None
                } else {
                    let index = Arc::new(index);
                    guard.index = Some(index.clone());
                    guard.retry_after = None;
                    Some(index)
                }
            }
            Err(error) => {
                guard.retry_after = Some(error.retry_at(self.cfg.career_retry));
                None
            }
        };
        self.seasons_ready.notify_all();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_lookup_cannot_trigger_a_wake_retry_loop() {
        let ranks = RankDirectory::new(RiotConfig::default(), CancelToken::default());
        ranks
            .store
            .lock()
            .unwrap()
            .retry_after
            .insert("p".into(), Instant::now() + Duration::from_secs(10));
        assert!(!ranks.claim_if_stale("p", "one", Duration::ZERO));
        ranks
            .store
            .lock()
            .unwrap()
            .retry_after
            .insert("p".into(), Instant::now());
        assert!(ranks.claim_if_stale("p", "two", Duration::ZERO));
        assert!(!ranks.claim_if_stale("p", "two", Duration::ZERO));
    }

    #[test]
    fn seasons_failure_and_missing_current_act_back_off() {
        let ranks = RankDirectory::new(
            RiotConfig {
                career_retry: Duration::from_secs(30),
                ..RiotConfig::default()
            },
            CancelToken::default(),
        );
        let mut calls = 0;
        assert!(
            ranks
                .seasons_with(|| {
                    calls += 1;
                    Err(RiotError::Http("offline".into()))
                })
                .is_none()
        );
        assert!(
            ranks
                .seasons_with(|| {
                    calls += 1;
                    Err(RiotError::Http("offline".into()))
                })
                .is_none()
        );
        assert_eq!(calls, 1);

        // Once backoff expires, missing current_act still refuses to cache and backs off again.
        ranks.seasons.lock().unwrap().retry_after = None;
        assert!(
            ranks
                .seasons_with(|| {
                    calls += 1;
                    Ok(ContentResponse { seasons: vec![] })
                })
                .is_none()
        );
        assert_eq!(calls, 2);
        assert!(ranks.seasons.lock().unwrap().index.is_none());
        assert!(ranks.seasons.lock().unwrap().retry_after.is_some());
    }

    #[test]
    fn cancel_pending_unblocks_seasons_waiters() {
        let ranks = RankDirectory::new(RiotConfig::default(), CancelToken::default());
        let (started, ready) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let (waiter_done_tx, waiter_done_rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let ranks = &ranks;
            scope.spawn(move || {
                let _ = ranks.seasons_with(|| {
                    started.send(()).unwrap();
                    let _ = wait.recv_timeout(Duration::from_secs(3));
                    Err(RiotError::Http("cancelled".into()))
                });
            });
            ready.recv().unwrap();
            scope.spawn(move || {
                let result = ranks.seasons_with(|| panic!("waiter should not fetch"));
                waiter_done_tx.send(result.is_none()).unwrap();
            });
            std::thread::sleep(Duration::from_millis(20));
            ranks.cancel_pending();
            assert!(
                waiter_done_rx
                    .recv_timeout(Duration::from_secs(2))
                    .expect("cancel_pending must wake seasons waiters")
            );
            release.send(()).unwrap();
        });
        assert!(!ranks.seasons.lock().unwrap().loading);
    }
}
