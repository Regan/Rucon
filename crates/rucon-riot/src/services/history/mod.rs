//! On-demand loader for the local player's recent match history and full
//! post-game scoreboards, with parallel MMR rank & RR hydration.

mod scoreboard;
#[cfg(test)]
mod tests;

use crate::{
    config::RiotConfig,
    dto::{
        match_data::MatchHistoryResponse,
        mmr::{CompetitiveUpdates, RankSummary},
    },
    error::RiotError,
    repositories::MatchRepository,
    services::{names::NameDirectory, ranks::RankDirectory},
    storage::{Catalog, HistoryCacheStorage},
    transport::{RiotClient, with_rate_limit_retry},
};
use rucon_core::{HistoryEntry, HistoryState, Mode, RankTier};
use scoreboard::{apply_rank_summary, build_entry, set_player_rank};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
};

pub(crate) struct HistoryDependencies {
    pub(crate) client: Arc<RiotClient>,
    pub(crate) names: Arc<NameDirectory>,
    pub(crate) ranks: Arc<RankDirectory>,
    pub(crate) catalog: Arc<RwLock<Catalog>>,
    pub(crate) matches: Arc<MatchRepository>,
}

#[derive(PartialEq, Eq)]
enum Command {
    RefreshList,
    HydrateMatchRanks(String),
}

#[derive(Default)]
struct Commands {
    pending: VecDeque<Command>,
    closed: bool,
}

struct Shared {
    matches: Arc<MatchRepository>,
    state: Mutex<Arc<HistoryState>>,
    cache: Mutex<HashMap<String, Arc<HistoryEntry>>>,
    storage: HistoryCacheStorage,
    catalog: Arc<RwLock<Catalog>>,
    commands: Mutex<Commands>,
    ready: Condvar,
}

