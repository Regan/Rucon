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
    index: Option<Arc<SeasonIndex>>,
    retry_after: Option<Instant>,
}

pub(crate) struct RankDirectory {
    cfg: RiotConfig,
    cancel: CancelToken,
    store: Mutex<RankStore>,
    completed: Condvar,
    seasons: Mutex<SeasonCache>,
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
        self.store.lock().unwrap().pending.clear();
        self.completed.notify_all();
    }

    /// Marks `puuid` as pending and returns `true` if a live refresh is needed.
    pub(crate) fn claim_if_stale(&self, puuid: &str, match_id: &str, fresh: Duration) -> bool {
        let mut guard = self.store.lock().unwrap();
        let needs_fetch = guard
            .retry_after
            .get(puuid)
            .is_none_or(|until| *until <= Instant::now())
            && !guard.pending.contains(puuid)
            && guard
                .entries
                .get(puuid)
                .is_none_or(|entry| entry.match_id != match_id && entry.updated.elapsed() > fresh);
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
        } else {
            guard
                .retry_after
                .insert(puuid.into(), Instant::now() + self.cfg.career_retry);
        }
        self.completed.notify_all();
        result
    }

    /// Returns cached summary if present, otherwise fetches it once on demand.
    pub(crate) fn get_or_fetch(&self, client: &dyn RiotApi, puuid: &str) -> Option<RankSummary> {
        if let Some(cached) = self.get(puuid) {
            return Some(cached);
        }
        if !self.claim_if_stale(puuid, "history", self.cfg.career_fresh) {
            // Only history workers wait. Live rendering reads the last available rank.
            let (mut store, _) = self
                .completed
                .wait_timeout_while(
                    self.store.lock().unwrap(),
                    self.cfg.remote_timeout,
                    |state| state.pending.contains(puuid),
                )
                .unwrap();
            return store.entries.get(puuid).map(|entry| entry.summary);
        }
        self.fetch_and_store(client, puuid, "history").ok()
    }

    /// Pre-warms active season metadata (`/content-service/v3/content`) and the
    /// local player's current rank/RR in parallel at startup.
    pub(crate) fn warm(&self, client: &dyn RiotApi) {
        let _ = self.seasons(client);
        let _ = self.get_or_fetch(client, client.puuid());
    }

    fn seasons(&self, client: &dyn RiotApi) -> Option<Arc<SeasonIndex>> {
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
        let mut guard = self.seasons.lock().unwrap();
        if let Some(s) = guard.index.as_ref() {
            return Some(s.clone());
        }
        if guard
            .retry_after
            .is_some_and(|until| until > Instant::now())
        {
            return None;
        }
        let Ok(content) = fetch() else {
            guard.retry_after = Some(Instant::now() + self.cfg.career_retry);
            return None;
        };
        let index = SeasonIndex::from_content(&content);
        if index.current_act.is_none() {
            guard.retry_after = Some(Instant::now() + self.cfg.career_retry);
            return None;
        }
        let index = Arc::new(index);
        guard.index = Some(index.clone());
        guard.retry_after = None;
        Some(index)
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
}
