//! Background priority-scheduled career & MMR worker pool.

mod index;
mod queue;
use index::MatchIndex;

use crate::{
    cache::Lru,
    config::RiotConfig,
    dto::mmr::RankSummary,
    error::RiotError,
    repositories::MatchRepository,
    services::ranks::RankDirectory,
    storage::{CachedMatch, MatchCacheStorage},
    transport::{CancelToken, RiotApi, with_rate_limit_retry},
};
use queue::{DetailJob, Job, SharedQueue};
use rucon_core::{HISTORY_LIMIT, Mode, Stats, summarize};
use std::{
    sync::{Arc, Mutex, mpsc::Sender},
    thread,
    time::Instant,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PlayerId(Arc<str>);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MatchId(String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CareerKey {
    player: PlayerId,
    mode: Mode,
}

#[derive(Clone)]
struct Request {
    key: CareerKey,
    generation: u64,
}

struct CareerEntry {
    stats: Stats,
    updated: Instant,
    match_id: MatchId,
    generation: u64,
    ids: Vec<String>,
    loading_list: bool,
    outstanding: usize,
    any_failure: bool,
}

impl CareerEntry {
    fn stale(&self, match_id: &str, cfg: &RiotConfig) -> bool {
        match self.stats {
            Stats::Loading => self.updated.elapsed() > cfg.career_loading_timeout,
            Stats::Unavailable => self.updated.elapsed() > cfg.career_retry,
            _ => self.match_id.0 != match_id && self.updated.elapsed() > cfg.career_fresh,
        }
    }
}

struct Store {
    stats: Lru<CareerKey, CareerEntry>,
    generation: u64,
    matches: MatchIndex,
    unsaved_matches: usize,
    storage: MatchCacheStorage,
}

impl Store {
    fn new(storage: MatchCacheStorage, cfg: RiotConfig) -> Self {
        let mut matches = MatchIndex::new(cfg.max_cached_matches);
        for (key, value) in storage.load() {
            matches.insert(key, value);
        }
        Self {
            stats: Lru::new(cfg.max_cached_players),
            generation: 0,
            matches,
            unsaved_matches: 0,
            storage,
        }
    }

    fn request(
        &mut self,
        key: CareerKey,
        match_id: &str,
        cfg: &RiotConfig,
    ) -> (Stats, Option<Request>) {
        let previous = self.stats.get(&key);
        if let Some(entry) = previous
            && !entry.stale(match_id, cfg)
        {
            return (entry.stats, None);
        }
        let stats = match previous.map(|e| e.stats) {
            Some(s @ (Stats::Ready(_) | Stats::Empty)) => s,
            _ => Stats::Loading,
        };
        self.generation += 1;
        self.stats.insert(
            key.clone(),
            CareerEntry {
                stats,
                match_id: MatchId(match_id.to_owned()),
                generation: self.generation,
                updated: Instant::now(),
                ids: Vec::new(),
                loading_list: true,
                outstanding: 0,
                any_failure: false,
            },
        );
        (
            stats,
            Some(Request {
                key,
                generation: self.generation,
            }),
        )
    }

    fn current(&mut self, request: &Request) -> Option<&mut CareerEntry> {
        self.stats
            .get_mut(&request.key)
            .filter(|e| e.generation == request.generation)
    }

    fn refresh(&mut self, request: &Request, failed: bool) {
        let Some(entry) = self
            .stats
            .get_mut(&request.key)
            .filter(|e| e.generation == request.generation)
        else {
            return;
        };
        entry.any_failure |= failed;
        let mut games = [rucon_core::CompletedGame::default(); HISTORY_LIMIT];
        let mut count = 0usize;
        for id in &entry.ids {
            if let Some(game) = self
                .matches
                .get(id)
                .and_then(|m| m.games.get(request.key.player.0.as_ref()))
                .copied()
            {
                games[count] = game;
                count += 1;
                if count == HISTORY_LIMIT {
                    break;
                }
            }
        }
        if let Some(career) = summarize(&games[..count]) {
            entry.stats = Stats::Ready(career);
        } else if entry.outstanding == 0 {
            entry.stats = if entry.any_failure {
                Stats::Unavailable
            } else {
                Stats::Empty
            };
        }
        if entry.outstanding == 0 {
            entry.ids = Vec::new();
        }
        entry.updated = Instant::now();
    }
}

pub(crate) struct BackgroundPool(Arc<SharedQueue>);

impl BackgroundPool {
    pub(super) fn submit(&self, task: impl FnOnce() + Send + 'static) {
        self.0.push_background(Box::new(task));
    }
}

pub(crate) struct CareerService {
    cfg: RiotConfig,
    cancel: CancelToken,
    ranks: Arc<RankDirectory>,
    queue: Arc<SharedQueue>,
    store: Arc<Mutex<Store>>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl Drop for CareerService {
    fn drop(&mut self) {
        self.cancel();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
        let pending = {
            let store = self.store.lock().unwrap();
            (store.unsaved_matches > 0).then(|| (store.storage.clone(), store.matches.snapshot()))
        };
        if let Some((storage, snapshot)) = pending {
            storage.save(&snapshot);
        }
    }
}

struct WorkerDeps {
    client: Arc<dyn RiotApi>,
    ranks: Arc<RankDirectory>,
    store: Arc<Mutex<Store>>,
    queue: Arc<SharedQueue>,
    repository: Arc<MatchRepository>,
    cfg: RiotConfig,
    cancel: CancelToken,
    wake: Sender<crate::Wake>,
}

impl CareerService {
    pub(super) fn background(&self) -> BackgroundPool {
        BackgroundPool(self.queue.clone())
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
        self.queue.close();
        self.ranks.cancel_pending();
    }
    pub(crate) fn new(
        client: &Arc<dyn RiotApi>,
        ranks: Arc<RankDirectory>,
        storage: MatchCacheStorage,
        cfg: RiotConfig,
        cancel: CancelToken,
        wake: &Sender<crate::Wake>,
        matches: &Arc<MatchRepository>,
    ) -> Self {
        let queue = Arc::new(SharedQueue::new(cfg.career_workers));
        let store = Arc::new(Mutex::new(Store::new(storage, cfg)));
        let mut workers = Vec::with_capacity(cfg.career_workers);
        for i in 0..cfg.career_workers {
            let deps = WorkerDeps {
                client: client.clone(),
                ranks: ranks.clone(),
                store: store.clone(),
                queue: queue.clone(),
                repository: matches.clone(),
                cfg,
                cancel: cancel.clone(),
                wake: wake.clone(),
            };
            workers.push(
                thread::Builder::new()
                    .name(format!("riot-career-{i}"))
                    .spawn(move || worker(&deps))
                    .expect("failed to start career worker"),
            );
        }
        Self {
            cfg,
            cancel,
            ranks,
            queue,
            store,
            workers,
        }
    }

    /// Drop queued work for departing players while retaining completed stats.
    pub(super) fn retain_roster(
        &self,
        previous: &[&str],
        previous_mode: Mode,
        active: &[&str],
        mode: Mode,
    ) {
        let previous_mode = previous_mode.career_mode();
        let mode = mode.career_mode();
        let mut store = self.store.lock().unwrap();
        for &id in previous {
            if previous_mode == mode && active.contains(&id) {
                continue;
            }
            let key = CareerKey {
                player: PlayerId(id.into()),
                mode: previous_mode,
            };
            if store
                .stats
                .get(&key)
                .is_some_and(|e| e.loading_list || e.outstanding > 0)
            {
                store.stats.remove(&key);
            }
        }
        let released = self.queue.retain_roster(active, mode);
        drop(store);
        self.ranks.release_claims(released);
    }

    /// Send optional roster metadata to the existing pool. Never block the session loop.
    pub(super) fn lookup<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> std::sync::mpsc::Receiver<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.queue.push_lookup(Box::new(move || {
            let _ = tx.send(task());
        }));
        rx
    }

    /// Returns cached `(Stats, RankSummary)` and queues fetches if needed.
    /// Already-loaded entries stay pinned for the rest of `match_id`.
    pub(crate) fn get(&self, puuid: &Arc<str>, mode: Mode, match_id: &str) -> (Stats, RankSummary) {
        let mode = mode.career_mode();
        if self
            .ranks
            .claim_if_stale(puuid, match_id, self.cfg.career_fresh)
        {
            self.queue.push_rank(puuid.to_string(), match_id.to_owned());
        }
        let ranks = self.ranks.get(puuid).unwrap_or_default();

        let key = CareerKey {
            player: PlayerId(puuid.clone()),
            mode,
        };
        let (stats, request) = self.store.lock().unwrap().request(key, match_id, &self.cfg);
        if let Some(request) = request {
            self.queue.push_history(request);
        }
        (stats, ranks)
    }

    /// Returns index pairs within `candidates` that shared a non-empty `partyId`
    /// in any cached match.
    pub(crate) fn shared_party_pairs(&self, candidates: &[&str]) -> Vec<(usize, usize)> {
        let store = self.store.lock().unwrap();
        let mut pairs = Vec::new();
        for i in 0..candidates.len() {
            for j in (i + 1)..candidates.len() {
                if store.matches.linked(candidates[i], candidates[j]) {
                    pairs.push((i, j));
                }
            }
        }
        pairs
    }
}

fn worker(deps: &WorkerDeps) {
    while let Some(job) = deps.queue.pop() {
        match job {
            Job::Background(task) => {
                task();
                deps.queue.finish_background();
                continue;
            }
            Job::Lookup(task) => task(),
            Job::Rank(puuid, match_id) => {
                let _ = deps
                    .ranks
                    .fetch_and_store(deps.client.as_ref(), &puuid, &match_id);
            }
            Job::History(request) => {
                handle_history(
                    deps.client.as_ref(),
                    &deps.store,
                    &deps.queue,
                    deps.cfg,
                    &deps.cancel,
                    &request,
                );
            }
            Job::Detail(job) => {
                handle_detail(
                    &deps.repository,
                    &deps.store,
                    deps.cfg,
                    job,
                    deps.queue.detail_queue_empty(),
                );
                deps.queue.finish_detail();
            }
        }
        if deps.wake.send(crate::Wake::Roster).is_err() {
            return;
        }
    }
}

fn handle_history(
    client: &dyn RiotApi,
    store: &Mutex<Store>,
    queue: &SharedQueue,
    cfg: RiotConfig,
    cancel: &CancelToken,
    request: &Request,
) {
    if store.lock().unwrap().current(request).is_none() {
        return;
    }
    let puuid = &request.key.player.0;
    let mode = request.key.mode;
    let list = with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, cancel, || {
        client.match_history(puuid, HISTORY_LIMIT, Some(mode.queue_id()))
    });
    let ids: Vec<String> = match list {
        Ok(list) => list
            .history
            .into_iter()
            .take(HISTORY_LIMIT)
            .map(|e| e.match_id)
            .collect(),

        Err(_) => {
            if let Some(entry) = store.lock().unwrap().current(request) {
                entry.loading_list = false;
                if entry.stats == Stats::Loading {
                    entry.stats = Stats::Unavailable;
                }
                entry.updated = Instant::now();
            }
            return;
        }
    };
    let mut guard = store.lock().unwrap();
    let missing: Vec<_> = ids
        .iter()
        .filter(|id| guard.matches.get(id).is_none())
        .cloned()
        .collect();
    let Some(entry) = guard.current(request) else {
        return;
    };
    let cached_count = ids.len() - missing.len();
    entry.loading_list = false;
    entry.ids = ids;
    entry.outstanding = missing.len();
    guard.refresh(request, false);
    for (pass, detail_id) in missing.into_iter().enumerate() {
        queue.push_detail(DetailJob {
            request: request.clone(),
            detail_id,
            pass: cached_count + pass,
        });
    }
}

fn handle_detail(
    repository: &MatchRepository,
    store: &Mutex<Store>,
    cfg: RiotConfig,
    job: DetailJob,
    flush_tail: bool,
) {
    let (has_stats, cached) = {
        let mut guard = store.lock().unwrap();
        let Some(entry) = guard.current(&job.request) else {
            return;
        };
        (
            matches!(entry.stats, Stats::Ready(_)),
            guard.matches.get(&job.detail_id).is_some(),
        )
    };
    let result = (!cached).then(|| repository.get_live(&job.detail_id, usize::from(!has_stats)));
    let result = result.map(|r| r.map(|details| CachedMatch::from_details(&details)));
    let mut guard = store.lock().unwrap();
    let mut failed = false;
    match result {
        Some(Ok(details)) if guard.matches.get(&job.detail_id).is_none() => {
            guard.matches.insert(job.detail_id, details);
            guard.unsaved_matches += 1;
        }
        Some(Err(RiotError::NotFound)) => {
            guard.matches.insert(job.detail_id, CachedMatch::default());
        }
        Some(Err(_)) => failed = true,
        _ => {}
    }
    if let Some(entry) = guard.current(&job.request) {
        entry.outstanding = entry.outstanding.saturating_sub(1);
        guard.refresh(&job.request, failed);
    }
    // The final lookup may already have been filled by a teammate's request or have failed.
    if guard.unsaved_matches > 0 && (guard.unsaved_matches >= cfg.save_batch || flush_tail) {
        let storage = guard.storage.clone();
        let snapshot = guard.matches.snapshot();
        guard.unsaved_matches = 0;
        drop(guard);
        storage.save(&snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn loaded_stats_stay_pinned_mid_match_and_refresh_in_next_match() {
        let cfg = RiotConfig {
            career_fresh: Duration::ZERO,
            career_retry: Duration::ZERO,
            career_loading_timeout: Duration::ZERO,
            ..RiotConfig::default()
        };
        let mut entry = CareerEntry {
            stats: Stats::Empty,
            updated: Instant::now(),
            match_id: MatchId("one".into()),
            generation: 1,
            ids: vec![],
            loading_list: false,
            outstanding: 0,
            any_failure: false,
        };
        assert!(!entry.stale("one", &cfg));
        assert!(entry.stale("two", &cfg));
        let fresh_cfg = RiotConfig::default();
        assert!(!entry.stale("two", &fresh_cfg));
        entry.stats = Stats::Loading;
        assert!(!entry.stale("two", &fresh_cfg));
        assert!(entry.stale("two", &cfg));
        entry.stats = Stats::Unavailable;
        assert!(entry.stale("one", &cfg));
    }

    #[test]
    fn transient_history_error_preserves_ready_stats() {
        let cfg = RiotConfig {
            career_fresh: Duration::ZERO,
            ..RiotConfig::default()
        };
        let mut store = Store::new(MatchCacheStorage::new(Default::default(), 2), cfg);
        let key = CareerKey {
            player: PlayerId("p".into()),
            mode: Mode::Competitive,
        };
        let ready = Stats::Ready(rucon_core::Career {
            games: 5,
            win: 60,
            kd: 1.5,
            acs: 250,
            hs: Some(28),
        });
        let first = store.request(key.clone(), "m1", &cfg).1.unwrap();
        store.current(&first).unwrap().stats = ready;
        let second = store.request(key, "m2", &cfg).1.unwrap();
        // Simulate handle_history Err(_) preserving existing non-Loading stats.
        if let Some(entry) = store.current(&second) {
            entry.loading_list = false;
            if entry.stats == Stats::Loading {
                entry.stats = Stats::Unavailable;
            }
            entry.updated = Instant::now();
        }
        assert_eq!(store.current(&second).unwrap().stats, ready);
    }

    #[test]
    fn a_late_result_cannot_overwrite_a_newer_request() {
        let cfg = RiotConfig {
            career_loading_timeout: Duration::ZERO,
            ..RiotConfig::default()
        };
        let mut store = Store::new(MatchCacheStorage::new(Default::default(), 2), cfg);
        let key = CareerKey {
            player: PlayerId("p".into()),
            mode: Mode::Competitive,
        };
        let first = store.request(key.clone(), "m1", &cfg).1.unwrap();
        store.current(&first).unwrap().updated = Instant::now() - Duration::from_secs(1);
        let second = store.request(key, "m2", &cfg).1.unwrap();
        store.refresh(&first, true);
        assert!(store.current(&first).is_none());
        assert_eq!(store.current(&second).unwrap().stats, Stats::Loading);
    }
}
