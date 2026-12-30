//! On-demand loader for the local player's recent match history and full
//! post-game scoreboards.

use crate::{
    catalog::Catalog,
    client::{Error, Result, Riot},
};
use ruvealer_core::{
    HistoryEntry, HistoryState, Mode, Outcome, ScoreboardPlayer, normalize_tier,
};
use serde::Deserialize;
use std::{
    cmp::Reverse,
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex,
        mpsc::Sender,
    },
    thread,
    time::Duration,
};

const LIST_LIMIT: usize = 12;
const PACE: Duration = Duration::from_millis(60);

struct Shared {
    state: Mutex<HistoryState>,
    cache: Mutex<HashMap<String, HistoryEntry>>,
    names: Mutex<HashMap<String, Option<String>>>,
    catalog: Mutex<Catalog>,
    trigger: Mutex<(bool, bool)>, // (requested, closed)
    ready: Condvar,
}

pub(crate) struct MatchHistory {
    shared: Arc<Shared>,
}

impl Drop for MatchHistory {
    fn drop(&mut self) {
        self.shared.trigger.lock().unwrap().1 = true;
        self.shared.ready.notify_all();
    }
}

impl MatchHistory {
    pub(crate) fn new(riot: Arc<Riot>, catalog: Catalog, wake: Sender<()>) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(HistoryState::Idle),
            cache: Mutex::new(HashMap::new()),
            names: Mutex::new(HashMap::new()),
            catalog: Mutex::new(catalog),
            trigger: Mutex::new((false, false)),
            ready: Condvar::new(),
        });
        let worker_shared = shared.clone();
        thread::Builder::new()
            .name("riot-history".into())
            .spawn(move || worker(&riot, &worker_shared, &wake))
            .expect("failed to start history worker");
        Self { shared }
    }

    pub(crate) fn update_catalog(&self, catalog: &Catalog) {
        let mut guard = self.shared.catalog.lock().unwrap();
        if guard.is_empty() && !catalog.is_empty() {
            *guard = catalog.clone();
        }
    }

    pub(crate) fn request(&self) {
        let mut t = self.shared.trigger.lock().unwrap();
        t.0 = true;
        self.shared.ready.notify_one();
    }

    pub(crate) fn state(&self) -> HistoryState {
        self.shared.state.lock().unwrap().clone()
    }
}

fn worker(riot: &Riot, shared: &Shared, wake: &Sender<()>) {
    loop {
        {
            let mut t = shared.trigger.lock().unwrap();
            while !t.0 && !t.1 {
                t = shared.ready.wait(t).unwrap();
            }
            if t.1 {
                return;
            }
            t.0 = false;
        }
        fetch_all(riot, shared, wake);
    }
}