pub(crate) struct MatchHistoryService {
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for MatchHistoryService {
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl MatchHistoryService {
    pub(crate) fn new(
        deps: HistoryDependencies,
        storage: HistoryCacheStorage,
        cfg: RiotConfig,
        wake: Sender<()>,
    ) -> Self {
        let HistoryDependencies {
            client,
            names,
            ranks,
            catalog,
            matches,
        } = deps;
        let initial_cache = storage
            .load()
            .into_iter()
            .filter(|(_, entry)| {
                entry
                    .players
                    .iter()
                    .any(|p| p.local && p.puuid == client.puuid)
            })
            .map(|(id, e)| (id, Arc::new(e)))
            .collect();
        let shared = Arc::new(Shared {
            matches,
            state: Mutex::new(Arc::default()),
            cache: Mutex::new(initial_cache),
            storage,
            catalog,
            commands: Mutex::default(),
            ready: Condvar::new(),
        });
        let worker_shared = shared.clone();
        let worker = thread::Builder::new()
            .name("riot-history".into())
            .spawn(move || worker(&client, &names, &ranks, &worker_shared, cfg, &wake))
            .expect("failed to start match history worker");
        Self {
            shared,
            worker: Some(worker),
        }
    }

    pub(crate) fn cancel(&self) {
        self.shared.commands.lock().unwrap().closed = true;
        self.shared.ready.notify_all();
    }

    pub(crate) fn request(&self) {
        self.enqueue(Command::RefreshList);
    }

    pub(crate) fn request_match_ranks(&self, match_id: String) {
        self.enqueue(Command::HydrateMatchRanks(match_id));
    }

    pub(crate) fn state(&self) -> Arc<HistoryState> {
        self.shared.state.lock().unwrap().clone()
    }

    fn enqueue(&self, cmd: Command) {
        let mut commands = self.shared.commands.lock().unwrap();
        if commands.closed || commands.pending.contains(&cmd) {
            return;
        }
        commands.pending.push_back(cmd);
        self.shared.ready.notify_one();
    }
}

fn worker(
    client: &RiotClient,
    names: &NameDirectory,
    ranks: &RankDirectory,
    shared: &Shared,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
    loop {
        let cmd = {
            let mut guard = shared.commands.lock().unwrap();
            loop {
                if guard.closed {
                    return;
                }
                if let Some(cmd) = guard.pending.pop_front() {
                    break cmd;
                }
                guard = shared.ready.wait(guard).unwrap();
            }
        };
        match cmd {
            Command::RefreshList => fetch_all(client, names, ranks, shared, cfg, wake),
            Command::HydrateMatchRanks(match_id) => {
                hydrate_match_ranks(
                    client,
                    ranks,
                    shared,
                    &match_id,
                    cfg.history_rank_workers,
                    wake,
                );
            }
        }
    }
}

fn publish_state(shared: &Shared, next: HistoryState, wake: &Sender<()>) {
    *shared.state.lock().unwrap() = Arc::new(next);
    let _ = wake.send(());
}

fn fetch_all(
    client: &RiotClient,
    names: &NameDirectory,
    ranks: &RankDirectory,
    shared: &Shared,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
    let existing = shared.state.lock().unwrap().entries().to_vec();
    publish_state(shared, HistoryState::Loading(existing), wake);

    // Fetch the local player's current competitive rank & RR once so match cards show both.
    let local_summary = ranks.get_or_fetch(client, &client.puuid);

    let list = with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, || {
        client.pd::<MatchHistoryResponse>(&format!(
            "/match-history/v1/history/{}?startIndex=0&endIndex={}",
            client.puuid, cfg.history_list_limit
        ))
    });
    let ids: Vec<String> = match list {
        Ok(list) => list
            .history
            .into_iter()
            .take(cfg.history_list_limit)
            .map(|e| e.match_id)
            .collect(),
        Err(e) => {
            publish_state(shared, HistoryState::Error(e.to_string()), wake);
            return;
        }
    };

    let catalog = shared.catalog.read().unwrap().clone();
    let mut entries = Vec::with_capacity(ids.len());
    let mut cache_dirty = false;
    let mut interrupted = false;

    for id in ids {
        if shared.commands.lock().unwrap().closed {
            return;
        }
        if let Some(mut cached) = shared.cache.lock().unwrap().get(&id).cloned() {
            apply_cached_ranks(ranks, Arc::make_mut(&mut cached), local_summary);
            entries.push(cached);
            publish_state(shared, HistoryState::Loading(entries.clone()), wake);
            continue;
        }

        match shared.matches.get(&id, cfg.retry_attempts) {
            Ok(details) => {
                if let Some(mut entry) = build_entry(&details, &client.puuid, &catalog) {
                    hydrate_names(client, names, &mut entry);
                    apply_cached_ranks(ranks, &mut entry, local_summary);
                    let entry = Arc::new(entry);
                    {
                        let mut cache = shared.cache.lock().unwrap();
                        cache.insert(entry.match_id.clone(), entry.clone());
                        if cache.len() > cfg.max_cached_history
                            && let Some(oldest) =
                                cache.values().min_by_key(|e| e.started_ms).cloned()
                        {
                            cache.remove(&oldest.match_id);
                        }
                    }
                    cache_dirty = true;
                    entries.push(entry);
                    publish_state(shared, HistoryState::Loading(entries.clone()), wake);
                }
            }
            Err(RiotError::NotFound) => continue,
            Err(e) => {
                if entries.is_empty() {
                    let message = match e {
                        RiotError::RateLimited(_) => {
                            "Rate limited by Riot — try again shortly".into()
                        }
                        other => other.to_string(),
                    };
                    publish_state(shared, HistoryState::Error(message), wake);
                    return;
                }
                interrupted = true;
                break;
            }
        }
    }

    // Cards are already visible. Only request the local player's missing changes,
    // once per refresh, and never follow a failed detail request with more traffic.
    if !interrupted
        && !shared.commands.lock().unwrap().closed
        && fill_rr_changes(&mut entries, &client.puuid, || {
            client.pd(&format!(
                "/mmr/v1/players/{}/competitiveupdates?startIndex=0&endIndex={}&queue=competitive",
                client.puuid, cfg.history_list_limit
            ))
        })
    {
        let mut cache = shared.cache.lock().unwrap();
        for entry in &entries {
            if entry.local_rr_change.is_some()
                && let Some(stored) = cache.get_mut(&entry.match_id)
            {
                *stored = Arc::clone(entry);
            }
        }
        cache_dirty = true;
    }
    publish_state(shared, HistoryState::Ready(entries), wake);
    if cache_dirty {
        let snapshot = shared.cache.lock().unwrap().clone();
        shared.storage.save(&snapshot);
    }
}

fn fill_rr_changes(
    entries: &mut [Arc<HistoryEntry>],
    subject: &str,
    fetch: impl FnOnce() -> Result<CompetitiveUpdates, RiotError>,
) -> bool {
    let mut missing = entries
        .iter_mut()
        .filter(|entry| {
            entry.mode == Mode::Competitive
                && entry.local_rr_change.is_none()
                && !entry.match_id.is_empty()
        })
        .peekable();
    if missing.peek().is_none() {
        return false;
    }
    let Ok(updates) = fetch() else {
        return false;
    };
    if updates.subject != subject {
        return false;
    }
    let mut changed = false;
    for entry in missing {
        if let Some(delta) = updates
            .matches
            .iter()
            .find(|update| update.match_id == entry.match_id)
            .and_then(|update| update.ranked_rating_earned)
        {
            Arc::make_mut(entry).local_rr_change = Some(delta);
            changed = true;
        }
    }
    changed
}

/// Fills missing ranks and current RR concurrently across scoped worker threads
/// when the user opens a match's scoreboard.
fn hydrate_match_ranks(
    client: &RiotClient,
    ranks: &RankDirectory,
    shared: &Shared,
    match_id: &str,
    workers: usize,
    wake: &Sender<()>,
) {
    let missing_puuids: VecDeque<String> = {
        let cache = shared.cache.lock().unwrap();
        let Some(entry) = cache.get(match_id) else {
            return;
        };
        entry
            .players
            .iter()
            .filter(|p| {
                p.rank.is_none() || (p.rr.is_none() && p.rank.is_some_and(RankTier::is_ranked))
            })
            .map(|p| p.puuid.clone())
            .collect()
    };
    if missing_puuids.is_empty() {
        return;
    }

    let worker_count = workers.max(1).min(missing_puuids.len());
    let pending = Mutex::new(missing_puuids);
    let updated = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| {
                loop {
                    if shared.commands.lock().unwrap().closed {
                        return;
                    }
                    let Some(puuid) = pending.lock().unwrap().pop_front() else {
                        return;
                    };
                    let Some(summary) = ranks.get_or_fetch(client, &puuid) else {
                        continue;
                    };
                    if let Some(cached) = shared.cache.lock().unwrap().get_mut(match_id) {
                        set_player_rank(Arc::make_mut(cached), &puuid, summary);
                        updated.store(true, Ordering::Release);
                    }
                    {
                        let mut state = shared.state.lock().unwrap();
                        let list = match Arc::make_mut(&mut state) {
                            HistoryState::Loading(v) | HistoryState::Ready(v) => Some(v),
                            _ => None,
                        };
                        if let Some(v) = list
                            && let Some(entry) = v.iter_mut().find(|e| e.match_id == match_id)
                        {
                            set_player_rank(Arc::make_mut(entry), &puuid, summary);
                        }
                    }
                    let _ = wake.send(());
                }
            });
        }
    });
    if updated.load(Ordering::Acquire) {
        let snapshot = shared.cache.lock().unwrap().clone();
        shared.storage.save(&snapshot);
    }
}

fn apply_cached_ranks(
    ranks: &RankDirectory,
    entry: &mut HistoryEntry,
    local_summary: Option<RankSummary>,
) {
    if let Some(summary) = local_summary {
        apply_rank_summary(&mut entry.local_rank, &mut entry.local_rr, summary);
    }
    for p in &mut entry.players {
        let summary = if p.local {
            local_summary
        } else {
            ranks.get(&p.puuid)
        };
        if let Some(summary) = summary {
            apply_rank_summary(&mut p.rank, &mut p.rr, summary);
        }
    }
}

fn hydrate_names(client: &RiotClient, names: &NameDirectory, entry: &mut HistoryEntry) {
    let mut missing = Vec::new();
    for p in &mut entry.players {
        if let Some(id) = &p.riot_id {
            names.remember(p.puuid.clone(), id.clone());
        } else if let Some(cached) = names.get(&p.puuid) {
            p.riot_id = Some(cached);
        } else {
            missing.push(p.puuid.clone());
        }
    }
    if missing.is_empty() {
        return;
    }
    names.resolve_missing(client, &missing);
    for p in &mut entry.players {
        if p.riot_id.is_none() {
            p.riot_id = names.get(&p.puuid);
        }
    }
}
