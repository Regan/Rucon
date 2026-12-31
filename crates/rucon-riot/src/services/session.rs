//! Live match session coordinator combining presence, pregame/core-game,
//! name directory, party grouping, career workers, and on-demand match history.

mod roster;
use crate::{
    config::{AppPaths, RiotConfig},
    dto::{
        live::{CoreGameMatch, MatchRef, Party, PregameMatch},
        presence::{Presence, PresenceList},
    },
    error::{Result, RiotError},
    repositories::MatchRepository,
    services::{
        careers::CareerService,
        history::{HistoryDependencies, MatchHistoryService},
        names::NameDirectory,
        ranks::RankDirectory,
    },
    storage::{Catalog, DisplayModeWatcher, HistoryCacheStorage, MatchCacheStorage},
    transport::{LocalWsWatcher, RiotClient},
};
use roster::{PartyMembership, RawPlayer, Roster};
use rucon_core::{DisplayMode, HistoryState, Match, Mode, Phase, RankTier};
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
fn fetch_catalog(client: &RiotClient, path: &std::path::Path) -> Option<Catalog> {
    let (agents, maps, version) = std::thread::scope(|s| {
        let a = s.spawn(|| Catalog::fetch_agents(client));
        let m = s.spawn(|| Catalog::fetch_maps(client));
        let v = s.spawn(|| Catalog::fetch_version(client));
        (
            a.join().ok().flatten(),
            m.join().ok().flatten(),
            v.join().ok().unwrap_or_default(),
        )
    });
    Catalog::persist(path, agents?, maps?, version)
}

struct CoreCache {
    fetched_at: Instant,
    map_id: String,
    queue_id: String,
    max_rounds: u16,
    roster: Roster,
}

impl CoreCache {
    /// Returns true while local presence still describes this same live match.
    fn matches_presence(&self, p: &Presence) -> bool {
        if !p.map.is_empty() && !p.map.eq_ignore_ascii_case(&self.map_id) {
            return false;
        }
        if !p.queue.is_empty()
            && !self.queue_id.is_empty()
            && !p.queue.eq_ignore_ascii_case(&self.queue_id)
        {
            return false;
        }
        if let Some([a, b]) = p.score
            && a + b == 0
            && self.max_rounds > 0
        {
            return false;
        }
        true
    }
}

pub(crate) struct LiveSession {
    client: Arc<RiotClient>,
    paths: AppPaths,
    cfg: RiotConfig,
    names: Arc<NameDirectory>,
    careers: CareerService,
    history: MatchHistoryService,
    display_mode: DisplayModeWatcher,
    ws: LocalWsWatcher,
    catalog: Arc<RwLock<Arc<Catalog>>>,
    catalog_at: Instant,
    catalog_refreshing: Arc<AtomicBool>,
    ws_epoch: u64,
    wake: Sender<crate::Wake>,
    party: PartyMembership,
    party_pending: Option<Receiver<Option<Party>>>,
    names_pending: Option<Receiver<()>>,
    names_dirty: bool,
    presence_parties: HashMap<String, String>,
    pregame_id: Option<String>,
    core: Option<CoreCache>,
    roster: Roster,
    next_fetch: Instant,
    next_retry_check: Instant,
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        self.ws.cancel();
        self.history.cancel();
        self.careers.cancel();
    }
}

