//! On-demand loader for the local player's recent match history and full
//! post-game scoreboards, with parallel MMR rank & RR hydration.

mod scoreboard;
#[cfg(test)]
mod tests;

use crate::{
    config::RiotConfig,
    dto::mmr::{CompetitiveUpdates, RankSummary},
    error::RiotError,
    repositories::MatchRepository,
    services::{careers::BackgroundPool, names::NameDirectory, ranks::RankDirectory},
    storage::{Catalog, HistoryCacheStorage},
    transport::{CancelToken, RiotApi, with_rate_limit_retry},
};
use rucon_core::{HistoryEntry, HistoryState, Mode};
use scoreboard::{apply_rank_summary, build_entry, rank_summary_would_change, set_player_rank};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        mpsc::{self, Sender},
    },
    thread,
};

pub(crate) struct HistoryDependencies {
    pub(crate) pool: BackgroundPool,
    pub(crate) client: Arc<dyn RiotApi>,
    pub(crate) names: Arc<NameDirectory>,
    pub(crate) ranks: Arc<RankDirectory>,
    pub(crate) catalog: Arc<RwLock<Arc<Catalog>>>,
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
    pool: BackgroundPool,
    matches: Arc<MatchRepository>,
    state: Mutex<Arc<HistoryState>>,
    cache: Mutex<HashMap<String, Arc<HistoryEntry>>>,
    storage: HistoryCacheStorage,
    catalog: Arc<RwLock<Arc<Catalog>>>,
    commands: Mutex<Commands>,
    ready: Condvar,
}

pub(crate) struct MatchHistoryService {
    cancel: CancelToken,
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
        cancel: CancelToken,
        wake: Sender<crate::Wake>,
    ) -> Self {
        let HistoryDependencies {
            pool,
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
                    .any(|p| p.local && p.puuid == client.puuid())
            })
            .map(|(id, e)| (id, Arc::new(e)))
            .collect();
        let shared = Arc::new(Shared {
            pool,
            matches,
            state: Mutex::new(Arc::default()),
            cache: Mutex::new(initial_cache),
            storage,
            catalog,
            commands: Mutex::default(),
            ready: Condvar::new(),
        });
        let worker_shared = shared.clone();
        let worker_cancel = cancel.clone();
        let worker = thread::Builder::new()
            .name("riot-history".into())
            .spawn(move || {
                worker(
                    &client,
                    &names,
                    &ranks,
                    &worker_shared,
                    cfg,
                    &worker_cancel,
                    &wake,
                );
            })
            .expect("failed to start match history worker");
        Self {
            cancel,
            shared,
            worker: Some(worker),
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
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
    client: &Arc<dyn RiotApi>,
    names: &NameDirectory,
    ranks: &Arc<RankDirectory>,
    shared: &Shared,
    cfg: RiotConfig,
    cancel: &CancelToken,
    wake: &Sender<crate::Wake>,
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
            Command::RefreshList => fetch_all(client, names, ranks, shared, cfg, cancel, wake),
            Command::HydrateMatchRanks(match_id) => {
                hydrate_match_ranks(client, ranks, shared, &match_id, wake);
            }
        }
    }
}

fn publish_state(shared: &Shared, next: HistoryState, wake: &Sender<crate::Wake>) {
    *shared.state.lock().unwrap() = Arc::new(next);
    let _ = wake.send(crate::Wake::History);
}

fn cached_entries_sorted(
    cache: &HashMap<String, Arc<HistoryEntry>>,
    limit: usize,
) -> Vec<Arc<HistoryEntry>> {
    let mut entries: Vec<Arc<HistoryEntry>> = cache.values().cloned().collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.started_ms));
    entries.truncate(limit);
    entries
}

