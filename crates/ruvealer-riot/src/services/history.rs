//! On-demand loader for the local player's recent match history and full
//! post-game scoreboards.

use crate::{
    config::RiotConfig,
    dto::match_data::{MatchDetailsResponse, MatchHistoryResponse},
    error::RiotError,
    services::names::NameDirectory,
    storage::Catalog,
    transport::{RiotClient, with_rate_limit_retry},
};
use ruvealer_core::{
    HistoryEntry, HistoryState, Mode, Outcome, RankTier, RiotId, ScoreboardPlayer, per_round,
    percent,
};
use std::{
    cmp::Reverse,
    collections::HashMap,
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
    thread,
    time::Duration,
};

struct Shared {
    state: Mutex<HistoryState>,
    cache: Mutex<HashMap<String, HistoryEntry>>,
    catalog: Mutex<Catalog>,
    trigger: Mutex<(bool, bool)>,
    ready: Condvar,
}

pub(crate) struct MatchHistoryService {
    shared: Arc<Shared>,
}

impl Drop for MatchHistoryService {
    fn drop(&mut self) {
        self.shared.trigger.lock().unwrap().1 = true;
        self.shared.ready.notify_all();
    }
}

impl MatchHistoryService {
    pub(crate) fn new(
        client: Arc<RiotClient>,
        names: Arc<NameDirectory>,
        catalog: Catalog,
        cfg: RiotConfig,
        wake: Sender<()>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(HistoryState::Idle),
            cache: Mutex::new(HashMap::new()),
            catalog: Mutex::new(catalog),
            trigger: Mutex::new((false, false)),
            ready: Condvar::new(),
        });
        let worker_shared = shared.clone();
        thread::Builder::new()
            .name("riot-history".into())
            .spawn(move || worker(&client, &names, &worker_shared, cfg, &wake))
            .expect("failed to start match history worker");
        Self { shared }
    }

    pub(crate) fn update_catalog(&self, catalog: &Catalog) {
        let mut guard = self.shared.catalog.lock().unwrap();
        if guard.is_empty() && !catalog.is_empty() {
            *guard = catalog.clone();
        }
    }

    pub(crate) fn request(&self) {
        self.shared.trigger.lock().unwrap().0 = true;
        self.shared.ready.notify_one();
    }

    pub(crate) fn state(&self) -> HistoryState {
        self.shared.state.lock().unwrap().clone()
    }
}

fn worker(
    client: &RiotClient,
    names: &NameDirectory,
    shared: &Shared,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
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
        fetch_all(client, names, shared, cfg, wake);
    }
}

