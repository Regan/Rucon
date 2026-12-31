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
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Condvar, Mutex, PoisonError, RwLock,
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
    names: Arc<NameDirectory>,
    ranks: Arc<RankDirectory>,
    state: Mutex<Arc<HistoryState>>,
    cache: Mutex<HashMap<String, Arc<HistoryEntry>>>,
    hydrated_ranks: Mutex<HashSet<(String, String)>>,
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
            .map(|(id, mut e)| {
                // A persisted RR may belong to a different act or rank. Rehydrate
                // current ratings from this session, retaining signed match deltas.
                e.local_rr = None;
                for player in &mut e.players {
                    player.rr = None;
                }
                (id, Arc::new(e))
            })
            .collect();
        let shared = Arc::new(Shared {
            pool,
            matches,
            names,
            ranks,
            state: Mutex::new(Arc::default()),
            cache: Mutex::new(initial_cache),
            hydrated_ranks: Mutex::default(),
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
                worker(&client, &worker_shared, cfg, &worker_cancel, &wake);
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
        self.shared.matches.cancel();
        self.shared.names.cancel();
        self.shared.ranks.cancel_pending();
        self.shared
            .commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed = true;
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
            Command::RefreshList => fetch_all(client, shared, cfg, cancel, wake),
            Command::HydrateMatchRanks(match_id) => {
                hydrate_match_ranks(client, shared, &match_id, wake);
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
    shared: &Shared,
    cfg: RiotConfig,
    cancel: &CancelToken,
    wake: &Sender<crate::Wake>,
) {
    let existing = {
        let current = shared.state.lock().unwrap().clone();
        if matches!(&*current, HistoryState::Idle) {
            cached_entries_sorted(&shared.cache.lock().unwrap(), cfg.history_list_limit)
        } else {
            current.entries().to_vec()
        }
    };
    publish_state(shared, HistoryState::Loading(existing.clone()), wake);

    let list = with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, cancel, || {
        client.match_history(client.puuid(), cfg.history_list_limit, None)
    });
    let list = match list {
        Ok(list) => list,
        Err(error) => {
            publish_state(shared, interrupted_history(existing, &error), wake);
            return;
        }
    };
    let recent: Vec<_> = list
        .history
        .into_iter()
        .take(cfg.history_list_limit)
        .collect();
    let new_competitive = recent
        .iter()
        .find(|item| item.queue_id.eq_ignore_ascii_case("competitive"))
        .is_some_and(|item| !existing.iter().any(|e| e.match_id == item.match_id));
    let ids: Vec<_> = recent.into_iter().map(|item| item.match_id).collect();
    if ids.is_empty() {
        publish_state(shared, HistoryState::Ready(Vec::new()), wake);
        return;
    }
    let mut slots = reconcile(&ids, &existing, &shared.cache.lock().unwrap());
    let available =
        |slots: &[Option<Arc<HistoryEntry>>]| slots.iter().flatten().cloned().collect::<Vec<_>>();
    let initial = available(&slots);
    if initial != existing {
        publish_state(shared, HistoryState::Loading(initial), wake);
    }
    // The history thread can publish cards while the background pool refreshes MMR.
    let (tx, rx) = mpsc::channel();
    {
        let (client, ranks) = (client.clone(), shared.ranks.clone());
        shared.pool.submit(move || {
            let summary = ranks.history_rank(client.as_ref(), client.puuid(), new_competitive);
            let _ = tx.send(summary);
        });
    }
    let mut interrupted = None;
    let mut cache_dirty = false;
    for (index, id) in ids.iter().enumerate() {
        if cancel.is_cancelled() {
            return;
        }
        if slots[index].is_some() {
            continue;
        }
        let details = match shared.matches.get(id, cfg.retry_attempts) {
            Ok(details) => details,
            Err(RiotError::NotFound) => continue,
            Err(error) => {
                let stop = matches!(
                    error,
                    RiotError::RateLimited(_) | RiotError::ClientClosed | RiotError::GameClosed
                );
                interrupted = Some(error);
                if stop {
                    break;
                }
                continue;
            }
        };
        let catalog = shared.catalog.read().unwrap().clone();
        if details.match_info.match_id != *id {
            interrupted = Some(RiotError::Http("Mismatched history entry".into()));
            continue;
        }
        if let Some(mut entry) = build_entry(&details, client.puuid(), &catalog) {
            hydrate_names(client.as_ref(), &shared.names, &mut entry);
            slots[index] = Some(Arc::new(entry));
            cache_dirty = true;
            publish_state(shared, HistoryState::Loading(available(&slots)), wake);
        }
    }
    let mut entries = available(&slots);
    if interrupted.is_none() && !cancel.is_cancelled() {
        cache_dirty |= fill_rr_changes(&mut entries, client.puuid(), || {
            with_rate_limit_retry(cfg.retry_attempts, cfg.retry_max_wait, cancel, || {
                client.competitive_updates(client.puuid(), cfg.history_list_limit)
            })
        });
    }
    if cancel.is_cancelled() {
        return;
    }
    let local_summary = rx.recv().ok().flatten();
    if cancel.is_cancelled() {
        return;
    }
    for entry in &mut entries {
        cache_dirty |= apply_cached_ranks(&shared.ranks, entry, local_summary);
    }
    if cache_dirty {
        let mut evicted = Vec::new();
        {
            let mut cache = shared.cache.lock().unwrap();
            for entry in &entries {
                cache.insert(entry.match_id.clone(), entry.clone());
            }
            while cache.len() > cfg.max_cached_history {
                let Some(oldest) = cache.values().min_by_key(|e| e.started_ms).cloned() else {
                    break;
                };
                cache.remove(&oldest.match_id);
                evicted.push(oldest.match_id.clone());
            }
        }
        if !evicted.is_empty() {
            shared
                .hydrated_ranks
                .lock()
                .unwrap()
                .retain(|(mid, _)| !evicted.contains(mid));
        }
    }
    let next = match interrupted {
        Some(error) => interrupted_history(entries, &error),
        None => HistoryState::Ready(entries),
    };
    publish_state(shared, next, wake);
    if cache_dirty {
        let snapshot = shared.cache.lock().unwrap().clone();
        shared.storage.save(&snapshot);
    }
}

fn reconcile(
    ids: &[String],
    previous: &[Arc<HistoryEntry>],
    cache: &HashMap<String, Arc<HistoryEntry>>,
) -> Vec<Option<Arc<HistoryEntry>>> {
    ids.iter()
        .map(|id| {
            cache
                .get(id)
                .or_else(|| previous.iter().find(|e| e.match_id == *id))
                .cloned()
        })
        .collect()
}

fn interrupted_history(entries: Vec<Arc<HistoryEntry>>, error: &RiotError) -> HistoryState {
    if entries.is_empty() {
        HistoryState::Error(error.to_string())
    } else {
        HistoryState::Partial(entries)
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
    shared: &Shared,
    match_id: &str,
    wake: &Sender<crate::Wake>,
) {
    let missing_puuids: Vec<String> = {
        let cache = shared.cache.lock().unwrap();
        let Some(entry) = cache.get(match_id) else {
            return;
        };
        let hydrated = shared.hydrated_ranks.lock().unwrap();
        entry
            .players
            .iter()
            .filter(|p| {
                p.needs_rank_hydration()
                    && !hydrated.contains(&(match_id.to_owned(), p.puuid.clone()))
            })
            .map(|p| p.puuid.clone())
            .collect()
    };
    if missing_puuids.is_empty() {
        return;
    }

    let (tx, rx) = mpsc::channel();
    for puuid in missing_puuids {
        let (client, ranks, tx) = (client.clone(), shared.ranks.clone(), tx.clone());
        shared.pool.submit(move || {
            if let Some((summary, fresh)) = ranks.get_or_fetch_fresh(client.as_ref(), &puuid) {
                let _ = tx.send((puuid, summary, fresh));
            }
        });
    }
    drop(tx);
    let mut updated = false;
    for (puuid, summary, fresh) in rx {
        if shared.commands.lock().unwrap().closed {
            return;
        }
        if fresh {
            shared
                .hydrated_ranks
                .lock()
                .unwrap()
                .insert((match_id.to_owned(), puuid.clone()));
        }
        let entry = {
            let mut cache = shared.cache.lock().unwrap();
            let Some(cached) = cache.get_mut(match_id) else {
                continue;
            };
            if !cached.players.iter().any(|p| {
                p.puuid == puuid && rank_summary_would_change(p.rank, p.rr, summary, cached.mode)
            }) {
                continue;
            }
            set_player_rank(Arc::make_mut(cached), &puuid, summary);
            cached.clone()
        };
        updated = true;
        {
            let mut state = shared.state.lock().unwrap();
            if let HistoryState::Loading(list)
            | HistoryState::Partial(list)
            | HistoryState::Ready(list) = Arc::make_mut(&mut state)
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

fn apply_cached_ranks(
    ranks: &RankDirectory,
    entry: &mut Arc<HistoryEntry>,
    local_summary: Option<RankSummary>,
) -> bool {
    let local = local_summary
        .filter(|s| rank_summary_would_change(entry.local_rank, entry.local_rr, *s, entry.mode));
    let changes: Vec<_> = entry
        .players
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let summary = if p.local {
                local_summary
            } else {
                ranks.get(&p.puuid)
            }?;
            rank_summary_would_change(p.rank, p.rr, summary, entry.mode).then_some((i, summary))
        })
        .collect();
    if local.is_none() && changes.is_empty() {
        return false;
    }
    let entry = Arc::make_mut(entry);
    if let Some(summary) = local {
        apply_rank_summary(
            &mut entry.local_rank,
            &mut entry.local_rr,
            summary,
            entry.mode,
        );
    }
    for (index, summary) in changes {
        let player = &mut entry.players[index];
        apply_rank_summary(&mut player.rank, &mut player.rr, summary, entry.mode);
    }
    true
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
