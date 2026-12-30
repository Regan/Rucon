//! On-demand loader for the local player's recent match history and full
//! post-game scoreboards, with lazy MMR rank hydration for non-competitive games.

use crate::{
    config::RiotConfig,
    dto::{
        match_data::{MatchDetailsResponse, MatchHistoryResponse},
        mmr::RankSummary,
    },
    error::RiotError,
    services::{names::NameDirectory, ranks::RankDirectory},
    storage::Catalog,
    transport::{RiotClient, with_rate_limit_retry},
};
use ruvealer_core::{
    HistoryEntry, HistoryState, Mode, Outcome, RankTier, RiotId, ScoreboardPlayer, per_round,
    percent,
};
use std::{
    cmp::Reverse,
    collections::{HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex, RwLock, mpsc::Sender},
    thread,
    time::Duration,
};

enum Command {
    RefreshList,
    HydrateMatchRanks(String),
}

struct Shared {
    state: Mutex<HistoryState>,
    cache: Mutex<HashMap<String, HistoryEntry>>,
    catalog: Arc<RwLock<Catalog>>,
    commands: Mutex<(VecDeque<Command>, bool)>,
    ready: Condvar,
}

pub(crate) struct MatchHistoryService {
    shared: Arc<Shared>,
}

impl Drop for MatchHistoryService {
    fn drop(&mut self) {
        self.shared.commands.lock().unwrap().1 = true;
        self.shared.ready.notify_all();
    }
}

impl MatchHistoryService {
    pub(crate) fn new(
        client: Arc<RiotClient>,
        names: Arc<NameDirectory>,
        ranks: Arc<RankDirectory>,
        catalog: Arc<RwLock<Catalog>>,
        cfg: RiotConfig,
        wake: Sender<()>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(HistoryState::Idle),
            cache: Mutex::new(HashMap::new()),
            catalog,
            commands: Mutex::new((VecDeque::new(), false)),
            ready: Condvar::new(),
        });
        let worker_shared = shared.clone();
        thread::Builder::new()
            .name("riot-history".into())
            .spawn(move || worker(&client, &names, &ranks, &worker_shared, cfg, &wake))
            .expect("failed to start match history worker");
        Self { shared }
    }

    pub(crate) fn request(&self) {
        self.shared
            .commands
            .lock()
            .unwrap()
            .0
            .push_back(Command::RefreshList);
        self.shared.ready.notify_one();
    }

    pub(crate) fn request_match_ranks(&self, match_id: String) {
        self.shared
            .commands
            .lock()
            .unwrap()
            .0
            .push_back(Command::HydrateMatchRanks(match_id));
        self.shared.ready.notify_one();
    }

    pub(crate) fn state(&self) -> HistoryState {
        self.shared.state.lock().unwrap().clone()
    }
}

fn worker(
    client: &RiotClient,
    names: &NameDirectory,
    ranks: &RankDirectory,
    shared: &Shared,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
    loop {
        let cmd = {
            let mut guard = shared.commands.lock().unwrap();
            loop {
                if let Some(cmd) = guard.0.pop_front() {
                    break cmd;
                }
                if guard.1 {
                    return;
                }
                guard = shared.ready.wait(guard).unwrap();
            }
        };
        match cmd {
            Command::RefreshList => fetch_all(client, names, ranks, shared, cfg, wake),
            Command::HydrateMatchRanks(match_id) => {
                hydrate_match_ranks(
                    client,
                    ranks,
                    shared,
                    &match_id,
                    cfg.history_rank_workers,
                    wake,
                );
            }
        }
    }
}