impl LiveSession {
    pub(crate) fn new(
        client: Arc<RiotClient>,
        paths: AppPaths,
        cfg: RiotConfig,
        wake: Sender<crate::Wake>,
    ) -> Self {
        let names = Arc::new(NameDirectory::new(cfg));

        let ranks = Arc::new(RankDirectory::new(cfg));

        let match_storage =
            MatchCacheStorage::new(paths.match_cache.clone(), cfg.max_cached_matches);
        let history_storage =
            HistoryCacheStorage::new(paths.history_cache.clone(), cfg.max_cached_history);
        let matches = Arc::new(MatchRepository::new(client.clone(), cfg));
        let careers =
            CareerService::new(&client, ranks.clone(), match_storage, cfg, &wake, &matches);
        let pool = careers.background();
        let cached = Catalog::load_cached(&paths.catalog_cache);
        let has_cache = !cached.is_empty();
        let initial = if has_cache {
            cached
        } else {
            fetch_catalog(&client, &paths.catalog_cache).unwrap_or_default()
        };
        client.set_version(initial.version());
        let catalog = Arc::new(RwLock::new(Arc::new(initial)));
        let catalog_refreshing = Arc::new(AtomicBool::new(false));
        {
            let (client, ranks, wake) = (client.clone(), ranks.clone(), wake.clone());
            pool.submit(move || {
                ranks.warm(&client);
                let _ = wake.send(crate::Wake::Roster);
            });
        }
        let ws = LocalWsWatcher::start(
            client.puuid.clone(),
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
            wake.clone(),
        );

        let mut display_mode = DisplayModeWatcher::new(
            &paths.valorant_config,
            Some((&client.puuid, &client.region)),
        );
        display_mode.subscribe(&paths.valorant_config, cfg.display_watch_poll, wake.clone());

        let session = Self {
            client,
            paths,
            cfg,
            names,
            careers,
            history,
            display_mode,
            ws,
            catalog,
            catalog_at: Instant::now(),
            catalog_refreshing,
            ws_epoch,
            wake,
            party: Default::default(),
            party_pending: None,
            names_pending: None,
            names_dirty: false,
            presence_parties: HashMap::new(),
            pregame_id: None,
            core: None,
            roster: Roster::default(),
            next_fetch: Instant::now(),
            next_retry_check: Instant::now(),
        };
        if has_cache {
            session.spawn_catalog_refresh();
        }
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
            if let Some(fresh) = fetch_catalog(&client, &path) {
                client.set_version(fresh.version());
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
        self.ws.is_dirty() || Instant::now() >= self.next_fetch
    }

    pub(crate) fn time_until_fetch(&self) -> Duration {
        self.next_fetch.saturating_duration_since(Instant::now())
    }

    /// Refreshes remote state when due (or immediately on a WebSocket push),
    /// then assembles the domain `Match` snapshot.
    pub(crate) fn tick(&mut self, mut changed: bool) -> Result<Option<Match>> {
        if self.ws.take_dirty() || Instant::now() >= self.next_fetch {
            let (delay, fetched_change) = self.fetch()?;
            self.next_fetch = Instant::now() + delay;
            changed |= fetched_change;
        }
        changed |= self.update_lookups();
        if !changed && Instant::now() < self.next_retry_check {
            return Ok(None);
        }
        // Unavailable stats must still get a chance to retry during a quiet match.
        self.next_retry_check =
            Instant::now() + self.cfg.career_retry.min(self.cfg.career_loading_timeout);
        Ok(Some(self.build_match()))
    }

    fn presence(&self) -> Result<PresenceList> {
        match self.client.local("/chat/v4/presences") {
            Err(RiotError::NotFound) => Ok(PresenceList::default()),
            Err(RiotError::Http(_)) => Err(RiotError::ClientClosed),
            other => other,
        }
    }

    fn fetch(&mut self) -> Result<(Duration, bool)> {
        let ws_epoch = self.ws.epoch();
        if ws_epoch != self.ws_epoch {
            self.ws_epoch = ws_epoch;
            self.core = None;
        }
        if self.catalog.read().unwrap().is_empty()
            && self.catalog_at.elapsed() > self.cfg.catalog_retry
        {
            self.spawn_catalog_refresh();
            self.catalog_at = Instant::now();
        }
        let entries = self.presence()?;
        let presence = entries.local(&self.client.puuid);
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
        if self.roster.mode != next.mode
            || self
                .roster
                .players
                .iter()
                .map(|p| &p.puuid)
                .ne(next.players.iter().map(|p| &p.puuid))
        {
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
        }
        let parties = entries.parties(&self.client.puuid, presence.as_ref(), |id| {
            next.players.iter().any(|p| p.puuid.as_ref() == id)
        });
        let mut changed = next != self.roster || parties != self.presence_parties;
        self.presence_parties = parties;
        self.roster = next;
        let party_id = presence
            .as_ref()
            .filter(|_| self.roster.phase != Phase::Waiting)
            .map_or("", |p| p.party.as_str());
        if self.party.id != party_id {
            changed = true;
            // Drop the old receiver so stale membership can never affect a new party.
            self.party = PartyMembership {
                id: party_id.to_owned(),
                ..Default::default()
            };
            self.party_pending = None;
        }
        if !party_id.is_empty() && self.party_pending.is_none() && self.party.members.is_empty() {
            let client = self.client.clone();
            let path = format!("/parties/v1/parties/{party_id}");
            self.party_pending = Some(self.careers.lookup(move || client.glz::<Party>(&path).ok()));
        }
        self.names_dirty = self.roster.phase != Phase::Waiting;
        Ok((delay, changed))
    }

    fn update_lookups(&mut self) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.party_pending {
            match rx.try_recv() {
                Ok(Some(party)) => {
                    self.party.members = party.members.into_iter().map(|m| m.subject).collect();
                    self.names_dirty = true;
                    self.party_pending = None;
                    changed = true;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => self.party_pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if self
            .names_pending
            .as_ref()
            .is_some_and(|rx| matches!(rx.try_recv(), Err(TryRecvError::Empty)))
        {
            return changed;
        }
        self.names_pending = None;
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
            self.names_pending = Some(
                self.careers
                    .lookup(move || names.resolve_missing(&client, &missing)),
            );
        }
        changed
    }

    fn fetch_pregame(&mut self, fallback_queue: &str) -> Result<Option<Roster>> {
        let id = match self.pregame_id.clone() {
            Some(id) => id,
            None => match self
                .client
                .glz::<MatchRef>(&format!("/pregame/v1/players/{}", self.client.puuid))
            {
                Ok(r) => r.match_id,
                Err(RiotError::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            },
        };
        let game: PregameMatch = match self.client.glz(&format!("/pregame/v1/matches/{id}")) {
            Ok(g) => g,
            Err(RiotError::NotFound) => {
                self.pregame_id = None;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        self.pregame_id = Some(id.clone());
        self.core = None;

        let catalog = self.catalog.read().unwrap();
        let players: Vec<_> = game
            .ally_team
            .map(|t| t.players)
            .unwrap_or_default()
            .into_iter()
            .map(|p| RawPlayer {
                agent: if p.character_id.is_empty() {
                    String::new()
                } else {
                    catalog.agent(&p.character_id)
                },
                locked: p.character_selection_state.eq_ignore_ascii_case("locked"),
                identity: p.player_identity.unwrap_or_default(),
                tier: u8::try_from(p.competitive_tier)
                    .ok()
                    .and_then(RankTier::from_tier),
                teammate: true,
                puuid: p.subject.into(),
            })
            .collect();
        let queue = if game.queue_id.is_empty() {
            fallback_queue
        } else {
            &game.queue_id
        };
        Ok(Some(Roster {
            match_id: id,
            phase: Phase::Select,
            mode: Mode::from_queue(queue),
            map: catalog.map(&game.map_id),
            score: None,
            players: players.into(),
        }))
    }

    fn fetch_live(&mut self, presence: Option<&Presence>) -> Result<Option<Roster>> {
        self.pregame_id = None;
        let score = presence.and_then(|p| p.score);
        if let Some(cache) = &mut self.core {
            let keep = match presence {
                Some(p) => cache.matches_presence(p),
                None => cache.fetched_at.elapsed() < self.cfg.core_fallback_refresh,
            };
            if keep {
                if let Some([a, b]) = score {
                    cache.max_rounds = cache.max_rounds.max(a + b);
                }
                return Ok(Some(Roster {
                    score,
                    ..cache.roster.clone()
                }));
            }
            self.core = None;
        }

        let id = match self
            .client
            .glz::<MatchRef>(&format!("/core-game/v1/players/{}", self.client.puuid))
        {
            Ok(r) => r.match_id,
            Err(RiotError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };
        let game: CoreGameMatch = match self.client.glz(&format!("/core-game/v1/matches/{id}")) {
            Ok(g) => g,
            Err(RiotError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };

        let queue_id = game
            .matchmaking_data
            .map(|m| m.queue_id)
            .unwrap_or_default();
        let fallback_queue = presence.map(|p| p.queue.as_str()).unwrap_or("");
        let effective_queue = if queue_id.is_empty() {
            fallback_queue.to_owned()
        } else {
            queue_id
        };
        let mode = Mode::from_queue(&effective_queue);

        let me = &self.client.puuid;
        let my_team = game
            .players
            .iter()
            .find(|p| &p.subject == me)
            .map(|p| p.team_id.clone())
            .unwrap_or_else(|| "Blue".into());
        let catalog = self.catalog.read().unwrap();
        let players = game
            .players
            .into_iter()
            .filter(|p| !p.is_coach)
            .map(|p| RawPlayer {
                agent: catalog.agent(&p.character_id),
                // FFA modes (Deathmatch) place everyone into one unified lobby.
                teammate: mode.is_ffa() || p.team_id == my_team,
                locked: true,
                identity: p.player_identity.unwrap_or_default(),
                tier: None,
                puuid: p.subject.into(),
            })
            .collect();

        let roster = Roster {
            match_id: id,
            phase: Phase::Live,
            mode,
            map: catalog.map(&game.map_id),
            score: None,
            players,
        };
        self.core = Some(CoreCache {
            fetched_at: Instant::now(),
            map_id: game.map_id,
            queue_id: effective_queue,
            max_rounds: score.map_or(0, |[a, b]| a + b),
            roster: roster.clone(),
        });
        Ok(Some(Roster { score, ..roster }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_cache_invalidates_only_when_match_changes() {
        let cache = CoreCache {
            fetched_at: Instant::now(),
            map_id: "/Game/Maps/Ascent/Ascent".into(),
            queue_id: "competitive".into(),
            max_rounds: 6,
            roster: Roster::default(),
        };
        let same = Presence {
            state: "INGAME".into(),
            queue: "competitive".into(),
            map: "/game/maps/ascent/ascent".into(),
            score: Some([5, 3]),
            ..Default::default()
        };
        assert!(cache.matches_presence(&same));
        assert!(!cache.matches_presence(&Presence {
            map: "/Game/Maps/Bind/Bind".into(),
            ..same.clone()
        }));
        assert!(!cache.matches_presence(&Presence {
            queue: "swiftplay".into(),
            ..same.clone()
        }));
        assert!(!cache.matches_presence(&Presence {
            score: Some([0, 0]),
            ..same
        }));
    }
}
