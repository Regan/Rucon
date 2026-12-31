//! Live match session coordinator combining presence, pregame/core-game,
//! name directory, party grouping, career workers, and on-demand match history.

mod live_match;
mod roster;
#[cfg(test)]
mod tests;
use crate::{
    config::{AppPaths, RiotConfig},
    dto::live::Party,
    error::{Result, RiotError},
    repositories::MatchRepository,
    services::{
        careers::CareerService,
        history::{HistoryDependencies, MatchHistoryService},
        names::NameDirectory,
        ranks::RankDirectory,
    },
    storage::{Catalog, DisplayModeWatcher, HistoryCacheStorage, MatchCacheStorage},
    transport::{ApiMatchProvider, CancelToken, LocalWsWatcher, RiotApi},
};
use live_match::CoreCache;
use roster::{PartyMembership, Roster};
use rucon_core::{DisplayMode, HistoryState, Match, Phase};
use std::{
    collections::HashMap,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

/// Fetches agents, maps, and client version in parallel using scoped threads.
fn fetch_catalog(client: &dyn RiotApi, path: &std::path::Path) -> Option<Catalog> {
    let (agents, maps, version) = std::thread::scope(|s| {
        let a = s.spawn(|| client.catalog_agents());
        let m = s.spawn(|| client.catalog_maps());
        let version = client.catalog_version();
        (a.join().ok().flatten(), m.join().ok().flatten(), version)
    });
    if !version.is_empty() {
        client.set_fallback_version(&version);
    }
    Catalog::persist(path, agents?, maps?, version)
}

pub(crate) struct LiveSession {
    client: Arc<dyn RiotApi>,
    paths: AppPaths,
    cfg: RiotConfig,
    cancel: CancelToken,
    names: Arc<NameDirectory>,
    careers: CareerService,
    history: MatchHistoryService,
    display_mode: DisplayModeWatcher,
    ws: LocalWsWatcher,
    catalog: Arc<RwLock<Arc<Catalog>>>,
    catalog_at: Instant,
    catalog_refreshing: Arc<AtomicBool>,
    warmed_local_rank: bool,
    ws_epoch: u64,
    wake: Sender<crate::Wake>,
    party: PartyMembership,
    party_refresh_at: Instant,
    party_valid_until: Instant,
    party_pending: Option<Receiver<Option<Party>>>,
    names_pending: Option<Receiver<()>>,
    names_dirty: bool,
    names_resolved: bool,
    next_name_check: Instant,
    presence_parties: HashMap<String, String>,
    pregame_id: Option<String>,
    core: Option<CoreCache>,
    roster: Roster,
    projection: Match,
    next_fetch: Instant,
    next_retry_check: Instant,
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.ws.cancel();
        self.names.cancel();
        self.history.cancel();
        self.careers.cancel();
    }
}

