//! Polls the local presence and the pre-game / core-game endpoints, then joins
//! the roster with names, ranks and career statistics.

use crate::{
    careers::Careers,
    catalog::Catalog,
    client::{Error, Result, Riot},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ruvealer_core::{Match, Mode, Phase, Player};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant},
};

const CATALOG_RETRY: Duration = Duration::from_secs(120);
const CORE_REFRESH: Duration = Duration::from_secs(15);

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Presence {
    pub(crate) state: String,
    pub(crate) queue: String,
    pub(crate) score: Option<[u16; 2]>,
    pub(crate) party: String,
    pub(crate) version: String,
}

/// Depth-first search, so both the flat and the nested presence formats work.
fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|child| find(child, key))),
        Value::Array(items) => items.iter().find_map(|child| find(child, key)),
        _ => None,
    }
}

fn text(v: &Value, key: &str) -> String {
    find(v, key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn number(v: &Value, key: &str) -> Option<u16> {
    let v = find(v, key)?;
    v.as_u64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .and_then(|n| u16::try_from(n).ok())
}

pub(crate) fn parse_presence(private: &str) -> Option<Presence> {
    let data: Value = serde_json::from_slice(&STANDARD.decode(private.trim()).ok()?).ok()?;
    let score = number(&data, "partyOwnerMatchScoreAllyTeam")
        .zip(number(&data, "partyOwnerMatchScoreEnemyTeam"))
        .map(|(a, b)| [a, b]);
    Some(Presence {
        state: text(&data, "sessionLoopState").to_ascii_uppercase(),
        queue: text(&data, "queueId"),
        score,
        party: text(&data, "partyId"),
        version: text(&data, "partyClientVersion"),
    })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct Identity {
    incognito: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MatchRef {
    #[serde(rename = "MatchID")]
    match_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Pregame {
    ally_team: Option<PregameTeam>,
    #[serde(default, rename = "MapID")]
    map_id: String,
    #[serde(default, rename = "QueueID")]
    queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PregameTeam {
    #[serde(default)]
    players: Vec<PregamePlayer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PregamePlayer {
    subject: String,
    #[serde(default, rename = "CharacterID")]
    character_id: String,
    #[serde(default)]
    character_selection_state: String,
    #[serde(default)]
    competitive_tier: u32,
    player_identity: Option<Identity>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CoreGame {
    #[serde(default)]
    players: Vec<CorePlayer>,
    #[serde(default, rename = "MapID")]
    map_id: String,
    matchmaking_data: Option<Matchmaking>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Matchmaking {
    #[serde(default, rename = "QueueID")]
    queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CorePlayer {
    subject: String,
    #[serde(default, rename = "TeamID")]
    team_id: String,
    #[serde(default, rename = "CharacterID")]
    character_id: String,
    player_identity: Option<Identity>,
    #[serde(default)]
    is_coach: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NameEntry {
    subject: String,
    #[serde(default)]
    game_name: String,
    #[serde(default)]
    tag_line: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Party {
    #[serde(default)]
    members: Vec<PartyMember>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PartyMember {
    subject: String,
}

#[derive(Clone)]
struct RawPlayer {
    puuid: String,
    agent: String,
    teammate: bool,
    locked: bool,
    incognito: bool,
    tier: Option<u8>,
}

#[derive(Default, Clone)]
struct Roster {
    phase: Phase,
    mode: Mode,
    map: String,
    score: Option<[u16; 2]>,
    players: Vec<RawPlayer>,
}

pub(crate) struct Session {
    riot: Arc<Riot>,
    careers: Careers,
    catalog: Catalog,
    catalog_at: Instant,
    names: HashMap<String, Option<String>>,
    party: (String, HashSet<String>),
    pregame: Option<String>,
    core: Option<(String, Instant, Roster)>,
    roster: Roster,
    next_fetch: Instant,
}

impl Session {
    pub(crate) fn new(riot: Arc<Riot>, wake: Sender<()>) -> Self {
        let catalog = Catalog::load(&riot);
        riot.set_version(catalog.version());
        Self {
            careers: Careers::new(riot.clone(), wake),
            riot,
            catalog,
            catalog_at: Instant::now(),
            names: HashMap::new(),
            party: Default::default(),
            pregame: None,
            core: None,
            roster: Roster::default(),
            next_fetch: Instant::now(),
        }
    }

    /// Refreshes remote state when due, then rebuilds the match from caches.
    /// Returns the time until the next remote refresh.
    pub(crate) fn tick(&mut self) -> Result<(Match, Duration)> {
        if Instant::now() >= self.next_fetch {
            let delay = self.fetch()?;
            self.next_fetch = Instant::now() + delay;
        }
        Ok((
            self.build(),
            self.next_fetch.saturating_duration_since(Instant::now()),
        ))
    }

    fn presence(&self) -> Result<Option<Presence>> {
        let v: Value = match self.riot.local("/chat/v4/presences") {
            Ok(v) => v,
            Err(Error::NotFound) => return Ok(None),
            Err(Error::Http(_)) => return Err(Error::ClientClosed),
            Err(e) => return Err(e),
        };
        Ok(v.get("presences")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|p| {
                p.get("puuid").and_then(Value::as_str) == Some(self.riot.puuid.as_str())
                    && p.get("product").and_then(Value::as_str) == Some("valorant")
            })
            .and_then(|p| parse_presence(p.get("private")?.as_str()?)))
    }

    fn fetch(&mut self) -> Result<Duration> {
        if self.catalog.is_empty() && self.catalog_at.elapsed() > CATALOG_RETRY {
            self.catalog = Catalog::load(&self.riot);
            self.catalog_at = Instant::now();
        }
        let presence = self.presence()?;
        let state = match &presence {
            Some(p) => {
                self.riot.set_version(&p.version);
                p.state.as_str()
            }
            None => {
                if !self.riot.game_running()? {
                    return Err(Error::GameClosed);
                }
                ""
            }
        };
        let score = presence.as_ref().and_then(|p| p.score);
        let fallback_queue = presence.as_ref().map(|p| p.queue.as_str()).unwrap_or("");
        let (roster, delay) = match state {
            "MENUS" => {
                self.pregame = None;
                self.core = None;
                (None, Duration::from_secs(2))
            }
            "PREGAME" => (self.select(fallback_queue)?, Duration::from_millis(1500)),
            "INGAME" => (self.live(score, fallback_queue)?, Duration::from_secs(3)),
            // Presence is missing or in an unknown state: probe both endpoints.
            _ => {
                let roster = match self.select(fallback_queue)? {
                    Some(r) => Some(r),
                    None => self.live(score, fallback_queue)?,
                };
                (roster, Duration::from_secs(3))
            }
        };
        self.roster = roster.unwrap_or_default();
        if self.roster.phase != Phase::Waiting {
            if let Some(p) = &presence {
                self.update_party(&p.party);
            }
            self.resolve_names();
        }
        Ok(delay)
    }

    fn select(&mut self, fallback_queue: &str) -> Result<Option<Roster>> {
        let id = match self.pregame.clone() {
            Some(id) => id,
            None => match self
                .riot
                .glz::<MatchRef>(&format!("/pregame/v1/players/{}", self.riot.puuid))
            {
                Ok(r) => r.match_id,
                Err(Error::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            },
        };
        let game: Pregame = match self.riot.glz(&format!("/pregame/v1/matches/{id}")) {
            Ok(g) => g,
            Err(Error::NotFound) => {
                self.pregame = None;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        self.pregame = Some(id);
        self.core = None;
        let players = game
            .ally_team
            .map(|t| t.players)
            .unwrap_or_default()
            .into_iter()
            .map(|p| RawPlayer {
                agent: if p.character_id.is_empty() {
                    String::new()
                } else {
                    self.catalog.agent(&p.character_id)
                },
                locked: p.character_selection_state.eq_ignore_ascii_case("locked"),
                incognito: p.player_identity.unwrap_or_default().incognito,
                tier: u8::try_from(p.competitive_tier).ok(),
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
            phase: Phase::Select,
            mode: Mode::from_queue(queue),
            map: self.catalog.map(&game.map_id),
            score: None,
            players,
        }))
    }

    fn live(&mut self, score: Option<[u16; 2]>, fallback_queue: &str) -> Result<Option<Roster>> {
        self.pregame = None;
        if let Some((_, at, roster)) = &self.core
            && at.elapsed() < CORE_REFRESH
        {
            return Ok(Some(Roster {
                score,
                ..roster.clone()
            }));
        }
        let id = match self
            .riot
            .glz::<MatchRef>(&format!("/core-game/v1/players/{}", self.riot.puuid))
        {
            Ok(r) => r.match_id,
            Err(Error::NotFound) => {
                self.core = None;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let game: CoreGame = match self.riot.glz(&format!("/core-game/v1/matches/{id}")) {
            Ok(g) => g,
            Err(Error::NotFound) => {
                self.core = None;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        let me = &self.riot.puuid;
        let my_team = game
            .players
            .iter()
            .find(|p| &p.subject == me)
            .map(|p| p.team_id.clone())
            .unwrap_or_else(|| "Blue".into());
        let players = game
            .players
            .into_iter()
            .filter(|p| !p.is_coach)
            .map(|p| RawPlayer {
                agent: self.catalog.agent(&p.character_id),
                teammate: p.team_id == my_team,
                locked: true,
                incognito: p.player_identity.unwrap_or_default().incognito,
                tier: None,
                puuid: p.subject,
            })
            .collect();
        let queue_id = game
            .matchmaking_data
            .map(|m| m.queue_id)
            .unwrap_or_default();
        let queue = if queue_id.is_empty() {
            fallback_queue
        } else {
            &queue_id
        };
        let roster = Roster {
            phase: Phase::Live,
            mode: Mode::from_queue(queue),
            map: self.catalog.map(&game.map_id),
            score: None,
            players,
        };
        self.core = Some((id, Instant::now(), roster.clone()));
        Ok(Some(Roster { score, ..roster }))
    }

    fn update_party(&mut self, party: &str) {
        if party.is_empty() || self.party.0 == party {
            return;
        }
        if let Ok(p) = self.riot.glz::<Party>(&format!("/parties/v1/parties/{party}")) {
            self.party = (
                party.to_owned(),
                p.members.into_iter().map(|m| m.subject).collect(),
            );
        }
    }

    fn hidden(&self, p: &RawPlayer) -> bool {
        p.incognito && p.puuid != self.riot.puuid && !self.party.1.contains(&p.puuid)
    }

    /// Resolves Riot IDs for all players in the lobby, including incognito players
    /// so they can be shown if the user clicks Reveal.
    fn resolve_names(&mut self) {
        let missing: Vec<_> = self
            .roster
            .players
            .iter()
            .filter(|p| !self.names.contains_key(&p.puuid))
            .map(|p| p.puuid.clone())
            .collect();
        if missing.is_empty() {
            return;
        }
        if let Ok(entries) = self
            .riot
            .pd_put::<Vec<NameEntry>>("/name-service/v2/players", &missing)
        {
            for e in entries {
                let name = (!e.game_name.is_empty()).then(|| format!("{}#{}", e.game_name, e.tag_line));
                self.names.insert(e.subject, name);
            }
        }
    }

    fn build(&self) -> Match {
        let r = &self.roster;
        let mut raw: Vec<_> = r.players.iter().collect();
        // Your team first, you at the top, so its statistics are fetched first.
        raw.sort_by_key(|p| (!p.teammate, p.puuid != self.riot.puuid));
        let players = raw
            .into_iter()
            .map(|p| {
                let local = p.puuid == self.riot.puuid;
                let hidden = self.hidden(p);
                let (stats, ranks) = self.careers.get(&p.puuid, r.mode);
                Player {
                    puuid: p.puuid.clone(),
                    name: self
                        .names
                        .get(&p.puuid)
                        .and_then(|n| n.clone())
                        .unwrap_or_default(),
                    agent: p.agent.clone(),
                    local,
                    teammate: p.teammate,
                    locked: p.locked,
                    hidden,
                    rank: ranks.rank.or(p.tier),
                    peak: ranks.peak,
                    stats,
                }
            })
            .collect();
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
    fn flat_and_nested_presence_formats() {
        let flat = STANDARD.encode(
            r#"{"isValid":true,"sessionLoopState":"INGAME","queueId":"competitive","partyOwnerMatchScoreAllyTeam":5,
                "partyOwnerMatchScoreEnemyTeam":3,"partyId":"p1","partyClientVersion":"release-1"}"#,
        );
        assert_eq!(
            parse_presence(&flat).unwrap(),
            Presence {
                state: "INGAME".into(),
                queue: "competitive".into(),
                score: Some([5, 3]),
                party: "p1".into(),
                version: "release-1".into()
            }
        );
        let nested = STANDARD.encode(
            r#"{"isValid":true,"matchPresenceData":{"sessionLoopState":"pregame"},
                "partyPresenceData":{"partyId":"p2","partyOwnerMatchScoreAllyTeam":"0"}}"#,
        );
        let p = parse_presence(&nested).unwrap();
        assert_eq!((p.state.as_str(), p.party.as_str(), p.score), ("PREGAME", "p2", None));
        assert!(parse_presence("not base64!").is_none());
    }
}