fn fetch_all(
    client: &Arc<dyn RiotApi>,
    names: &NameDirectory,
    ranks: &RankDirectory,
    shared: &Shared,
    cfg: RiotConfig,
    cancel: &CancelToken,
    wake: &Sender<crate::Wake>,
) {
    let existing = {
        let current = shared.state.lock().unwrap().entries().to_vec();
        if current.is_empty() {
            cached_entries_sorted(&shared.cache.lock().unwrap(), cfg.history_list_limit)
        } else {
            current
        }
    };
    publish_state(shared, HistoryState::Loading(existing.clone()), wake);

    // Fetch the local player's current competitive rank & RR once so match cards show both.
    let local_summary = ranks.get_or_fetch(client.as_ref(), client.puuid());

    let list = with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, cancel, || {
        client.match_history(client.puuid(), cfg.history_list_limit, None)
    });
    let ids: Vec<String> = match list {
        Ok(list) => list
            .history
            .into_iter()
            .take(cfg.history_list_limit)
            .map(|e| e.match_id)
            .collect(),
        Err(e) => {
            if existing.is_empty() {
                publish_state(shared, HistoryState::Error(e.to_string()), wake);
            } else {
                publish_state(shared, HistoryState::Ready(existing), wake);
            }
            return;
        }
    };

    let catalog = Arc::clone(&*shared.catalog.read().unwrap());
    let mut entries = Vec::with_capacity(ids.len());
    let mut cache_dirty = false;
    let mut interrupted = false;
    let mut unpushed_cache_hits = false;

    for id in ids {
        if shared.commands.lock().unwrap().closed {
            return;
        }
        // Keep the cached record and visible scoreboard on the same revision.
        // Avoid cloning the entire entry when cached ranks already match.
        let cached = shared.cache.lock().unwrap().get_mut(&id).map(|entry| {
            let dirty = if cached_ranks_would_change(ranks, entry, local_summary) {
                apply_cached_ranks(ranks, Arc::make_mut(entry), local_summary)
            } else {
                false
            };
            (entry.clone(), dirty)
        });
        if let Some((cached, dirty)) = cached {
            cache_dirty |= dirty;
            entries.push(cached);
            unpushed_cache_hits = true;
            continue;
        }
        if std::mem::take(&mut unpushed_cache_hits) {
            publish_state(shared, HistoryState::Loading(entries.clone()), wake);
        }

        match shared.matches.get(&id, cfg.retry_attempts) {
            Ok(details) => {
                if let Some(mut entry) = build_entry(&details, client.puuid(), &catalog) {
                    hydrate_names(client.as_ref(), names, &mut entry);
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
        && fill_rr_changes(&mut entries, client.puuid(), || {
            with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, cancel, || {
                client.competitive_updates(client.puuid(), cfg.history_list_limit)
            })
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

/// Look up missing scoreboard ranks on spare workers, applying results as they arrive.
fn hydrate_match_ranks(
    client: &Arc<dyn RiotApi>,
    ranks: &Arc<RankDirectory>,
    shared: &Shared,
    match_id: &str,
    wake: &Sender<crate::Wake>,
) {
    let missing_puuids: Vec<String> = {
        let cache = shared.cache.lock().unwrap();
        let Some(entry) = cache.get(match_id) else {
            return;
        };
        entry
            .players
            .iter()
            .filter(|p| p.needs_rank_hydration())
            .map(|p| p.puuid.clone())
            .collect()
    };
    if missing_puuids.is_empty() {
        return;
    }

    let (tx, rx) = mpsc::channel();
    for puuid in missing_puuids {
        let (client, ranks, tx) = (client.clone(), ranks.clone(), tx.clone());
        shared.pool.submit(move || {
            if let Some(summary) = ranks.get_or_fetch(client.as_ref(), &puuid) {
                let _ = tx.send((puuid, summary));
            }
        });
    }
    drop(tx);
    let mut updated = false;
    for (puuid, summary) in rx {
        if shared.commands.lock().unwrap().closed {
            return;
        }
        let entry = {
            let mut cache = shared.cache.lock().unwrap();
            let Some(cached) = cache.get_mut(match_id) else {
                continue;
            };
            set_player_rank(Arc::make_mut(cached), &puuid, summary);
            cached.clone()
        };
        updated = true;
        {
            let mut state = shared.state.lock().unwrap();
            if let HistoryState::Loading(list) | HistoryState::Ready(list) =
                Arc::make_mut(&mut state)
                && let Some(item) = list.iter_mut().find(|e| e.match_id == match_id)
            {
                *item = entry;
            }
        }
        let _ = wake.send(crate::Wake::History);
    }
    if updated {
        // A scoreboard lookup may also have satisfied a live player's pending rank.
        let _ = wake.send(crate::Wake::Roster);
        let snapshot = shared.cache.lock().unwrap().clone();
        shared.storage.save(&snapshot);
    }
}

fn cached_ranks_would_change(
    ranks: &RankDirectory,
    entry: &HistoryEntry,
    local_summary: Option<RankSummary>,
) -> bool {
    if let Some(summary) = local_summary
        && rank_summary_would_change(entry.local_rank, entry.local_rr, summary)
    {
        return true;
    }
    entry.players.iter().any(|p| {
        let summary = if p.local {
            local_summary
        } else {
            ranks.get(&p.puuid)
        };
        summary.is_some_and(|s| rank_summary_would_change(p.rank, p.rr, s))
    })
}

fn apply_cached_ranks(
    ranks: &RankDirectory,
    entry: &mut HistoryEntry,
    local_summary: Option<RankSummary>,
) -> bool {
    let mut changed = false;
    if let Some(summary) = local_summary {
        changed |= apply_rank_summary(&mut entry.local_rank, &mut entry.local_rr, summary);
    }
    for p in &mut entry.players {
        let summary = if p.local {
            local_summary
        } else {
            ranks.get(&p.puuid)
        };
        if let Some(summary) = summary {
            changed |= apply_rank_summary(&mut p.rank, &mut p.rr, summary);
        }
    }
    changed
}

fn hydrate_names(client: &dyn RiotApi, names: &NameDirectory, entry: &mut HistoryEntry) {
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