impl LiveSession {
    pub(crate) fn new(
        client: Arc<dyn RiotApi>,
        paths: AppPaths,
        cfg: RiotConfig,
        wake: Sender<crate::Wake>,
    ) -> Self {
        let cancel = CancelToken::default();
        let names = Arc::new(NameDirectory::new(cfg, cancel.clone()));

        let ranks = Arc::new(RankDirectory::new(cfg, cancel.clone()));

        let match_storage =
            MatchCacheStorage::new(paths.match_cache.clone(), cfg.max_cached_matches);
        let history_storage = HistoryCacheStorage::with_fallback(
            paths.history_cache_for(client.puuid()),
            paths.history_cache.clone(),
            cfg.max_cached_history,
        );
        let matches = Arc::new(MatchRepository::new(
            Arc::new(ApiMatchProvider(client.clone())),
            cfg,
            cancel.clone(),
        ));
        let careers = CareerService::new(
            &client,
            ranks.clone(),
            match_storage,
            cfg,
            cancel.clone(),
            &wake,
            &matches,
        );
        let pool = careers.background();
        let cached = Catalog::load_cached(&paths.catalog_cache);
        if !cached.version().is_empty() {
            client.set_fallback_version(cached.version());
        }
        let catalog = Arc::new(RwLock::new(Arc::new(cached)));
        let catalog_refreshing = Arc::new(AtomicBool::new(false));
        let ws = LocalWsWatcher::start(
            client.puuid().to_owned(),
            client.local_port(),
            client.local_basic_auth().to_owned(),
            wake.clone(),
            cfg,
        );
        let ws_epoch = ws.epoch();
        let history = MatchHistoryService::new(
            HistoryDependencies {
                pool,
                client: client.clone(),
                names: names.clone(),
                ranks,
                catalog: catalog.clone(),
                matches,
            },
            history_storage,
            cfg,
            cancel.clone(),
            wake.clone(),
        );

        let mut display_mode = DisplayModeWatcher::new(
            &paths.valorant_config,
            Some((client.puuid(), client.region())),
        );
        display_mode.subscribe(&paths.valorant_config, cfg.display_watch_poll, wake.clone());

        let session = Self {
            client,
            paths,
            cfg,
            cancel,
            names,
            careers,
            history,
            display_mode,
            ws,
            catalog,
            catalog_at: Instant::now(),
            catalog_refreshing,
            warmed_local_rank: false,
            ws_epoch,
            wake,
            party: Default::default(),
            party_refresh_at: Instant::now(),
            party_valid_until: Instant::now(),
            party_pending: None,
            names_pending: None,
            names_dirty: false,
            names_resolved: true,
            next_name_check: Instant::now(),
            presence_parties: HashMap::new(),
            pregame_id: None,
            core: None,
            roster: Roster::default(),
            projection: Match::default(),
            next_fetch: Instant::now(),
            next_retry_check: Instant::now(),
        };
        session.spawn_catalog_refresh();
        session
    }

    fn spawn_catalog_refresh(&self) {
        if self
            .catalog_refreshing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        struct ResetGuard(Arc<AtomicBool>);
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let reset = ResetGuard(self.catalog_refreshing.clone());
        let client = self.client.clone();
        let catalog = self.catalog.clone();
        let path = self.paths.catalog_cache.clone();
        let wake = self.wake.clone();
        self.careers.background().submit(move || {
            let _reset = reset;
            if let Some(fresh) = fetch_catalog(client.as_ref(), &path) {
                *catalog.write().unwrap() = Arc::new(fresh);
                let _ = wake.send(crate::Wake::Roster);
            }
        });
    }

    pub(crate) fn request_history(&self) {
        self.history.request();
    }

    pub(crate) fn request_match_ranks(&self, match_id: String) {
        self.history.request_match_ranks(match_id);
    }

    pub(crate) fn history_state(&self) -> Arc<HistoryState> {
        self.history.state()
    }

    pub(crate) fn display_mode(&mut self) -> DisplayMode {
        self.display_mode.poll()
    }

    pub(crate) fn display_mode_poll_interval(&self) -> Duration {
        self.display_mode.poll_interval(self.cfg.display_mode_poll)
    }

    pub(crate) fn fetch_due(&self) -> bool {
        self.ws.is_dirty() || Instant::now() >= self.next_fetch.min(self.next_retry_check)
    }

    pub(crate) fn time_until_fetch(&self) -> Duration {
        self.next_fetch
            .min(self.next_retry_check)
            .saturating_duration_since(Instant::now())
    }

    /// Refreshes remote state when due (or immediately on a WebSocket push),
    /// then assembles the domain `Match` snapshot.
    pub(crate) fn tick(&mut self, mut changed: bool) -> Result<Option<Match>> {
        let previous_score = self.roster.score;
        if self.ws.take_dirty() || Instant::now() >= self.next_fetch {
            let (delay, fetched_change) = self.fetch()?;
            self.next_fetch = Instant::now() + delay;
            changed |= fetched_change;
        }
        changed |= self.update_lookups();
        if !changed && Instant::now() < self.next_retry_check {
            if self.roster.score == previous_score {
                return Ok(None);
            }
            self.projection.score = self.roster.score;
            return Ok(Some(self.projection.clone()));
        }
        // Unavailable stats must still get a chance to retry during a quiet match.
        let mut check = Instant::now() + self.cfg.career_retry.min(self.cfg.career_loading_timeout);
        for player in self.roster.players.iter() {
            if let Some(deadline) =
                self.careers
                    .schedule(&player.puuid, self.roster.mode, &self.roster.match_id)
            {
                check = check.min(deadline);
            }
        }
        self.next_retry_check = check;
        self.projection = self.build_match();
        Ok(Some(self.projection.clone()))
    }

