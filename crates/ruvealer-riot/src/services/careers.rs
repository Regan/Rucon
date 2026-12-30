//! Background priority-scheduled career & MMR worker pool.
//!
//! Work executes in three priority stages to stay well inside Riot's rate limits:
//! 1. Ranks & RR (`/mmr/v1/players`) for all lobby players (~0.5s).
//! 2. Recent match ID lists (`/match-history/v1/history`) for all lobby players.
//! 3. Match details (`/match-details/v1/matches`), round-robin one match per player
//!    per pass, persisted to disk and deduplicated across shared matches.

use crate::{
    config::RiotConfig,
    dto::{
        match_data::{MatchDetailsResponse, MatchHistoryResponse},
        mmr::{ContentResponse, MmrResponse, RankSummary, SeasonIndex},
    },
    error::{Result, RiotError},
    storage::{CachedMatch, MatchCacheStorage},
    transport::{RiotClient, with_rate_limit_retry},
};
use ruvealer_core::{Career, CompletedGame, HISTORY_LIMIT, Mode, Stats, summarize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

struct Store {
    stats: HashMap<(String, Mode), (Stats, Instant, String)>,
    ranks: HashMap<String, (RankSummary, Instant, String)>,
    rank_pending: HashSet<String>,
    player_matches: HashMap<(String, Mode), Vec<String>>,
    matches: HashMap<String, CachedMatch>,
    seasons: Option<Arc<SeasonIndex>>,
    detail_backoff: Option<Instant>,
    unsaved_matches: usize,
    storage: MatchCacheStorage,
}

impl Store {
    fn new(storage: MatchCacheStorage) -> Self {
        let matches = storage.load();
        Self {
            stats: HashMap::new(),
            ranks: HashMap::new(),
            rank_pending: HashSet::new(),
            player_matches: HashMap::new(),
            matches,
            seasons: None,
            detail_backoff: None,
            unsaved_matches: 0,
            storage,
        }
    }

    fn summarize_player(&self, puuid: &str, mode: Mode) -> Option<Career> {
        let ids = self.player_matches.get(&(puuid.to_owned(), mode))?;
        let games: Vec<CompletedGame> = ids
            .iter()
            .filter_map(|id| self.matches.get(id)?.games.get(puuid).copied())
            .collect();
        summarize(&games)
    }
}

struct DetailJob {
    puuid: String,
    mode: Mode,
    match_id: String,
    detail_id: String,
    pass: usize,
    is_last: bool,
}

enum Job {
    Rank(String, String),
    History(String, Mode, String),
    Detail(DetailJob),
}

struct PriorityQueue {
    ranks: VecDeque<(String, String)>,
    history: VecDeque<(String, Mode, String)>,
    details: [VecDeque<DetailJob>; HISTORY_LIMIT],
    closed: bool,
}

impl Default for PriorityQueue {
    fn default() -> Self {
        Self {
            ranks: VecDeque::new(),
            history: VecDeque::new(),
            details: std::array::from_fn(|_| VecDeque::new()),
            closed: false,
        }
    }
}

struct SharedQueue {
    state: Mutex<PriorityQueue>,
    ready: Condvar,
}

impl SharedQueue {
    fn push_rank(&self, puuid: String, match_id: String) {
        self.state
            .lock()
            .unwrap()
            .ranks
            .push_back((puuid, match_id));
        self.ready.notify_one();
    }

    fn push_history(&self, puuid: String, mode: Mode, match_id: String) {
        self.state
            .lock()
            .unwrap()
            .history
            .push_back((puuid, mode, match_id));
        self.ready.notify_one();
    }

    fn push_detail(&self, job: DetailJob) {
        let pass = job.pass.min(HISTORY_LIMIT - 1);
        self.state.lock().unwrap().details[pass].push_back(job);
        self.ready.notify_one();
    }

    fn pop(&self) -> Option<Job> {
        let mut q = self.state.lock().unwrap();
        loop {
            if let Some((puuid, match_id)) = q.ranks.pop_front() {
                return Some(Job::Rank(puuid, match_id));
            }
            if let Some((puuid, mode, match_id)) = q.history.pop_front() {
                return Some(Job::History(puuid, mode, match_id));
            }
            for bucket in &mut q.details {
                if let Some(job) = bucket.pop_front() {
                    return Some(Job::Detail(job));
                }
            }
            if q.closed {
                return None;
            }
            q = self.ready.wait(q).unwrap();
        }
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.ready.notify_all();
    }
}

pub(crate) struct CareerService {
    cfg: RiotConfig,
    queue: Arc<SharedQueue>,
    store: Arc<Mutex<Store>>,
}

impl Drop for CareerService {
    fn drop(&mut self) {
        self.queue.close();
        let store = self.store.lock().unwrap();
        if store.unsaved_matches > 0 {
            store.storage.save(&store.matches);
        }
    }
}

impl CareerService {
    pub(crate) fn new(
        client: Arc<RiotClient>,
        storage: MatchCacheStorage,
        cfg: RiotConfig,
        wake: Sender<()>,
    ) -> Self {
        let queue = Arc::new(SharedQueue {
            state: Mutex::new(PriorityQueue::default()),
            ready: Condvar::new(),
        });
        let store = Arc::new(Mutex::new(Store::new(storage)));
        let detail_lock = Arc::new(Mutex::new(()));
        for i in 0..cfg.career_workers {
            let (client, store, queue, detail_lock, wake) = (
                client.clone(),
                store.clone(),
                queue.clone(),
                detail_lock.clone(),
                wake.clone(),
            );
            thread::Builder::new()
                .name(format!("riot-career-{i}"))
                .spawn(move || worker(&client, &store, &queue, &detail_lock, cfg, &wake))
                .expect("failed to start career worker");
        }
        Self { cfg, queue, store }
    }

    /// Returns cached `(Stats, RankSummary)` and queues fetches if needed.
    /// Already-loaded entries stay pinned for the rest of `match_id`.
    pub(crate) fn get(&self, puuid: &str, mode: Mode, match_id: &str) -> (Stats, RankSummary) {
        let mode = mode.career_mode();
        let mut store = self.store.lock().unwrap();

        let need_rank = !store.rank_pending.contains(puuid)
            && store
                .ranks
                .get(puuid)
                .is_none_or(|r| r.2 != match_id && r.1.elapsed() > self.cfg.career_fresh);
        if need_rank {
            store.rank_pending.insert(puuid.to_owned());
            self.queue.push_rank(puuid.to_owned(), match_id.to_owned());
        }

        let ranks = store.ranks.get(puuid).map(|r| r.0).unwrap_or_default();
        let key = (puuid.to_owned(), mode);
        if is_stale(store.stats.get(&key), match_id, &self.cfg) {
            let shown = match store.stats.get(&key).map(|s| s.0) {
                Some(s @ (Stats::Ready(_) | Stats::Empty)) => s,
                _ => Stats::Loading,
            };
            store
                .stats
                .insert(key.clone(), (shown, Instant::now(), match_id.to_owned()));
            self.queue
                .push_history(puuid.to_owned(), mode, match_id.to_owned());
        }
        (store.stats[&key].0, ranks)
    }

    /// Returns index pairs within `candidates` that shared a non-empty `partyId`
    /// in any cached match.
    pub(crate) fn shared_party_pairs(&self, candidates: &[&str]) -> Vec<(usize, usize)> {
        let store = self.store.lock().unwrap();
        let mut pairs = Vec::new();
        for i in 0..candidates.len() {
            for j in (i + 1)..candidates.len() {
                let linked = store.matches.values().any(|m| {
                    matches!(
                        (m.parties.get(candidates[i]), m.parties.get(candidates[j])),
                        (Some(a), Some(b)) if a == b
                    )
                });
                if linked {
                    pairs.push((i, j));
                }
            }
        }
        pairs
    }
}

fn is_stale(entry: Option<&(Stats, Instant, String)>, match_id: &str, cfg: &RiotConfig) -> bool {
    match entry {
        None => true,
        Some((Stats::Loading, at, _)) => at.elapsed() > cfg.career_loading_timeout,
        Some((Stats::Unavailable, at, _)) => at.elapsed() > cfg.career_retry,
        Some((_, at, last_match)) => last_match != match_id && at.elapsed() > cfg.career_fresh,
    }
}

fn worker(
    client: &RiotClient,
    store: &Mutex<Store>,
    queue: &SharedQueue,
    detail_lock: &Mutex<()>,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
    while let Some(job) = queue.pop() {
        match job {
            Job::Rank(puuid, match_id) => {
                let res = with_rate_limit_retry(2, Duration::from_secs(8), || {
                    fetch_ranks(client, store, &puuid)
                });
                let mut guard = store.lock().unwrap();
                guard.rank_pending.remove(&puuid);
                if let Ok(summary) = res {
                    guard
                        .ranks
                        .insert(puuid, (summary, Instant::now(), match_id));
                }
            }
            Job::History(puuid, mode, match_id) => {
                handle_history(client, store, queue, puuid, mode, match_id);
            }
            Job::Detail(job) => {
                handle_detail(client, store, detail_lock, cfg, job);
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
    puuid: String,
    mode: Mode,
    match_id: String,
) {
    let list = with_rate_limit_retry(2, Duration::from_secs(8), || {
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
            store.lock().unwrap().stats.insert(
                (puuid, mode),
                (Stats::Unavailable, Instant::now(), match_id),
            );
            return;
        }
    };
    if ids.is_empty() {
        store
            .lock()
            .unwrap()
            .stats
            .insert((puuid, mode), (Stats::Empty, Instant::now(), match_id));
        return;
    }

    let missing: Vec<(usize, String)> = {
        let mut guard = store.lock().unwrap();
        guard
            .player_matches
            .insert((puuid.clone(), mode), ids.clone());
        let missing: Vec<_> = ids
            .iter()
            .enumerate()
            .filter(|(_, id)| !guard.matches.contains_key(*id))
            .map(|(pass, id)| (pass, id.clone()))
            .collect();
        if let Some(career) = guard.summarize_player(&puuid, mode) {
            guard.stats.insert(
                (puuid.clone(), mode),
                (Stats::Ready(career), Instant::now(), match_id.clone()),
            );
        } else if missing.is_empty() {
            guard.stats.insert(
                (puuid.clone(), mode),
                (Stats::Empty, Instant::now(), match_id.clone()),
            );
        }
        missing
    };

    let last_idx = missing.len().saturating_sub(1);
    for (idx, (pass, detail_id)) in missing.into_iter().enumerate() {
        queue.push_detail(DetailJob {
            puuid: puuid.clone(),
            mode,
            match_id: match_id.clone(),
            detail_id,
            pass,
            is_last: idx == last_idx,
        });
    }
}

fn handle_detail(
    client: &RiotClient,
    store: &Mutex<Store>,
    detail_lock: &Mutex<()>,
    cfg: RiotConfig,
    job: DetailJob,
) {
    let _serial = detail_lock.lock().unwrap();
    let already_cached = store.lock().unwrap().matches.contains_key(&job.detail_id);

    if !already_cached {
        let (has_stats, in_backoff) = {
            let guard = store.lock().unwrap();
            let has_stats = matches!(
                guard.stats.get(&(job.puuid.clone(), job.mode)),
                Some((Stats::Ready(_), _, _))
            );
            let in_backoff = guard
                .detail_backoff
                .is_some_and(|until| Instant::now() < until);
            (has_stats, in_backoff)
        };
        if in_backoff {
            if !has_stats && job.is_last {
                store.lock().unwrap().stats.insert(
                    (job.puuid, job.mode),
                    (Stats::Unavailable, Instant::now(), job.match_id),
                );
            }
            return;
        }

        thread::sleep(cfg.detail_pace);
        let retries = usize::from(!has_stats);
        match with_rate_limit_retry(retries, Duration::from_secs(8), || {
            client
                .pd::<MatchDetailsResponse>(&format!("/match-details/v1/matches/{}", job.detail_id))
        }) {
            Ok(details) => {
                let parsed = CachedMatch::from_details(&details);
                let mut guard = store.lock().unwrap();
                if guard.matches.len() >= cfg.max_cached_matches {
                    guard.matches.clear();
                }
                guard.matches.insert(job.detail_id.clone(), parsed);
                guard.unsaved_matches += 1;
                if guard.unsaved_matches >= 5 {
                    guard.storage.save(&guard.matches);
                    guard.unsaved_matches = 0;
                }
            }
            Err(RiotError::NotFound) => {
                store
                    .lock()
                    .unwrap()
                    .matches
                    .insert(job.detail_id.clone(), CachedMatch::default());
            }
            Err(RiotError::RateLimited(wait)) => {
                let mut guard = store.lock().unwrap();
                guard.detail_backoff = Some(Instant::now() + wait.max(Duration::from_secs(15)));
                if !has_stats && job.is_last {
                    guard.stats.insert(
                        (job.puuid, job.mode),
                        (Stats::Unavailable, Instant::now(), job.match_id),
                    );
                }
                return;
            }
            Err(_) => {
                if !has_stats && job.is_last {
                    store.lock().unwrap().stats.insert(
                        (job.puuid, job.mode),
                        (Stats::Unavailable, Instant::now(), job.match_id),
                    );
                }
                return;
            }
        }
    }

    let mut guard = store.lock().unwrap();
    if let Some(career) = guard.summarize_player(&job.puuid, job.mode) {
        guard.stats.insert(
            (job.puuid, job.mode),
            (Stats::Ready(career), Instant::now(), job.match_id),
        );
    } else if job.is_last {
        guard.stats.insert(
            (job.puuid, job.mode),
            (Stats::Empty, Instant::now(), job.match_id),
        );
    }
}

fn fetch_seasons(client: &RiotClient, store: &Mutex<Store>) -> Arc<SeasonIndex> {
    if let Some(s) = store.lock().unwrap().seasons.clone() {
        return s;
    }
    let Ok(content) = client.shared::<ContentResponse>("/content-service/v3/content") else {
        return Arc::default();
    };
    let index = Arc::new(SeasonIndex::from_content(&content));
    store.lock().unwrap().seasons = Some(index.clone());
    index
}

fn fetch_ranks(client: &RiotClient, store: &Mutex<Store>, puuid: &str) -> Result<RankSummary> {
    let mmr: MmrResponse = client.pd(&format!("/mmr/v1/players/{puuid}"))?;
    Ok(mmr.summarize(&fetch_seasons(client, store)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaded_stats_stay_pinned_mid_match_and_refresh_in_next_match() {
        let cfg = RiotConfig::default();
        let old = Instant::now() - cfg.career_fresh - Duration::from_secs(60);
        let ready = (Stats::Empty, old, "match-1".into());
        assert!(!is_stale(Some(&ready), "match-1", &cfg));
        assert!(is_stale(Some(&ready), "match-2", &cfg));

        let fresh = (Stats::Empty, Instant::now(), "match-1".into());
        assert!(!is_stale(Some(&fresh), "match-2", &cfg));

        let failed = (Stats::Unavailable, old, "match-1".into());
        assert!(is_stale(Some(&failed), "match-1", &cfg));

        let loading_fresh = (Stats::Loading, Instant::now(), "match-1".into());
        assert!(!is_stale(Some(&loading_fresh), "match-2", &cfg));

        let loading_stuck = (Stats::Loading, old, "match-1".into());
        assert!(is_stale(Some(&loading_stuck), "match-1", &cfg));
    }
}