fn fetch_all(
    client: &RiotClient,
    names: &NameDirectory,
    ranks: &RankDirectory,
    shared: &Shared,
    cfg: RiotConfig,
    wake: &Sender<()>,
) {
    let existing = shared.state.lock().unwrap().entries().to_vec();
    *shared.state.lock().unwrap() = HistoryState::Loading(existing);
    let _ = wake.send(());

    // Fetch the local player's current competitive rank & RR once so match cards show both.
    let local_summary = ranks.get_or_fetch(client, &client.puuid);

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

    let catalog = shared.catalog.read().unwrap().clone();
    let mut entries = Vec::with_capacity(ids.len());

    for id in ids {
        if shared.commands.lock().unwrap().1 {
            return;
        }
        if let Some(mut cached) = shared.cache.lock().unwrap().get(&id).cloned() {
            apply_cached_ranks(ranks, &mut cached, local_summary);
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
                    apply_cached_ranks(ranks, &mut entry, local_summary);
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

/// Fills missing ranks and current RR concurrently across scoped worker threads
/// when the user opens a match's scoreboard.
fn hydrate_match_ranks(
    client: &RiotClient,
    ranks: &RankDirectory,
    shared: &Shared,
    match_id: &str,
    workers: usize,
    wake: &Sender<()>,
) {
    let missing_puuids: VecDeque<String> = {
        let cache = shared.cache.lock().unwrap();
        let Some(entry) = cache.get(match_id) else {
            return;
        };
        entry
            .players
            .iter()
            .filter(|p| {
                p.rank.is_none() || (p.rr.is_none() && p.rank.is_some_and(RankTier::is_ranked))
            })
            .map(|p| p.puuid.clone())
            .collect()
    };
    if missing_puuids.is_empty() {
        return;
    }

    let worker_count = workers.max(1).min(missing_puuids.len());
    let pending = Mutex::new(missing_puuids);
    thread::scope(|scope| {
        for _ in 0..worker_count {
            scope.spawn(|| {
                loop {
                    if shared.commands.lock().unwrap().1 {
                        return;
                    }
                    let Some(puuid) = pending.lock().unwrap().pop_front() else {
                        return;
                    };
                    let Some(summary) = ranks.get_or_fetch(client, &puuid) else {
                        continue;
                    };
                    if let Some(cached) = shared.cache.lock().unwrap().get_mut(match_id) {
                        set_player_rank(cached, &puuid, summary);
                    }
                    {
                        let mut state = shared.state.lock().unwrap();
                        let list = match &mut *state {
                            HistoryState::Loading(v) | HistoryState::Ready(v) => Some(v),
                            _ => None,
                        };
                        if let Some(v) = list
                            && let Some(entry) = v.iter_mut().find(|e| e.match_id == match_id)
                        {
                            set_player_rank(entry, &puuid, summary);
                        }
                    }
                    let _ = wake.send(());
                }
            });
        }
    });
}

fn apply_rank_summary(rank: &mut Option<RankTier>, rr: &mut Option<u16>, summary: RankSummary) {
    if let Some(current) = summary.rank
        && (rank.is_none() || current.is_ranked())
    {
        *rank = Some(current);
    }
    if rank.is_some_and(RankTier::is_ranked) && summary.rr.is_some() {
        *rr = summary.rr;
    }
}

fn set_player_rank(entry: &mut HistoryEntry, puuid: &str, summary: RankSummary) {
    for p in &mut entry.players {
        if p.puuid == puuid {
            apply_rank_summary(&mut p.rank, &mut p.rr, summary);
            if p.local {
                apply_rank_summary(&mut entry.local_rank, &mut entry.local_rr, summary);
            }
        }
    }
}

fn apply_cached_ranks(
    ranks: &RankDirectory,
    entry: &mut HistoryEntry,
    local_summary: Option<RankSummary>,
) {
    if let Some(summary) = local_summary {
        apply_rank_summary(&mut entry.local_rank, &mut entry.local_rr, summary);
    }
    for p in &mut entry.players {
        let summary = if p.local {
            local_summary
        } else {
            ranks.get(&p.puuid)
        };
        if let Some(summary) = summary {
            apply_rank_summary(&mut p.rank, &mut p.rr, summary);
        }
    }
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

fn saturating_u16(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

fn build_entry(
    d: &MatchDetailsResponse,
    local_puuid: &str,
    catalog: &Catalog,
) -> Option<HistoryEntry> {
    let mode = Mode::from_queue(&d.match_info.queue_id);
    let me = d.players.iter().find(|p| p.subject == local_puuid)?;
    let my_team = me.team_id.as_str();

    let combat = d.combat_totals();
    let party_ids = assign_scoreboard_parties(d, my_team, mode);

    let mut players: Vec<ScoreboardPlayer> = d
        .players
        .iter()
        .filter_map(|p| {
            let s = p.stats.as_ref()?;
            let rounds = u64::from(s.rounds_played.max(1));
            let c = combat.get(p.subject.as_str()).copied().unwrap_or_default();
            let hits = c.hits();
            let hs = (hits > 0).then(|| percent(c.headshots, hits));
            let adr = per_round(c.damage, rounds);
            let acs = per_round(u64::from(s.score), rounds);
            let ally = mode.is_ffa() || p.team_id == my_team;
            let party = party_ids.get(&(ally, p.party_id.as_str())).copied();
            // Riot only populates `competitiveTier` in Competitive matches; in Swiftplay/Unrated/DM
            // it sends 0 for everyone, so leave 0 as `None` to be hydrated from MMR instead.
            let raw_tier = u8::try_from(p.competitive_tier).ok();
            let rank = if mode == Mode::Competitive {
                raw_tier.and_then(RankTier::from_tier)
            } else {
                raw_tier.and_then(|t| RankTier::from_ranked(t, false))
            };
            Some(ScoreboardPlayer {
                puuid: p.subject.clone(),
                riot_id: RiotId::new(&p.game_name, &p.tag_line),
                agent: catalog.agent(&p.character_id),
                local: p.subject == local_puuid,
                teammate: ally,
                party,
                rank,
                rr: None,
                kills: saturating_u16(s.kills),
                deaths: saturating_u16(s.deaths),
                assists: saturating_u16(s.assists),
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

    let ally_rounds = saturating_u16(
        teams
            .iter()
            .find(|t| t.team_id == my_team)
            .map_or(0, |t| t.rounds_won),
    );
    let enemy_rounds = saturating_u16(
        teams
            .iter()
            .filter(|t| t.team_id != my_team)
            .map(|t| t.rounds_won)
            .max()
            .unwrap_or(0),
    );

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
        local_rr: None,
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

    #[test]
    fn non_competitive_zero_tiers_stay_none_for_mmr_hydration() {
        let raw: MatchDetailsResponse = serde_json::from_str(
            r#"{
                "matchInfo": {"matchId": "m-2", "mapId": "/Game/Maps/Bind/Bind", "queueID": "swiftplay"},
                "players": [
                    {"subject":"me","gameName":"Ace","tagLine":"001","teamId":"Blue","competitiveTier":0,"stats":{"score":1500,"roundsPlayed":6,"kills":8,"deaths":4,"assists":2}}
                ],
                "teams": [{"teamId":"Blue","won":true,"roundsWon":5}]
            }"#,
        )
        .unwrap();
        let entry = build_entry(&raw, "me", &Catalog::default()).unwrap();
        assert_eq!(entry.local_rank, None);
        assert_eq!(entry.players[0].rank, None);
    }

    #[test]
    fn rank_summary_hydrates_rank_and_current_rr_without_clobbering_historical_comp_rank() {
        let mut rank = None;
        let mut rr = None;
        apply_rank_summary(
            &mut rank,
            &mut rr,
            RankSummary {
                rank: RankTier::from_tier(18),
                rr: Some(64),
                peak: None,
            },
        );
        assert_eq!(rank, RankTier::from_tier(18));
        assert_eq!(rr, Some(64));

        // Current Unrated does not overwrite a known historical Competitive rank.
        let mut comp_rank = RankTier::from_tier(13);
        let mut comp_rr = None;
        apply_rank_summary(
            &mut comp_rank,
            &mut comp_rr,
            RankSummary {
                rank: Some(RankTier::UNRATED),
                rr: None,
                peak: None,
            },
        );
        assert_eq!(comp_rank, RankTier::from_tier(13));
        assert_eq!(comp_rr, None);
    }
}