    fn fetch(&mut self) -> Result<(Duration, bool)> {
        let ws_epoch = self.ws.epoch();
        let ws_reconnected = ws_epoch != self.ws_epoch && self.ws_epoch > 0;
        if ws_reconnected {
            self.pregame_id = None;
            if let Some(cache) = &mut self.core {
                cache.require_id_check();
            }
        }
        self.ws_epoch = ws_epoch;
        if self.catalog.read().unwrap().is_empty()
            && self.catalog_at.elapsed() > self.cfg.catalog_retry
        {
            self.spawn_catalog_refresh();
            self.catalog_at = Instant::now();
        }
        let entries = self.client.presences()?;
        let presence = entries.local(self.client.puuid());
        let state = match &presence {
            Some(p) => {
                self.client.set_version(&p.version);
                p.state.as_str()
            }
            None => {
                if !self.client.game_running()? {
                    return Err(RiotError::GameClosed);
                }
                ""
            }
        };
        if !self.warmed_local_rank
            && (presence.as_ref().is_some_and(|p| !p.version.is_empty())
                || !self.catalog.read().unwrap().version().is_empty())
        {
            self.warmed_local_rank = true;
            self.careers.schedule_rank(self.client.puuid(), "");
        }
        let fallback_queue = presence.as_ref().map(|p| p.queue.as_str()).unwrap_or("");
        let ws_live = self.ws.is_connected();
        let (roster, delay) = match state {
            "MENUS" => {
                self.pregame_id = None;
                self.core = None;
                let poll = if ws_live {
                    self.cfg.ws_fallback_poll
                } else {
                    self.cfg.menu_poll
                };
                (None, poll)
            }
            "PREGAME" => (self.fetch_pregame(fallback_queue)?, self.cfg.select_poll),
            "INGAME" => {
                let poll = if ws_live {
                    self.cfg.ws_fallback_poll
                } else {
                    self.cfg.live_poll
                };
                (self.fetch_live(presence.as_ref())?, poll)
            }
            _ => {
                let roster = match self.fetch_pregame(fallback_queue)? {
                    Some(r) => Some(r),
                    None => self.fetch_live(presence.as_ref())?,
                };
                (roster, self.cfg.live_poll)
            }
        };
        let next = roster.unwrap_or_default();
        let roster_changed = self.roster.match_id != next.match_id
            || self.roster.phase != next.phase
            || self.roster.mode != next.mode
            || self
                .roster
                .players
                .iter()
                .map(|p| &p.puuid)
                .ne(next.players.iter().map(|p| &p.puuid));
        if roster_changed {
            let previous: Vec<_> = self
                .roster
                .players
                .iter()
                .map(|p| p.puuid.as_ref())
                .collect();
            let active: Vec<_> = next.players.iter().map(|p| p.puuid.as_ref()).collect();
            self.ws.track(&active);
            self.careers
                .retain_roster(&previous, self.roster.mode, &active, next.mode);
            self.names_pending = None;
            self.party_pending = None;
            self.names_dirty = !next.players.is_empty();
            self.names_resolved = next.players.is_empty();
            self.next_name_check = Instant::now();
        }
        let parties = entries.parties(self.client.puuid(), presence.as_ref(), |id| {
            next.players.iter().any(|p| p.puuid.as_ref() == id)
        });
        let visibility_changed = self.roster.players.len() == next.players.len()
            && self
                .roster
                .players
                .iter()
                .zip(next.players.iter())
                .any(|(a, b)| a.identity.incognito != b.identity.incognito);
        if visibility_changed {
            self.names_dirty = true;
            self.names_resolved = false;
        }
        let parties_changed = parties != self.presence_parties;
        // A score update alone can reuse the projected players, including party order.
        self.roster.score = next.score;
        let mut changed = next != self.roster || parties_changed;
        let party_id = presence
            .as_ref()
            .filter(|_| next.phase != Phase::Waiting)
            .map_or("", |p| p.party.as_str());
        let local_party_conflict = self
            .party
            .members
            .iter()
            .any(|member| parties.get(member).is_some_and(|id| id != party_id));
        let local_party_presence_changed = parties_changed
            && (parties.iter().any(|(puuid, id)| {
                (id == party_id || self.party.members.contains(puuid))
                    && self.presence_parties.get(puuid) != Some(id)
            }) || self.presence_parties.iter().any(|(puuid, id)| {
                (id == party_id || self.party.members.contains(puuid))
                    && parties.get(puuid) != Some(id)
            }));
        self.presence_parties = parties;
        self.roster = next;
        if self.party.id != party_id || roster_changed || ws_reconnected || local_party_conflict {
            self.party_refresh_at = Instant::now();
            changed = true;
            // Drop the old receiver so stale membership can never affect a new party.
            self.party = PartyMembership {
                id: party_id.to_owned(),
                ..Default::default()
            };
            self.party_pending = None;
            self.names_dirty = self.roster.phase != Phase::Waiting;
            self.names_resolved = self.roster.phase == Phase::Waiting;
        } else if local_party_presence_changed {
            self.party_refresh_at = Instant::now();
        }
        if !party_id.is_empty()
            && self.party_pending.is_none()
            && Instant::now() >= self.party_refresh_at
        {
            self.party_refresh_at = Instant::now() + self.cfg.party_refresh;
            let client = self.client.clone();
            let party_id = party_id.to_owned();
            self.party_pending = Some(self.careers.lookup(move || client.party(&party_id).ok()));
        }
        if self.roster.phase != Phase::Waiting
            && !self.names_resolved
            && Instant::now() >= self.next_name_check
        {
            self.names_dirty = true;
        }
        Ok((delay, changed))
    }

