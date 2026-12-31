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
    retry_at: Option<Instant>,
}

impl CareerEntry {
    fn stale(&self, match_id: &str, cfg: &RiotConfig) -> bool {
        if self.loading_list || self.outstanding > 0 {
            return self.match_id.0 != match_id
                || self.updated.elapsed() >= cfg.career_loading_timeout;
        }
        if let Some(deadline) = self.retry_at {
            return Instant::now() >= deadline;
        }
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
    saving: bool,
    save_after: Instant,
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
            saving: false,
            save_after: Instant::now(),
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
        let retry_ids = previous
            .filter(|e| e.retry_at.is_some() && e.match_id.0 == match_id && e.outstanding == 0)
            .map(|e| e.ids.clone())
            .unwrap_or_default();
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
                ids: retry_ids,
                loading_list: true,
                outstanding: 0,
                retry_at: None,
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

    fn list_failed(&mut self, request: &Request, error: &RiotError, cfg: RiotConfig) {
        if let Some(entry) = self.current(request) {
            entry.loading_list = false;
            entry.updated = Instant::now();
            if matches!(entry.stats, Stats::Loading) {
                entry.stats = Stats::Unavailable;
            }
            if matches!(error, RiotError::NotFound) {
                if entry.stats == Stats::Unavailable {
                    entry.stats = Stats::Empty;
                }
            } else {
                entry.retry_at = Some(error.retry_at(cfg.career_retry));
            }
        }
    }

    fn refresh(&mut self, request: &Request, retry_at: Option<Instant>) {
        let Some(entry) = self
            .stats
            .get_mut(&request.key)
            .filter(|e| e.generation == request.generation)
        else {
            return;
        };
        entry.retry_at = entry.retry_at.max(retry_at);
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
            if entry.retry_at.is_none() {
                entry.stats = Stats::Empty;
            } else if entry.stats == Stats::Loading {
                entry.stats = Stats::Unavailable;
            }
        }
        // Keep the bounded ID list for partial samples. Only misses are retried.
        if entry.outstanding == 0 && entry.retry_at.is_none() {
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
            let store = self
                .store
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        schedule_save_inner(&self.store, &self.queue, self.cfg);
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

    pub(super) fn schedule_rank(&self, puuid: &str, match_id: &str) {
        if self
            .ranks
            .claim_if_stale(puuid, match_id, self.cfg.career_fresh)
        {
            if self.ranks.needs_seasons() {
                self.queue.require_seasons();
            }
            self.queue.push_rank(puuid.to_owned(), match_id.to_owned());
        }
    }

    pub(super) fn schedule(&self, puuid: &Arc<str>, mode: Mode, match_id: &str) -> Option<Instant> {
        self.schedule_rank(puuid, match_id);
        let mode = mode.career_mode();

        let key = CareerKey {
            player: PlayerId(puuid.clone()),
            mode,
        };
        let mut store = self.store.lock().unwrap();
        let (_, request) = store.request(key.clone(), match_id, &self.cfg);
        if let Some(request) = request {
            self.queue.push_history(request);
        }
        store.stats.get(&key).and_then(|entry| {
            if entry.loading_list || entry.outstanding > 0 {
                Some(entry.updated + self.cfg.career_loading_timeout)
            } else {
                entry.retry_at
            }
        })
    }

    pub(super) fn snapshot(&self, puuid: &Arc<str>, mode: Mode) -> (Stats, RankSummary) {
        let key = CareerKey {
            player: PlayerId(puuid.clone()),
            mode: mode.career_mode(),
        };
        let stats = self
            .store
            .lock()
            .unwrap()
            .stats
            .get(&key)
            .map_or(Stats::Loading, |entry| entry.stats);
        (stats, self.ranks.get(puuid).unwrap_or_default())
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
            Job::Seasons => {
                deps.ranks.seasons(deps.client.as_ref());
                deps.queue.finish_seasons();
            }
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
                schedule_save(deps);
            }
            Job::Detail(job) => {
                handle_detail(&deps.repository, &deps.store, deps.cfg, job);
                deps.queue.finish_detail();
                let _ = deps.wake.send(crate::Wake::Roster);
                schedule_save(deps);
                continue;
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
    let retained = {
        let mut guard = store.lock().unwrap();
        let Some(entry) = guard.current(request) else {
            return;
        };
        std::mem::take(&mut entry.ids)
    };
    let ids = if retained.is_empty() {
        let list = with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, cancel, || {
            client.match_history(
                &request.key.player.0,
                HISTORY_LIMIT,
                Some(request.key.mode.queue_id()),
            )
        });
        match list {
            Ok(list) => list
                .history
                .into_iter()
                .take(HISTORY_LIMIT)
                .map(|e| e.match_id)
                .collect(),
            Err(error) => {
                store.lock().unwrap().list_failed(request, &error, cfg);
                return;
            }
        }
    } else {
        retained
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
    guard.refresh(request, None);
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
    let mut retry_at = None;
    match result {
        Some(Ok(details)) if guard.matches.get(&job.detail_id).is_none() => {
            guard.matches.insert(job.detail_id, details);
            guard.unsaved_matches += 1;
        }
        Some(Err(RiotError::NotFound)) => {
            guard.matches.insert(job.detail_id, CachedMatch::default());
        }
        Some(Err(error)) => retry_at = Some(error.retry_at(cfg.career_retry)),
        _ => {}
    }
    if let Some(entry) = guard.current(&job.request) {
        entry.outstanding = entry.outstanding.saturating_sub(1);
        guard.refresh(&job.request, retry_at);
    }
    // The final lookup may already have been filled by a teammate's request or have failed.
}

fn schedule_save(deps: &WorkerDeps) {
    schedule_save_inner(&deps.store, &deps.queue, deps.cfg);
}

fn schedule_save_inner(store: &Arc<Mutex<Store>>, queue: &Arc<SharedQueue>, cfg: RiotConfig) {
    let mut guard = store.lock().unwrap();
    if guard.saving
        || guard.unsaved_matches == 0
        || Instant::now() < guard.save_after
        || (guard.unsaved_matches < cfg.save_batch && !queue.detail_queue_empty())
    {
        return;
    }
    guard.saving = true;
    drop(guard);
    let store = store.clone();
    let worker_queue = queue.clone();
    let save_batch = cfg.save_batch;
    let retry = cfg.detail_backoff;
    queue.push_background(Box::new(move || {
        loop {
            let (storage, snapshot, count) = {
                let guard = store.lock().unwrap();
                (
                    guard.storage.clone(),
                    guard.matches.snapshot(),
                    guard.unsaved_matches,
                )
            };
            let saved = storage.save(&snapshot);
            let mut guard = store.lock().unwrap();
            if saved {
                guard.unsaved_matches = guard.unsaved_matches.saturating_sub(count);
                if guard.unsaved_matches >= save_batch
                    || (guard.unsaved_matches > 0 && worker_queue.detail_queue_empty())
                {
                    continue;
                }
            } else {
                guard.save_after = Instant::now() + retry;
            }
            guard.saving = false;
            break;
        }
    }));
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
            retry_at: None,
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
        let entry = store.current(&first).unwrap();
        entry.stats = ready;
        entry.loading_list = false;
        let second = store.request(key.clone(), "m2", &cfg).1.unwrap();
        store.list_failed(&second, &RiotError::Http("offline".into()), cfg);
        assert_eq!(store.current(&second).unwrap().stats, ready);
        assert!(store.request(key.clone(), "m2", &cfg).1.is_none());
        store.current(&second).unwrap().retry_at = Some(Instant::now());
        assert!(store.request(key, "m2", &cfg).1.is_some());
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
        store.refresh(&first, Some(Instant::now()));
        assert!(store.current(&first).is_none());
        assert_eq!(store.current(&second).unwrap().stats, Stats::Loading);
    }

    #[test]
    fn partial_sample_recovers_in_place_only_after_the_server_deadline() {
        let cfg = RiotConfig::default();
        let mut store = Store::new(MatchCacheStorage::new(Default::default(), 10), cfg);
        let key = CareerKey {
            player: PlayerId("me".into()),
            mode: Mode::Competitive,
        };
        let request = store.request(key.clone(), "live", &cfg).1.unwrap();
        let entry = store.current(&request).unwrap();
        entry.loading_list = false;
        entry.ids = vec!["good".into(), "missing".into()];
        let mut game = CachedMatch::default();
        game.games.insert(
            "me".into(),
            rucon_core::CompletedGame {
                rounds: 12,
                ..Default::default()
            },
        );
        store.matches.insert("good".into(), game);
        let deadline = RiotError::RateLimited(Duration::from_secs(180)).retry_at(cfg.career_retry);
        store.refresh(&request, Some(deadline));
        let (stats, retry) = store.request(key.clone(), "live", &cfg);
        assert!(matches!(stats, Stats::Ready(c) if c.games == 1));
        assert!(retry.is_none());
        assert!(deadline > Instant::now() + cfg.career_retry);
        store.current(&request).unwrap().retry_at = Some(Instant::now());
        let retry = store.request(key.clone(), "live", &cfg).1.unwrap();
        assert!(store.current(&request).is_none());
        let entry = store.current(&retry).unwrap();
        assert_eq!(entry.ids, ["good", "missing"]);
        entry.loading_list = false;
        let mut game = CachedMatch::default();
        game.games.insert(
            "me".into(),
            rucon_core::CompletedGame {
                rounds: 10,
                ..Default::default()
            },
        );
        store.matches.insert("missing".into(), game);
        store.refresh(&retry, None);
        let (stats, next) = store.request(key, "live", &cfg);
        assert!(matches!(stats, Stats::Ready(c) if c.games == 2));
        assert!(next.is_none());
    }
}