fn fetch_all(
    client: &RiotClient,
    names: &NameDirectory,
    shared: &Shared,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
    let existing = shared.state.lock().unwrap().entries().to_vec();
    *shared.state.lock().unwrap() = HistoryState::Loading(existing);
    let _ = wake.send(());

    let list = with_rate_limit_retry(2, Duration::from_secs(6), || {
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

        thread::sleep(cfg.detail_pace);
        match with_rate_limit_retry(2, Duration::from_secs(6), || {
            client.pd::<MatchDetailsResponse>(&format!("/match-details/v1/matches/{id}"))
        }) {
            Ok(details) => {
                if let Some(mut entry) = build_entry(&details, &client.puuid, &catalog) {
                    hydrate_names(client, names, &mut entry);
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
            Err(RiotError::NotFound) => continue,
            Err(RiotError::RateLimited(_)) => {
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

#[derive(Default)]
struct CombatTotals {
    damage: u64,
    headshots: u64,
    hits: u64,
}

fn build_entry(
    d: &MatchDetailsResponse,
    local_puuid: &str,
    catalog: &Catalog,
) -> Option<HistoryEntry> {
    let mode = Mode::from_queue(&d.match_info.queue_id);
    let me = d.players.iter().find(|p| p.subject == local_puuid)?;
    let my_team = me.team_id.as_str();

    let mut combat: HashMap<&str, CombatTotals> = HashMap::new();
    for round in d.round_results.iter().flatten() {
        for ps in round.player_stats.iter().flatten() {
            let totals = combat.entry(ps.subject.as_str()).or_default();
            for dmg in ps.damage.iter().flatten() {
                totals.damage += u64::from(dmg.damage);
                totals.headshots += u64::from(dmg.headshots);
                totals.hits +=
                    u64::from(dmg.headshots) + u64::from(dmg.bodyshots) + u64::from(dmg.legshots);
            }
        }
    }

    let party_ids = assign_scoreboard_parties(d, my_team, mode);

    let mut players: Vec<ScoreboardPlayer> = d
        .players
        .iter()
        .filter_map(|p| {
            let s = p.stats.as_ref()?;
            let rounds = u64::from(s.rounds_played.max(1));
            let c = combat.get(p.subject.as_str());
            let hits = c.map_or(0, |c| c.hits);
            let hs = c.and_then(|c| (hits > 0).then(|| percent(c.headshots, hits)));
            let adr = c.map_or(0, |c| per_round(c.damage, rounds));
            let acs = per_round(u64::from(s.score), rounds);
            let ally = mode.is_ffa() || p.team_id == my_team;
            let party = party_ids.get(&(ally, p.party_id.as_str())).copied();
            let rank = u8::try_from(p.competitive_tier)
                .ok()
                .and_then(RankTier::from_tier);
            Some(ScoreboardPlayer {
                puuid: p.subject.clone(),
                riot_id: RiotId::new(&p.game_name, &p.tag_line),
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
    let score = if mode.is_ffa() {
        let top = players.iter().map(|p| p.kills).max().unwrap_or(0);
        [local.kills, top]
    } else {
        [ally_rounds, enemy_rounds]
    };

    Some(HistoryEntry {
        match_id: d.match_info.match_id.clone(),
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

fn assign_scoreboard_parties<'a>(
    d: &'a MatchDetailsResponse,
    my_team: &str,
    mode: Mode,
) -> HashMap<(bool, &'a str), u8> {
    if mode.is_ffa() {
        return HashMap::new();
    }
    let mut counts: HashMap<(bool, &str), usize> = HashMap::new();
    for p in &d.players {
        if p.stats.is_some() && !p.party_id.is_empty() {
            *counts
                .entry((p.team_id == my_team, p.party_id.as_str()))
                .or_default() += 1;
        }
    }
    let mut ids = HashMap::new();
    let mut next = 0u8;
    for ally in [true, false] {
        for p in &d.players {
            if p.stats.is_none() || p.party_id.is_empty() || (p.team_id == my_team) != ally {
                continue;
            }
            let key = (ally, p.party_id.as_str());
            if counts.get(&key).copied().unwrap_or(0) >= 2 && !ids.contains_key(&key) {
                ids.insert(key, next);
                next = next.wrapping_add(1);
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_full_scoreboard_with_parties_hs_and_adr() {
        let raw: MatchDetailsResponse = serde_json::from_str(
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

        let entry = build_entry(&raw, "me", &Catalog::default()).unwrap();
        assert_eq!(entry.map, "Ascent");
        assert_eq!(entry.mode, Mode::Competitive);
        assert_eq!(entry.outcome, Outcome::Win);
        assert_eq!(entry.score, [13, 7]);
        assert_eq!(entry.local_kda, [22, 12, 4]);
        assert_eq!(entry.local_acs, 250);
        assert_eq!(entry.local_hs, Some(25));
        assert_eq!(entry.local_rank, RankTier::from_tier(19));
        assert_eq!(entry.players[0].adr, 150);
        assert_eq!(entry.players[0].party, Some(0));
        assert_eq!(entry.players[1].party, Some(0));
        assert_eq!(entry.players[2].party, None);
    }
}