    fn update_lookups(&mut self) -> bool {
        let mut changed = false;
        if !self.party.members.is_empty() && Instant::now() >= self.party_valid_until {
            self.party.members.clear();
            changed = true;
        }
        if let Some(rx) = &self.party_pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                result => {
                    self.party_pending = None;
                    let members = result
                        .ok()
                        .flatten()
                        .filter(|p| {
                            p.id == self.party.id
                                && Instant::now()
                                    < self.party_refresh_at + self.cfg.ws_fallback_poll
                        })
                        .filter(|p| p.members.iter().any(|m| m.subject == self.client.puuid()))
                        .map(|p| p.members.into_iter().map(|m| m.subject).collect())
                        .unwrap_or_default();
                    if self.party.members != members {
                        self.party.members = members;
                        self.names_dirty = true;
                        self.names_resolved = false;
                        changed = true;
                    }
                    // Start expiry at request time (with a small latency margin) so late
                    // responses cannot extend stale membership while in-flight refreshes don't flicker.
                    self.party_valid_until =
                        self.party_refresh_at + self.cfg.ws_fallback_poll + self.cfg.local_timeout;
                }
            }
        }
        if let Some(rx) = &self.names_pending {
            match rx.try_recv() {
                Ok(()) | Err(TryRecvError::Disconnected) => {
                    self.names_pending = None;
                    changed = true;
                    self.names_resolved = self
                        .roster
                        .players
                        .iter()
                        .filter(|p| !self.is_hidden(p))
                        .all(|p| self.names.known(&p.puuid));
                }
                Err(TryRecvError::Empty) => return changed,
            }
        }
        if !std::mem::take(&mut self.names_dirty) {
            return changed;
        }
        let missing = self.names.missing(
            self.roster
                .players
                .iter()
                .filter(|p| !self.is_hidden(p))
                .map(|p| p.puuid.as_ref()),
        );
        if !missing.is_empty() {
            let client = self.client.clone();
            let names = self.names.clone();
            self.next_name_check = Instant::now() + self.cfg.name_retry_wait;
            self.names_pending = Some(
                self.careers
                    .lookup(move || names.resolve_missing(client.as_ref(), &missing)),
            );
        } else {
            self.names_resolved = true;
        }
        changed
    }
}
