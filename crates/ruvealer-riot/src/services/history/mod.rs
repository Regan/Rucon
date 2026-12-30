//! On-demand loader for the local player's recent match history and full
//! post-game scoreboards, with parallel MMR rank & RR hydration.

mod scoreboard;

use crate::{
    config::RiotConfig,
    dto::{
        match_data::{MatchDetailsResponse, MatchHistoryResponse},
        mmr::RankSummary,
    },
    error::RiotError,
    services::{names::NameDirectory, ranks::RankDirectory},
    storage::{Catalog, HistoryCacheStorage},
    transport::{RiotClient, with_rate_limit_retry},
};
use ruvealer_core::{HistoryEntry, HistoryState, RankTier};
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

enum Command {
    RefreshList,
    HydrateMatchRanks(String),
}

struct Shared {
    state: Mutex<HistoryState>,
    cache: Mutex<HashMap<String, HistoryEntry>>,
    storage: HistoryCacheStorage,
    catalog: Arc<RwLock<Catalog>>,
    commands: Mutex<(VecDeque<Command>, bool)>,
    ready: Condvar,
}

pub(crate) struct MatchHistoryService {
    shared: Arc<Shared>,
}

impl Drop for MatchHistoryService {
    fn drop(&mut self) {
        self.shared.commands.lock().unwrap().1 = true;
        self.shared.ready.notify_all();
    }
}

impl MatchHistoryService {
    pub(crate) fn new(
        client: Arc<RiotClient>,
        names: Arc<NameDirectory>,
        ranks: Arc<RankDirectory>,
        catalog: Arc<RwLock<Catalog>>,
        storage: HistoryCacheStorage,
        cfg: RiotConfig,
        wake: Sender<()>,
    ) -> Self {
        let initial_cache = storage.load();
        let shared = Arc::new(Shared {
            state: Mutex::new(HistoryState::Idle),
            cache: Mutex::new(initial_cache),
            storage,
            catalog,
            commands: Mutex::new((VecDeque::new(), false)),
            ready: Condvar::new(),
        });
        let worker_shared = shared.clone();
        thread::Builder::new()
            .name("riot-history".into())
            .spawn(move || worker(&client, &names, &ranks, &worker_shared, cfg, &wake))
            .expect("failed to start match history worker");
        Self { shared }
    }

    pub(crate) fn request(&self) {
        self.enqueue(Command::RefreshList);
    }

    pub(crate) fn request_match_ranks(&self, match_id: String) {
        self.enqueue(Command::HydrateMatchRanks(match_id));
    }

    pub(crate) fn state(&self) -> HistoryState {
        self.shared.state.lock().unwrap().clone()
    }

    fn enqueue(&self, cmd: Command) {
        self.shared.commands.lock().unwrap().0.push_back(cmd);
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
                if let Some(cmd) = guard.0.pop_front() {
                    break cmd;
                }
                if guard.1 {
                    return;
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
    *shared.state.lock().unwrap() = next;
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

    for id in ids {
        if shared.commands.lock().unwrap().1 {
            return;
        }
        if let Some(mut cached) = shared.cache.lock().unwrap().get(&id).cloned() {
            apply_cached_ranks(ranks, &mut cached, local_summary);
            entries.push(cached);
            publish_state(shared, HistoryState::Loading(entries.clone()), wake);
            continue;
        }

        thread::sleep(cfg.detail_pace);
        match with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, || {
            client.pd::<MatchDetailsResponse>(&format!("/match-details/v1/matches/{id}"))
        }) {
            Ok(details) => {
                if let Some(mut entry) = build_entry(&details, &client.puuid, &catalog) {
                    hydrate_names(client, names, &mut entry);
                    apply_cached_ranks(ranks, &mut entry, local_summary);
                    shared
                        .cache
                        .lock()
                        .unwrap()
                        .insert(entry.match_id.clone(), entry.clone());
                    cache_dirty = true;
                    entries.push(entry);
                    publish_state(shared, HistoryState::Loading(entries.clone()), wake);
                }
            }
            Err(RiotError::NotFound) => continue,
            Err(RiotError::RateLimited(_)) => {
                if entries.is_empty() {
                    publish_state(
                        shared,
                        HistoryState::Error("Rate limited by Riot — try again shortly".into()),
                        wake,
                    );
                    return;
                }
                break;
            }
            Err(e) => {
                if entries.is_empty() {
                    publish_state(shared, HistoryState::Error(e.to_string()), wake);
                    return;
                }
                break;
            }
        }
    }

    publish_state(shared, HistoryState::Ready(entries), wake);
    if cache_dirty {
        let snapshot = shared.cache.lock().unwrap().clone();
        shared.storage.save(&snapshot);
    }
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
                    if shared.commands.lock().unwrap().1 {
                        return;
                    }
                    let Some(puuid) = pending.lock().unwrap().pop_front() else {
                        return;
                    };
                    let Some(summary) = ranks.get_or_fetch(client, &puuid) else {
                        continue;
                    };
                    if let Some(cached) = shared.cache.lock().unwrap().get_mut(match_id) {
                        set_player_rank(cached, &puuid, summary);
                        updated.store(true, Ordering::Release);
                    }
                    {
                        let mut state = shared.state.lock().unwrap();
                        let list = match &mut *state {
                            HistoryState::Loading(v) | HistoryState::Ready(v) => Some(v),
                            _ => None,
                        };
                        if let Some(v) = list
                            && let Some(entry) = v.iter_mut().find(|e| e.match_id == match_id)
                        {
                            set_player_rank(entry, &puuid, summary);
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
