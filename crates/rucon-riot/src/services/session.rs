//! Live match session coordinator combining presence, pregame/core-game,
//! name directory, party grouping, career workers, and on-demand match history.

mod roster;
use crate::{
    config::{AppPaths, RiotConfig},
    dto::{
        live::{CoreGameMatch, MatchRef, Party, PregameMatch},
        presence::Presence,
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
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, RwLock, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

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
    catalog: Arc<RwLock<Catalog>>,
    catalog_at: Instant,
    party: PartyMembership,
    presence_parties: HashMap<String, String>,
    pregame_id: Option<String>,
    core: Option<CoreCache>,
    roster: Roster,
    next_fetch: Instant,
    warmup: Option<thread::JoinHandle<()>>,
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        self.ws.cancel();
        self.history.cancel();
        self.careers.cancel();
        if let Some(handle) = self.warmup.take() {
            let _ = handle.join();
        }
    }
}

impl LiveSession {
    pub(crate) fn new(
        client: Arc<RiotClient>,
        paths: AppPaths,
        cfg: RiotConfig,
        wake: Sender<()>,
    ) -> Self {
        // Warm startup loads the disk cache immediately (0ms) and refreshes asynchronously.
        let cached = Catalog::load_cached(&paths.catalog_cache);
        let has_cache = !cached.is_empty();
        let initial = if has_cache {
            cached
        } else {
            Catalog::fetch_remote(&client, &paths.catalog_cache).unwrap_or_default()
        };
        client.set_version(initial.version());
        let catalog = Arc::new(RwLock::new(initial));

        let names = Arc::new(NameDirectory::new(cfg));

        let ranks = Arc::new(RankDirectory::new(cfg));

        // Pre-warm active season metadata + local rank/RR (and refresh cached catalog)
        // concurrently in the background as soon as VALORANT connects.
        let warmup = {
            let (bg_client, bg_catalog, bg_ranks, bg_path, bg_wake) = (
                client.clone(),
                catalog.clone(),
                ranks.clone(),
                paths.catalog_cache.clone(),
                wake.clone(),
            );
            thread::Builder::new()
                .name("riot-warmup".into())
                .spawn(move || {
                    thread::scope(|s| {
                        if has_cache {
                            s.spawn(|| {
                                if let Some(fresh) = Catalog::fetch_remote(&bg_client, &bg_path) {
                                    bg_client.set_version(fresh.version());
                                    *bg_catalog.write().unwrap() = fresh;
                                    let _ = bg_wake.send(());
                                }
                            });
                        }
                        s.spawn(|| {
                            bg_ranks.warm(&bg_client);
                        });
                    });
                })
                .ok()
        };

        let match_storage =
            MatchCacheStorage::new(paths.match_cache.clone(), cfg.max_cached_matches);
        let history_storage =
            HistoryCacheStorage::new(paths.history_cache.clone(), cfg.max_cached_history);
        let matches = Arc::new(MatchRepository::new(client.clone(), cfg));
        let careers =
            CareerService::new(&client, ranks.clone(), match_storage, cfg, &wake, &matches);
        let ws = LocalWsWatcher::start(
            client.local_port(),
            client.local_basic_auth().to_owned(),
            wake.clone(),
            cfg,
        );
        let history = MatchHistoryService::new(
            HistoryDependencies {
                client: client.clone(),
                names: names.clone(),
                ranks,
                catalog: catalog.clone(),
                matches,
            },
            history_storage,
            cfg,
            wake,
        );

        let display_mode = DisplayModeWatcher::new(
            &paths.valorant_config,
            Some((&client.puuid, &client.region)),
        );

        Self {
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
            party: Default::default(),
            presence_parties: HashMap::new(),
            pregame_id: None,
            core: None,
            roster: Roster::default(),
            next_fetch: Instant::now(),
            warmup,
        }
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

    pub(crate) fn fetch_due(&self) -> bool {
        self.ws.is_dirty() || Instant::now() >= self.next_fetch
    }

    pub(crate) fn time_until_fetch(&self) -> Duration {
        self.next_fetch.saturating_duration_since(Instant::now())
    }

    /// Refreshes remote state when due (or immediately on a WebSocket push),
    /// then assembles the domain `Match` snapshot.
    pub(crate) fn tick(&mut self) -> Result<(Match, Duration)> {
        if self.ws.take_dirty() || Instant::now() >= self.next_fetch {
            let delay = self.fetch()?;
            self.next_fetch = Instant::now() + delay;
        }
        Ok((self.build_match(), self.time_until_fetch()))
    }

    fn presence(&mut self) -> Result<Option<Presence>> {
        let v: Value = match self.client.local("/chat/v4/presences") {
            Ok(v) => v,
            Err(RiotError::NotFound) => {
                self.presence_parties.clear();
                return Ok(None);
            }
            Err(RiotError::Http(_)) => return Err(RiotError::ClientClosed),
            Err(e) => return Err(e),
        };
        let (own, parties) = parse_presences(&v, &self.client.puuid);
        self.presence_parties = parties;
        Ok(own)
    }

    fn fetch(&mut self) -> Result<Duration> {
        if self.catalog.read().unwrap().is_empty()
            && self.catalog_at.elapsed() > self.cfg.catalog_retry
        {
            if let Some(fresh) = Catalog::fetch_remote(&self.client, &self.paths.catalog_cache) {
                self.client.set_version(fresh.version());
                *self.catalog.write().unwrap() = fresh;
            }
            self.catalog_at = Instant::now();
        }
        let presence = self.presence()?;
        if presence
            .as_ref()
            .is_none_or(|p| p.party != self.party.id || p.state == "MENUS")
        {
            self.party = Default::default();
        }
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
        self.roster = roster.unwrap_or_default();
        if self.roster.phase != Phase::Waiting {
            self.careers.prime(
                self.roster.players.iter().map(|p| p.puuid.as_str()),
                self.roster.mode,
                &self.roster.match_id,
            );
            let visible_players: Vec<String> = self
                .roster
                .players
                .iter()
                .filter(|p| !self.is_hidden(p))
                .map(|p| p.puuid.clone())
                .collect();

            let party_to_fetch = presence
                .as_ref()
                .map(|p| p.party.as_str())
                .filter(|id| !id.is_empty() && self.party.id != *id);

            let client = &self.client;
            let names = &self.names;
            let fetched_party = thread::scope(|s| {
                let party_handle = party_to_fetch.map(|party_id| {
                    s.spawn(move || {
                        client
                            .glz::<Party>(&format!("/parties/v1/parties/{party_id}"))
                            .ok()
                            .map(|party| PartyMembership {
                                id: party_id.to_owned(),
                                members: party.members.into_iter().map(|m| m.subject).collect(),
                            })
                    })
                });
                s.spawn(|| names.resolve_missing(client, &visible_players));
                party_handle.and_then(|h| h.join().ok().flatten())
            });
            if let Some(updated_party) = fetched_party {
                self.party = updated_party;
            }
        }
        Ok(delay)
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
        let players = game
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
                puuid: p.subject,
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
            players,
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
                puuid: p.subject,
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

fn parse_presences(v: &Value, local_puuid: &str) -> (Option<Presence>, HashMap<String, String>) {
    let mut own = None;
    let mut parties = HashMap::new();
    for entry in v
        .get("presences")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if entry.get("product").and_then(Value::as_str) != Some("valorant") {
            continue;
        }
        let Some(puuid) = entry.get("puuid").and_then(Value::as_str) else {
            continue;
        };
        let Some(parsed) = entry
            .get("private")
            .and_then(Value::as_str)
            .and_then(Presence::parse_base64)
        else {
            continue;
        };
        if !parsed.party.is_empty() {
            parties.insert(puuid.to_owned(), parsed.party.clone());
        }
        if puuid == local_puuid {
            own = Some(parsed);
        }
    }
    (own, parties)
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
