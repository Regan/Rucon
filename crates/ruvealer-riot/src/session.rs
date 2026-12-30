//! Polls the local presence and the pre-game / core-game endpoints, then joins
//! the roster with names, ranks and career statistics.

use crate::{
    careers::Careers,
    catalog::Catalog,
    client::{Error, Result, Riot},
    match_history::MatchHistory,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ruvealer_core::{HistoryState, Match, Mode, Phase, Player};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant},
};

const CATALOG_RETRY: Duration = Duration::from_secs(120);
/// Only used when local presence is unavailable and we must probe remote endpoints.
const CORE_FALLBACK_REFRESH: Duration = Duration::from_secs(15);

#[derive(Default, Clone, Debug, PartialEq)]
pub(crate) struct Presence {
    pub(crate) state: String,
    pub(crate) queue: String,
    pub(crate) map: String,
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
    let map = {
        let m = text(&data, "matchMap");
        if m.is_empty() {
            text(&data, "partyOwnerMatchMap")
        } else {
            m
        }
    };
    Some(Presence {
        state: text(&data, "sessionLoopState").to_ascii_uppercase(),
        queue: text(&data, "queueId"),
        map,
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

pub(crate) struct Session {
    riot: Arc<Riot>,
    careers: Careers,
    history: MatchHistory,
    catalog: Catalog,
    catalog_at: Instant,
    names: HashMap<String, Option<String>>,
    party: (String, HashSet<String>),
    presence_parties: HashMap<String, String>,
    pregame: Option<String>,
    core: Option<CoreCache>,
    roster: Roster,
    next_fetch: Instant,
}

impl Session {
    pub(crate) fn new(riot: Arc<Riot>, wake: Sender<()>) -> Self {
        let catalog = Catalog::load(&riot);
        riot.set_version(catalog.version());
        Self {
            careers: Careers::new(riot.clone(), wake.clone()),
            history: MatchHistory::new(riot.clone(), catalog.clone(), wake),
            riot,
            catalog,
            catalog_at: Instant::now(),
            names: HashMap::new(),
            party: Default::default(),
            presence_parties: HashMap::new(),
            pregame: None,
            core: None,
            roster: Roster::default(),
            next_fetch: Instant::now(),
        }
    }

    pub(crate) fn request_history(&self) {
        self.history.request();
    }

    pub(crate) fn history_state(&self) -> HistoryState {
        self.history.state()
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

    fn presence(&mut self) -> Result<Option<Presence>> {
        let v: Value = match self.riot.local("/chat/v4/presences") {
            Ok(v) => v,
            Err(Error::NotFound) => return Ok(None),
            Err(Error::Http(_)) => return Err(Error::ClientClosed),
            Err(e) => return Err(e),
        };
        let mut own = None;
        let mut parties = HashMap::new();
        for entry in v.get("presences").and_then(Value::as_array).into_iter().flatten() {
            if entry.get("product").and_then(Value::as_str) != Some("valorant") {
                continue;
            }
            let Some(puuid) = entry.get("puuid").and_then(Value::as_str) else {
                continue;
            };
            let Some(parsed) = entry
                .get("private")
                .and_then(Value::as_str)
                .and_then(parse_presence)
            else {
                continue;
            };
            if !parsed.party.is_empty() {
                parties.insert(puuid.to_owned(), parsed.party.clone());
            }
            if puuid == self.riot.puuid {
                own = Some(parsed);
            }
        }
        self.presence_parties = parties;
        Ok(own)
    }

    fn fetch(&mut self) -> Result<Duration> {
        if self.catalog.is_empty() && self.catalog_at.elapsed() > CATALOG_RETRY {
            self.catalog = Catalog::load(&self.riot);
            self.history.update_catalog(&self.catalog);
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
        let fallback_queue = presence.as_ref().map(|p| p.queue.as_str()).unwrap_or("");
        let (roster, delay) = match state {
            "MENUS" => {
                self.pregame = None;
                self.core = None;
                (None, Duration::from_secs(2))
            }
            "PREGAME" => (self.select(fallback_queue)?, Duration::from_millis(1500)),
            "INGAME" => (self.live(presence.as_ref())?, Duration::from_secs(3)),
            // Presence is missing or in an unknown state: probe both endpoints.
            _ => {
                let roster = match self.select(fallback_queue)? {
                    Some(r) => Some(r),
                    None => self.live(presence.as_ref())?,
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
        self.pregame = Some(id.clone());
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
            match_id: id,
            phase: Phase::Select,
            mode: Mode::from_queue(queue),
            map: self.catalog.map(&game.map_id),
            score: None,
            players,
        }))
    }

    fn live(&mut self, presence: Option<&Presence>) -> Result<Option<Roster>> {
        self.pregame = None;
        let score = presence.and_then(|p| p.score);
        // Once loaded into a match, rely on local presence for score and match-end
        // instead of re-polling remote core-game endpoints.
        if let Some(cache) = &mut self.core {
            let keep = match presence {
                Some(p) => cache.matches_presence(p),
                None => cache.fetched_at.elapsed() < CORE_FALLBACK_REFRESH,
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
            .riot
            .glz::<MatchRef>(&format!("/core-game/v1/players/{}", self.riot.puuid))
        {
            Ok(r) => r.match_id,
            Err(Error::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };
        let game: CoreGame = match self.riot.glz(&format!("/core-game/v1/matches/{id}")) {
            Ok(g) => g,
            Err(Error::NotFound) => return Ok(None),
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
        let fallback_queue = presence.map(|p| p.queue.as_str()).unwrap_or("");
        let effective_queue = if queue_id.is_empty() {
            fallback_queue.to_owned()
        } else {
            queue_id
        };
        let roster = Roster {
            match_id: id,
            phase: Phase::Live,
            mode: Mode::from_queue(&effective_queue),
            map: self.catalog.map(&game.map_id),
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
        let mut next_group = 0u8;
        let mut players = Vec::with_capacity(r.players.len());
        for ally in [true, false] {
            let team_raw: Vec<_> = r.players.iter().filter(|p| p.teammate == ally).collect();
            let puuids: Vec<_> = team_raw.iter().map(|p| p.puuid.as_str()).collect();
            let history_pairs = if r.mode == Mode::Deathmatch {
                Vec::new()
            } else {
                self.careers.shared_party_pairs(&puuids)
            };
            let local_party = if ally && r.mode != Mode::Deathmatch {
                &self.party.1
            } else {
                static EMPTY: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
                EMPTY.get_or_init(HashSet::new)
            };
            let (order, groups) = if r.mode == Mode::Deathmatch {
                let mut order: Vec<usize> = (0..team_raw.len()).collect();
                order.sort_by_key(|&i| team_raw[i].puuid != self.riot.puuid);
                (order, vec![None; team_raw.len()])
            } else {
                assign_parties(
                    &puuids,
                    &self.riot.puuid,
                    local_party,
                    &self.presence_parties,
                    &history_pairs,
                    &mut next_group,
                )
            };
            for idx in order {
                let p = team_raw[idx];
                let local = p.puuid == self.riot.puuid;
                let hidden = self.hidden(p);
                let (stats, ranks) = self.careers.get(&p.puuid, r.mode, &r.match_id);
                players.push(Player {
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

/// Groups players on a single team who are queued together, assigning shared
/// group IDs for parties of 2+ and returning a display order that keeps each
/// party adjacent (with the local player's group first).
fn assign_parties(
    puuids: &[&str],
    local_puuid: &str,
    local_party: &HashSet<String>,
    presence_parties: &HashMap<String, String>,
    history_pairs: &[(usize, usize)],
    next_group: &mut u8,
) -> (Vec<usize>, Vec<Option<u8>>) {
    let n = puuids.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let find_root = |parent: &mut [usize], mut x: usize| {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    };
    let union = |parent: &mut [usize], a: usize, b: usize| {
        let ra = find_root(parent, a);
        let rb = find_root(parent, b);
        if ra != rb {
            if ra < rb {
                parent[rb] = ra;
            } else {
                parent[ra] = rb;
            }
        }
    };

    // Local party membership from /parties/v1/parties is authoritative.
    let local_auth = local_party.contains(local_puuid);
    let in_local_party: Vec<bool> = puuids
        .iter()
        .map(|id| local_auth && local_party.contains(*id))
        .collect();
    if let Some(first) = in_local_party.iter().position(|&b| b) {
        for (i, &member) in in_local_party.iter().enumerate().skip(first + 1) {
            if member {
                union(&mut parent, first, i);
            }
        }
    }

    // Live presence partyId (e.g. friends in the match).
    for i in 0..n {
        for j in (i + 1)..n {
            if in_local_party[i] != in_local_party[j] {
                continue;
            }
            if let (Some(a), Some(b)) = (
                presence_parties.get(puuids[i]),
                presence_parties.get(puuids[j]),
            ) && !a.is_empty()
                && a == b
            {
                union(&mut parent, i, j);
            }
        }
    }

    // Recent match-details partyId for players outside our authoritative party.
    for &(i, j) in history_pairs {
        if i < n && j < n && !in_local_party[i] && !in_local_party[j] {
            union(&mut parent, i, j);
        }
    }

    // Collect connected components and assign IDs only to groups of 2+.
    let mut members_by_root: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let root = find_root(&mut parent, i);
        members_by_root.entry(root).or_default().push(i);
    }

    let mut components: Vec<Vec<usize>> = members_by_root.into_values().collect();
    for comp in &mut components {
        comp.sort_by_key(|&i| (puuids[i] != local_puuid, i));
    }
    // Order: local player's group first, then other parties (largest first), then solos.
    components.sort_by_key(|comp| {
        let has_local = comp.iter().any(|&i| puuids[i] == local_puuid);
        let is_party = comp.len() >= 2;
        (
            !has_local,
            !is_party,
            std::cmp::Reverse(comp.len()),
            comp[0],
        )
    });

    let mut groups = vec![None; n];
    let mut order = Vec::with_capacity(n);
    for comp in components {
        let id = if comp.len() >= 2 {
            let id = *next_group;
            *next_group = next_group.wrapping_add(1);
            Some(id)
        } else {
            None
        };
        for idx in comp {
            groups[idx] = id;
            order.push(idx);
        }
    }
    (order, groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_and_nested_presence_formats() {
        let flat = STANDARD.encode(
            r#"{"isValid":true,"sessionLoopState":"INGAME","queueId":"competitive","matchMap":"/Game/Maps/Ascent/Ascent","partyOwnerMatchScoreAllyTeam":5,
                "partyOwnerMatchScoreEnemyTeam":3,"partyId":"p1","partyClientVersion":"release-1"}"#,
        );
        assert_eq!(
            parse_presence(&flat).unwrap(),
            Presence {
                state: "INGAME".into(),
                queue: "competitive".into(),
                map: "/Game/Maps/Ascent/Ascent".into(),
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

    #[test]
    fn party_grouping_sorts_stacks_and_respects_authoritative_local_party() {
        let puuids = ["solo1", "friend", "duo_a", "me", "duo_b"];
        let local_party: HashSet<String> = ["me".into(), "friend".into()].into();
        let presence = HashMap::new();
        // History says friend once queued with solo1, and duo_a queued with duo_b.
        let history = [(1, 0), (2, 4)];
        let mut next = 0;
        let (order, groups) =
            assign_parties(&puuids, "me", &local_party, &presence, &history, &mut next);
        let ordered_puuids: Vec<_> = order.iter().map(|&i| puuids[i]).collect();
        let ordered_groups: Vec<_> = order.iter().map(|&i| groups[i]).collect();
        // Local duo comes first (me at index 0), then the other duo, then solo1 (not merged).
        assert_eq!(ordered_puuids, ["me", "friend", "duo_a", "duo_b", "solo1"]);
        assert_eq!(ordered_groups, [Some(0), Some(0), Some(1), Some(1), None]);
        assert_eq!(next, 2);
    }

    #[test]
    fn live_presence_links_opponents_and_keeps_solos_ungrouped() {
        let puuids = ["e0", "e1", "e2", "e3", "e4"];
        let local_party = HashSet::new();
        let presence: HashMap<String, String> = [
            ("e1".into(), "party-x".into()),
            ("e4".into(), "party-x".into()),
        ]
        .into();
        let mut next = 2;
        let (order, groups) =
            assign_parties(&puuids, "me", &local_party, &presence, &[], &mut next);
        let ordered_puuids: Vec<_> = order.iter().map(|&i| puuids[i]).collect();
        let ordered_groups: Vec<_> = order.iter().map(|&i| groups[i]).collect();
        assert_eq!(ordered_puuids, ["e1", "e4", "e0", "e2", "e3"]);
        assert_eq!(ordered_groups, [Some(2), Some(2), None, None, None]);
    }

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