fn fetch_all(riot: &Riot, shared: &Shared, wake: &Sender<()>) {
    let existing = shared.state.lock().unwrap().entries().to_vec();
    *shared.state.lock().unwrap() = HistoryState::Loading(existing);
    let _ = wake.send(());

    let list = retry(|| {
        riot.pd::<HistoryList>(&format!(
            "/match-history/v1/history/{}?startIndex=0&endIndex={LIST_LIMIT}",
            riot.puuid
        ))
    });
    let ids: Vec<String> = match list {
        Ok(list) => list
            .history
            .into_iter()
            .take(LIST_LIMIT)
            .map(|e| e.match_id)
            .collect(),
        Err(e) => {
            *shared.state.lock().unwrap() = HistoryState::Error(e.to_string());
            let _ = wake.send(());
            return;
        }
    };

    let catalog = shared.catalog.lock().unwrap().clone();
    let mut entries = Vec::with_capacity(ids.len());

    for id in ids {
        if shared.trigger.lock().unwrap().1 {
            return;
        }
        if let Some(cached) = shared.cache.lock().unwrap().get(&id).cloned() {
            entries.push(cached);
            *shared.state.lock().unwrap() = HistoryState::Loading(entries.clone());
            let _ = wake.send(());
            continue;
        }
        thread::sleep(PACE);
        match retry(|| riot.pd::<FullDetails>(&format!("/match-details/v1/matches/{id}"))) {
            Ok(details) => {
                if let Some(mut entry) = build_entry(details, &riot.puuid, &catalog) {
                    resolve_missing_names(riot, shared, &mut entry);
                    shared
                        .cache
                        .lock()
                        .unwrap()
                        .insert(entry.match_id.clone(), entry.clone());
                    entries.push(entry);
                    *shared.state.lock().unwrap() = HistoryState::Loading(entries.clone());
                    let _ = wake.send(());
                }
            }
            Err(Error::NotFound) => continue,
            Err(Error::RateLimited(_)) => {
                if entries.is_empty() {
                    *shared.state.lock().unwrap() =
                        HistoryState::Error("Rate limited by Riot — try again shortly".into());
                    let _ = wake.send(());
                    return;
                }
                break;
            }
            Err(e) => {
                if entries.is_empty() {
                    *shared.state.lock().unwrap() = HistoryState::Error(e.to_string());
                    let _ = wake.send(());
                    return;
                }
                break;
            }
        }
    }

    *shared.state.lock().unwrap() = HistoryState::Ready(entries);
    let _ = wake.send(());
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

/// Match details often omit `gameName`/`tagLine`; batch-resolve missing PUUIDs
/// via `/name-service/v2/players` and cache them across matches.
fn resolve_missing_names(riot: &Riot, shared: &Shared, entry: &mut HistoryEntry) {
    let missing: Vec<String> = {
        let mut names = shared.names.lock().unwrap();
        let mut missing = Vec::new();
        for p in &mut entry.players {
            if !p.name.is_empty() {
                names
                    .entry(p.puuid.clone())
                    .or_insert_with(|| Some(p.name.clone()));
            } else if let Some(cached) = names.get(&p.puuid) {
                if let Some(name) = cached {
                    p.name = name.clone();
                }
            } else {
                missing.push(p.puuid.clone());
            }
        }
        missing
    };
    if missing.is_empty() {
        return;
    }
    if let Ok(resolved) =
        retry(|| riot.pd_put::<Vec<NameEntry>>("/name-service/v2/players", &missing))
    {
        let mut names = shared.names.lock().unwrap();
        for e in resolved {
            let formatted = if e.game_name.is_empty() {
                None
            } else if e.tag_line.is_empty() {
                Some(e.game_name)
            } else {
                Some(format!("{}#{}", e.game_name, e.tag_line))
            };
            names.insert(e.subject, formatted);
        }
        for p in &mut entry.players {
            if p.name.is_empty()
                && let Some(Some(name)) = names.get(&p.puuid)
            {
                p.name = name.clone();
            }
        }
    }
}

fn retry<T>(mut f: impl FnMut() -> Result<T>) -> Result<T> {
    for attempt in 0..2 {
        match f() {
            Err(Error::RateLimited(wait)) => {
                let backoff = wait
                    .max(Duration::from_secs(2u64 << attempt))
                    .min(Duration::from_secs(6));
                thread::sleep(backoff);
            }
            other => return other,
        }
    }
    f()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HistoryList {
    #[serde(default)]
    history: Vec<HistoryItem>,
}

#[derive(Deserialize)]
struct HistoryItem {
    #[serde(rename = "MatchID")]
    match_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FullDetails {
    match_info: MatchInfo,
    #[serde(default)]
    players: Vec<FullPlayer>,
    teams: Option<Vec<FullTeam>>,
    round_results: Option<Vec<FullRound>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct MatchInfo {
    match_id: String,
    map_id: String,
    game_start_millis: u64,
    #[serde(alias = "queueID", alias = "queueId")]
    queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FullPlayer {
    subject: String,
    #[serde(default)]
    game_name: String,
    #[serde(default)]
    tag_line: String,
    #[serde(default)]
    team_id: String,
    #[serde(default)]
    party_id: String,
    #[serde(default)]
    character_id: String,
    #[serde(default)]
    competitive_tier: u32,
    stats: Option<FullStats>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct FullStats {
    score: u32,
    rounds_played: u32,
    kills: u32,
    deaths: u32,
    assists: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FullTeam {
    team_id: String,
    #[serde(default)]
    won: bool,
    #[serde(default)]
    rounds_won: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FullRound {
    player_stats: Option<Vec<FullRoundPlayer>>,
}

#[derive(Deserialize)]
struct FullRoundPlayer {
    subject: String,
    damage: Option<Vec<FullDamage>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct FullDamage {
    damage: u32,
    headshots: u32,
    bodyshots: u32,
    legshots: u32,
}

#[derive(Default)]
struct CombatTotals {
    damage: u64,
    headshots: u64,
    hits: u64,
}

fn percent(part: u64, total: u64) -> u8 {
    ((part * 100 + total / 2) / total.max(1)).min(100) as u8
}

fn build_entry(d: FullDetails, local_puuid: &str, catalog: &Catalog) -> Option<HistoryEntry> {
    let mode = Mode::from_queue(&d.match_info.queue_id);
    let me = d.players.iter().find(|p| p.subject == local_puuid)?;
    let my_team = me.team_id.as_str();

    let mut combat: HashMap<&str, CombatTotals> = HashMap::new();
    for round in d.round_results.iter().flatten() {
        for ps in round.player_stats.iter().flatten() {
            let entry = combat.entry(ps.subject.as_str()).or_default();
            for dmg in ps.damage.iter().flatten() {
                entry.damage += u64::from(dmg.damage);
                entry.headshots += u64::from(dmg.headshots);
                entry.hits +=
                    u64::from(dmg.headshots) + u64::from(dmg.bodyshots) + u64::from(dmg.legshots);
            }
        }
    }

    // Count party occurrences per team so only groups of 2+ receive a shared party color.
    let mut party_counts: HashMap<(bool, &str), usize> = HashMap::new();
    for p in &d.players {
        if p.stats.is_some() && !p.party_id.is_empty() && mode != Mode::Deathmatch {
            let ally = p.team_id == my_team;
            *party_counts.entry((ally, p.party_id.as_str())).or_default() += 1;
        }
    }
    let mut party_ids: HashMap<(bool, &str), u8> = HashMap::new();
    let mut next_party = 0u8;
    for ally in [true, false] {
        for p in &d.players {
            if p.stats.is_none() || p.party_id.is_empty() || mode == Mode::Deathmatch {
                continue;
            }
            if (p.team_id == my_team) != ally {
                continue;
            }
            let key = (ally, p.party_id.as_str());
            if party_counts.get(&key).copied().unwrap_or(0) >= 2 && !party_ids.contains_key(&key) {
                party_ids.insert(key, next_party);
                next_party = next_party.wrapping_add(1);
            }
        }
    }

    let mut players: Vec<ScoreboardPlayer> = d
        .players
        .iter()
        .filter_map(|p| {
            let s = p.stats.as_ref()?;
            let rounds = u64::from(s.rounds_played.max(1));
            let c = combat.get(p.subject.as_str());
            let hits = c.map_or(0, |c| c.hits);
            let hs = c.map_or(0, |c| percent(c.headshots, hits));
            let adr = c.map_or(0, |c| {
                ((c.damage + rounds / 2) / rounds).min(u64::from(u16::MAX)) as u16
            });
            let acs = ((u64::from(s.score) + rounds / 2) / rounds).min(u64::from(u16::MAX)) as u16;
            let ally = p.team_id == my_team;
            let party = party_ids.get(&(ally, p.party_id.as_str())).copied();
            let tier = u8::try_from(p.competitive_tier).ok();
            let rank = tier.and_then(|t| if t == 0 { Some(0) } else { normalize_tier(t, false) });
            let name = if p.game_name.is_empty() {
                String::new()
            } else if p.tag_line.is_empty() {
                p.game_name.clone()
            } else {
                format!("{}#{}", p.game_name, p.tag_line)
            };
            Some(ScoreboardPlayer {
                puuid: p.subject.clone(),
                name,
                agent: catalog.agent(&p.character_id),
                local: p.subject == local_puuid,
                teammate: ally,
                party,
                rank,
                kills: s.kills.min(u32::from(u16::MAX)) as u16,
                deaths: s.deaths.min(u32::from(u16::MAX)) as u16,
                assists: s.assists.min(u32::from(u16::MAX)) as u16,
                acs,
                hs,
                adr,
            })
        })
        .collect();

    // Sort teams: allies first (by ACS desc, kills desc), then opponents (by ACS desc, kills desc).
    players.sort_by_key(|p| (!p.teammate, Reverse(p.acs), Reverse(p.kills)));

    let teams = d.teams.as_deref().unwrap_or(&[]);
    let my_won = teams.iter().any(|t| t.team_id == my_team && t.won);
    let any_won = teams.iter().any(|t| t.won);
    let outcome = if my_won {
        Outcome::Win
    } else if any_won {
        Outcome::Loss
    } else {
        Outcome::Draw
    };

    let ally_rounds = teams
        .iter()
        .find(|t| t.team_id == my_team)
        .map(|t| t.rounds_won)
        .unwrap_or(0)
        .min(u32::from(u16::MAX)) as u16;
    let enemy_rounds = teams
        .iter()
        .filter(|t| t.team_id != my_team)
        .map(|t| t.rounds_won)
        .max()
        .unwrap_or(0)
        .min(u32::from(u16::MAX)) as u16;

    let local = players.iter().find(|p| p.local)?;
    let score = if mode == Mode::Deathmatch {
        let top = players.iter().map(|p| p.kills).max().unwrap_or(0);
        [local.kills, top]
    } else {
        [ally_rounds, enemy_rounds]
    };

    Some(HistoryEntry {
        match_id: d.match_info.match_id,
        map: catalog.map(&d.match_info.map_id),
        mode,
        started_ms: d.match_info.game_start_millis,
        outcome,
        score,
        local_agent: local.agent.clone(),
        local_kda: [local.kills, local.deaths, local.assists],
        local_acs: local.acs,
        local_hs: local.hs,
        local_rank: local.rank,
        players,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_full_scoreboard_with_parties_hs_and_adr() {
        let raw: FullDetails = serde_json::from_str(
            r#"{
                "matchInfo": {
                    "matchId": "m-1",
                    "mapId": "/Game/Maps/Ascent/Ascent",
                    "gameStartMillis": 1700000000000,
                    "queueID": "competitive"
                },
                "players": [
                    {"subject":"me","gameName":"Ace","tagLine":"001","teamId":"Blue","partyId":"p1","characterId":"","competitiveTier":19,"stats":{"score":5000,"roundsPlayed":20,"kills":22,"deaths":12,"assists":4}},
                    {"subject":"duo","gameName":"Duo","tagLine":"002","teamId":"Blue","partyId":"p1","characterId":"","competitiveTier":18,"stats":{"score":4000,"roundsPlayed":20,"kills":16,"deaths":14,"assists":8}},
                    {"subject":"opp","gameName":"Foe","tagLine":"003","teamId":"Red","partyId":"p2","characterId":"","competitiveTier":20,"stats":{"score":4400,"roundsPlayed":20,"kills":18,"deaths":15,"assists":3}}
                ],
                "teams": [
                    {"teamId":"Blue","won":true,"roundsWon":13},
                    {"teamId":"Red","won":false,"roundsWon":7}
                ],
                "roundResults": [
                    {"playerStats": [
                        {"subject":"me","damage":[{"damage":3000,"headshots":20,"bodyshots":50,"legshots":10}]}
                    ]}
                ]
            }"#,
        )
        .unwrap();
        let entry = build_entry(raw, "me", &Catalog::default()).unwrap();
        assert_eq!(entry.map, "Ascent");
        assert_eq!(entry.mode, Mode::Competitive);
        assert_eq!(entry.outcome, Outcome::Win);
        assert_eq!(entry.score, [13, 7]);
        assert_eq!(entry.local_kda, [22, 12, 4]);
        assert_eq!(entry.local_acs, 250);
        assert_eq!(entry.local_hs, 25);
        assert_eq!(entry.local_rank, Some(19));
        assert_eq!(entry.players[0].adr, 150);
        assert_eq!(entry.players[0].party, Some(0));
        assert_eq!(entry.players[1].party, Some(0));
        assert_eq!(entry.players[2].party, None);
    }
}
