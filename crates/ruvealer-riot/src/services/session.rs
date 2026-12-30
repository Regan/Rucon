//! Live match session coordinator combining presence, pregame/core-game,
//! name directory, party grouping, career workers, and on-demand match history.

use crate::{
    config::{AppPaths, RiotConfig},
    dto::{
        live::{CoreGameMatch, MatchRef, Party, PregameMatch},
        presence::Presence,
    },
    error::{Result, RiotError},
    services::{
        careers::CareerService, history::MatchHistoryService, names::NameDirectory,
        ranks::RankDirectory,
    },
    storage::{Catalog, DisplayModeWatcher, MatchCacheStorage},
    transport::RiotClient,
};
use ruvealer_core::{
    DisplayMode, HistoryState, Match, Mode, Phase, Player, RankTier, assign_parties,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock, RwLock, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
struct RawPlayer {
    puuid: String,
    agent: String,
    teammate: bool,
    locked: bool,
    incognito: bool,
    tier: Option<RankTier>,
}

#[derive(Default, Clone)]
struct Roster {
    match_id: String,
    phase: Phase,
    mode: Mode,
    map: String,
    score: Option<[u16; 2]>,
    players: Vec<RawPlayer>,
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
    catalog: Arc<RwLock<Catalog>>,
    catalog_at: Instant,
    party: (String, HashSet<String>),
    presence_parties: HashMap<String, String>,
    pregame_id: Option<String>,
    core: Option<CoreCache>,
    roster: Roster,
    next_fetch: Instant,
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

        if has_cache {
            let (bg_client, bg_catalog, bg_path, bg_wake) = (
                client.clone(),
                catalog.clone(),
                paths.catalog_cache.clone(),
                wake.clone(),
            );
            let _ = thread::Builder::new()
                .name("riot-catalog-refresh".into())
                .spawn(move || {
                    if let Some(fresh) = Catalog::fetch_remote(&bg_client, &bg_path) {
                        bg_client.set_version(fresh.version());
                        *bg_catalog.write().unwrap() = fresh;
                        let _ = bg_wake.send(());
                    }
                });
        }

        let names = Arc::new(NameDirectory::default());
        let ranks = Arc::new(RankDirectory::default());
        let match_storage =
            MatchCacheStorage::new(paths.match_cache.clone(), cfg.max_cached_matches);
        let careers = CareerService::new(
            client.clone(),
            ranks.clone(),
            match_storage,
            cfg,
            wake.clone(),
        );
        let history = MatchHistoryService::new(
            client.clone(),
            names.clone(),
            ranks,
            catalog.clone(),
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
            catalog,
            catalog_at: Instant::now(),
            party: Default::default(),
            presence_parties: HashMap::new(),
            pregame_id: None,
            core: None,
            roster: Roster::default(),
            next_fetch: Instant::now(),
        }
    }

    pub(crate) fn request_history(&self) {
        self.history.request();
    }

    pub(crate) fn request_match_ranks(&self, match_id: String) {
        self.history.request_match_ranks(match_id);
    }

    pub(crate) fn history_state(&self) -> HistoryState {
        self.history.state()
    }

    pub(crate) fn display_mode(&mut self) -> DisplayMode {
        self.display_mode.poll()
    }

    /// Refreshes remote state when due, then assembles the domain `Match` snapshot.
    pub(crate) fn tick(&mut self) -> Result<(Match, Duration)> {
        if Instant::now() >= self.next_fetch {
            let delay = self.fetch()?;
            self.next_fetch = Instant::now() + delay;
        }
        Ok((
            self.build_match(),
            self.next_fetch.saturating_duration_since(Instant::now()),
        ))
    }

    fn presence(&mut self) -> Result<Option<Presence>> {
        let v: Value = match self.client.local("/chat/v4/presences") {
            Ok(v) => v,
            Err(RiotError::NotFound) => return Ok(None),
            Err(RiotError::Http(_)) => return Err(RiotError::ClientClosed),
            Err(e) => return Err(e),
        };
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
            if puuid == self.client.puuid {
                own = Some(parsed);
            }
        }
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
        let (roster, delay) = match state {
            "MENUS" => {
                self.pregame_id = None;
                self.core = None;
                (None, self.cfg.menu_poll)
            }
            "PREGAME" => (self.fetch_pregame(fallback_queue)?, self.cfg.select_poll),
            "INGAME" => (self.fetch_live(presence.as_ref())?, self.cfg.live_poll),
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
            if let Some(p) = &presence {
                self.update_party(&p.party);
            }
            let puuids: Vec<String> = self
                .roster
                .players
                .iter()
                .map(|p| p.puuid.clone())
                .collect();
            self.names.resolve_missing(&self.client, &puuids);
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
                incognito: p.player_identity.unwrap_or_default().incognito,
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
                incognito: p.player_identity.unwrap_or_default().incognito,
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

    fn update_party(&mut self, party_id: &str) {
        if party_id.is_empty() || self.party.0 == party_id {
            return;
        }
        if let Ok(party) = self
            .client
            .glz::<Party>(&format!("/parties/v1/parties/{party_id}"))
        {
            self.party = (
                party_id.to_owned(),
                party.members.into_iter().map(|m| m.subject).collect(),
            );
        }
    }

    fn is_hidden(&self, p: &RawPlayer) -> bool {
        p.incognito && p.puuid != self.client.puuid && !self.party.1.contains(&p.puuid)
    }

    fn build_match(&self) -> Match {
        let r = &self.roster;
        let mut next_group = 0u8;
        let mut players = Vec::with_capacity(r.players.len());
        let teams: &[bool] = if r.mode.is_ffa() {
            &[true]
        } else {
            &[true, false]
        };

        for &ally in teams {
            let team_raw: Vec<_> = r
                .players
                .iter()
                .filter(|p| r.mode.is_ffa() || p.teammate == ally)
                .collect();
            let puuids: Vec<_> = team_raw.iter().map(|p| p.puuid.as_str()).collect();
            let (order, groups) = if r.mode.is_ffa() {
                let mut order: Vec<usize> = (0..team_raw.len()).collect();
                order.sort_by_key(|&i| team_raw[i].puuid != self.client.puuid);
                (order, vec![None; team_raw.len()])
            } else {
                let history_pairs = self.careers.shared_party_pairs(&puuids);
                let local_party = if ally {
                    &self.party.1
                } else {
                    static EMPTY: OnceLock<HashSet<String>> = OnceLock::new();
                    EMPTY.get_or_init(HashSet::new)
                };
                assign_parties(
                    &puuids,
                    &self.client.puuid,
                    local_party,
                    &self.presence_parties,
                    &history_pairs,
                    &mut next_group,
                )
            };

            for idx in order {
                let p = team_raw[idx];
                let local = p.puuid == self.client.puuid;
                let hidden = self.is_hidden(p);
                let (stats, ranks) = self.careers.get(&p.puuid, r.mode, &r.match_id);
                players.push(Player {
                    puuid: p.puuid.clone(),
                    riot_id: self.names.get(&p.puuid),
                    agent: p.agent.clone(),
                    local,
                    teammate: p.teammate,
                    locked: p.locked,
                    hidden,
                    party: groups[idx],
                    rank: ranks.rank.or(p.tier),
                    rr: ranks.rr,
                    peak: ranks.peak,
                    stats,
                });
            }
        }

        Match {
            phase: r.phase,
            mode: r.mode,
            map: r.map.clone(),
            score: r.score,
            players,
        }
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
