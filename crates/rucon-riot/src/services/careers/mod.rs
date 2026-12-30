//! Background priority-scheduled career & MMR worker pool.

mod index;
mod queue;
use index::MatchIndex;

use crate::{
    cache::Lru,
    config::RiotConfig,
    dto::{match_data::MatchHistoryResponse, mmr::RankSummary},
    error::RiotError,
    repositories::MatchRepository,
    services::ranks::RankDirectory,
    storage::{CachedMatch, MatchCacheStorage},
    transport::{RiotClient, with_rate_limit_retry},
};
use queue::{DetailJob, Job, SharedQueue};
use rucon_core::{HISTORY_LIMIT, Mode, Stats, summarize};
use std::{
    sync::{Arc, Mutex, mpsc::Sender},
    thread,
    time::Instant,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PlayerId(String);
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
        let games: Vec<_> = entry
            .ids
            .iter()
            .filter_map(|id| {
                self.matches
                    .get(id)?
                    .games
                    .get(&request.key.player.0)
                    .copied()
            })
            .collect();
        if let Some(career) = summarize(&games) {
            entry.stats = Stats::Ready(career);
        } else if entry.outstanding == 0 {
            entry.stats = if entry.any_failure {
                Stats::Unavailable
            } else {
                Stats::Empty
            };
        }
        entry.updated = Instant::now();
    }
}

pub(crate) struct CareerService {
    cfg: RiotConfig,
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

impl CareerService {
    pub(crate) fn cancel(&self) {
        self.queue.close();
        self.ranks.cancel_pending();
    }
    pub(crate) fn new(
        client: &Arc<RiotClient>,
        ranks: Arc<RankDirectory>,
        storage: MatchCacheStorage,
        cfg: RiotConfig,
        wake: &Sender<()>,
        matches: &Arc<MatchRepository>,
    ) -> Self {
        let queue = Arc::new(SharedQueue::default());
        let store = Arc::new(Mutex::new(Store::new(storage, cfg)));
        let mut workers = Vec::with_capacity(cfg.career_workers);
        for i in 0..cfg.career_workers {
            let (client, ranks, store, queue, repository, wake) = (
                client.clone(),
                ranks.clone(),
                store.clone(),
                queue.clone(),
                matches.clone(),
                wake.clone(),
            );
            workers.push(
                thread::Builder::new()
                    .name(format!("riot-career-{i}"))
                    .spawn(move || worker(&client, &ranks, &store, &queue, &repository, cfg, &wake))
                    .expect("failed to start career worker"),
            );
        }
        Self {
            cfg,
            ranks,
            queue,
            store,
            workers,
        }
    }

    /// Immediately queues rank & career fetches for every player in the lobby
    /// so workers start concurrently with party and name resolution.
    pub(crate) fn prime<'a>(
        &self,
        puuids: impl IntoIterator<Item = &'a str>,
        mode: Mode,
        match_id: &str,
    ) {
        for puuid in puuids {
            let _ = self.get(puuid, mode, match_id);
        }
    }

    /// Returns cached `(Stats, RankSummary)` and queues fetches if needed.
    /// Already-loaded entries stay pinned for the rest of `match_id`.
    pub(crate) fn get(&self, puuid: &str, mode: Mode, match_id: &str) -> (Stats, RankSummary) {
        let mode = mode.career_mode();
        if self
            .ranks
            .claim_if_stale(puuid, match_id, self.cfg.career_fresh)
        {
            self.queue.push_rank(puuid.to_owned(), match_id.to_owned());
        }
        let ranks = self.ranks.get(puuid).unwrap_or_default();

        let key = CareerKey {
            player: PlayerId(puuid.to_owned()),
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

fn worker(
    client: &RiotClient,
    ranks: &RankDirectory,
    store: &Mutex<Store>,
    queue: &SharedQueue,
    repository: &MatchRepository,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
    while let Some(job) = queue.pop() {
        match job {
            Job::Rank(puuid, match_id) => {
                let _ = ranks.fetch_and_store(client, &puuid, &match_id);
            }
            Job::History(request) => {
                handle_history(client, store, queue, cfg, &request);
            }
            Job::Detail(job) => {
                handle_detail(repository, store, cfg, job);
                queue.finish_detail();
            }
        }
        if wake.send(()).is_err() {
            return;
        }
    }
}

fn handle_history(
    client: &RiotClient,
    store: &Mutex<Store>,
    queue: &SharedQueue,
    cfg: RiotConfig,
    request: &Request,
) {
    if store.lock().unwrap().current(request).is_none() {
        return;
    }
    let puuid = &request.key.player.0;
    let mode = request.key.mode;
    let list = with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, || {
        client.pd::<MatchHistoryResponse>(&format!(
            "/match-history/v1/history/{puuid}?startIndex=0&endIndex={HISTORY_LIMIT}&queue={}",
            mode.queue_id()
        ))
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
                entry.stats = Stats::Unavailable;
                entry.updated = Instant::now();
            }
            return;
        }
    };
    let mut guard = store.lock().unwrap();
    let missing: Vec<_> = ids
        .iter()
        .enumerate()
        .filter(|(_, id)| guard.matches.get(id).is_none())
        .map(|(pass, id)| (pass, id.clone()))
        .collect();
    let Some(entry) = guard.current(request) else {
        return;
    };
    entry.ids = ids;
    entry.outstanding = missing.len();
    guard.refresh(request, false);
    drop(guard);
    for (pass, detail_id) in missing {
        queue.push_detail(DetailJob {
            request: request.clone(),
            detail_id,
            pass,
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
    let result = (!cached).then(|| repository.get(&job.detail_id, usize::from(!has_stats)));
    let result = result.map(|r| r.map(|details| CachedMatch::from_details(&details)));
    let mut pending_save = None;
    let mut guard = store.lock().unwrap();
    let mut failed = false;
    match result {
        Some(Ok(details)) if guard.matches.get(&job.detail_id).is_none() => {
            guard.matches.insert(job.detail_id, details);
            guard.unsaved_matches += 1;
            if guard.unsaved_matches >= cfg.save_batch {
                pending_save = Some((guard.storage.clone(), guard.matches.snapshot()));
                guard.unsaved_matches = 0;
            }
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
    drop(guard);
    if let Some((storage, snapshot)) = pending_save {
        storage.save(&snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn loaded_stats_stay_pinned_mid_match_and_refresh_in_next_match() {
        let cfg = RiotConfig::default();
        let old = Instant::now() - cfg.career_fresh - Duration::from_secs(60);
        let mut entry = CareerEntry {
            stats: Stats::Empty,
            updated: old,
            match_id: MatchId("one".into()),
            generation: 1,
            ids: vec![],
            outstanding: 0,
            any_failure: false,
        };
        assert!(!entry.stale("one", &cfg));
        assert!(entry.stale("two", &cfg));
        entry.updated = Instant::now();
        assert!(!entry.stale("two", &cfg));
        entry.stats = Stats::Loading;
        assert!(!entry.stale("two", &cfg));
        entry.updated = old;
        assert!(entry.stale("two", &cfg));
        entry.stats = Stats::Unavailable;
        assert!(entry.stale("one", &cfg));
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
