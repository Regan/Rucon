//! Pure Anti-Corruption Layer translators converting Riot `/match-details` DTOs
//! into `rucon_core::HistoryEntry` post-game scoreboards.

use crate::{
    dto::{
        match_data::{MatchDetailTeam, MatchDetailsResponse},
        mmr::RankSummary,
    },
    services::queue_rank_tier,
    storage::Catalog,
};
use rucon_core::{
    HistoryEntry, Mode, Outcome, RankTier, RiotId, ScoreboardPlayer, per_round, percent,
};
use std::{cmp::Reverse, collections::HashMap};

pub(super) fn rank_summary_would_change(
    mut rank: Option<RankTier>,
    mut rr: Option<u16>,
    summary: RankSummary,
    mode: Mode,
) -> bool {
    apply_rank_summary(&mut rank, &mut rr, summary, mode)
}

pub(super) fn apply_rank_summary(
    rank: &mut Option<RankTier>,
    rr: &mut Option<u16>,
    summary: RankSummary,
    mode: Mode,
) -> bool {
    let before = (*rank, *rr);
    if let Some(current) = summary.rank
        && (mode != Mode::Competitive
            || rank.is_none()
            || (*rank == Some(RankTier::UNRATED) && current.is_ranked()))
    {
        *rank = Some(current);
    }
    *rr = if *rank == summary.rank && rank.is_some_and(RankTier::is_ranked) {
        summary.rr
    } else {
        None
    };
    (*rank, *rr) != before
}

pub(super) fn set_player_rank(entry: &mut HistoryEntry, puuid: &str, summary: RankSummary) {
    for p in &mut entry.players {
        if p.puuid == puuid {
            apply_rank_summary(&mut p.rank, &mut p.rr, summary, entry.mode);
            if p.local {
                apply_rank_summary(
                    &mut entry.local_rank,
                    &mut entry.local_rr,
                    summary,
                    entry.mode,
                );
            }
        }
    }
}

fn saturating_u16(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

pub(super) fn build_entry(
    d: &MatchDetailsResponse,
    local_puuid: &str,
    catalog: &Catalog,
) -> Option<HistoryEntry> {
    let mode = Mode::from_queue(&d.match_info.queue_id);
    let me = d.players.iter().find(|p| p.subject == local_puuid)?;
    let my_team = me.team_id.as_str();

    let party_ids = assign_scoreboard_parties(d, my_team, mode);

    let mut players: Vec<ScoreboardPlayer> = d
        .players
        .iter()
        .filter_map(|p| {
            let s = p.stats.as_ref()?;
            let rounds = u64::from(s.rounds_played.max(1));
            let c = d.combat_totals(&p.subject);
            let hits = c.hits();
            let hs = (hits > 0).then(|| percent(c.headshots, hits));
            let adr = per_round(c.damage, rounds);
            let acs = per_round(u64::from(s.score), rounds);
            let ally = mode.is_ffa() || p.team_id == my_team;
            let party = party_ids.get(&(ally, p.party_id.as_str())).copied();
            // Riot only populates `competitiveTier` in Competitive matches; in Swiftplay/Unrated/DM
            // it sends 0 for everyone, so leave 0 as `None` to be hydrated from MMR instead.
            let rank = queue_rank_tier(mode, p.competitive_tier);
            Some(ScoreboardPlayer {
                puuid: p.subject.clone(),
                riot_id: RiotId::new(&p.game_name, &p.tag_line),
                account_level: crate::dto::visible_account_level(
                    p.account_level,
                    p.hide_account_level,
                ),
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

    let team_score = |t: &MatchDetailTeam| {
        if mode == Mode::TeamDeathmatch {
            t.num_points.unwrap_or(t.rounds_won)
        } else {
            t.num_points.filter(|&p| p > 0).unwrap_or(t.rounds_won)
        }
    };
    let ally_rounds = saturating_u16(
        teams
            .iter()
            .find(|t| t.team_id == my_team)
            .map_or(0, team_score),
    );
    let enemy_rounds = saturating_u16(
        teams
            .iter()
            .filter(|t| t.team_id != my_team)
            .map(team_score)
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
        local_rr_change: None,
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
    fn team_deathmatch_uses_num_points_instead_of_single_round_win_flag() {
        let raw: MatchDetailsResponse = serde_json::from_str(
            r#"{
                "matchInfo": {"matchId": "tdm-1", "mapId": "/Game/Maps/HURM/HURM_Alley/HURM_Alley", "queueID": "hurm"},
                "players": [
                    {"subject":"me","gameName":"Ace","tagLine":"001","teamId":"Blue","stats":{"score":2400,"roundsPlayed":1,"kills":24,"deaths":11,"assists":4}},
                    {"subject":"foe","gameName":"Foe","tagLine":"002","teamId":"Red","stats":{"score":1800,"roundsPlayed":1,"kills":18,"deaths":15,"assists":2}}
                ],
                "teams": [
                    {"teamId":"Blue","won":true,"roundsWon":1,"numPoints":100},
                    {"teamId":"Red","won":false,"roundsWon":0,"numPoints":87}
                ]
            }"#,
        )
        .unwrap();
        let entry = build_entry(&raw, "me", &Catalog::default()).unwrap();
        assert_eq!(entry.mode, Mode::TeamDeathmatch);
        assert_eq!(entry.outcome, Outcome::Win);
        assert_eq!(entry.score, [100, 87]);

        // Zero-point TDM forfeit win still reports 0-0 rather than falling back to roundsWon (1-0).
        let forfeit: MatchDetailsResponse = serde_json::from_str(
            r#"{
                "matchInfo": {"matchId": "tdm-2", "mapId": "/Game/Maps/HURM/HURM_Alley/HURM_Alley", "queueID": "hurm"},
                "players": [
                    {"subject":"me","gameName":"Ace","tagLine":"001","teamId":"Blue","characterId":null,"stats":{"score":0,"roundsPlayed":1,"kills":0,"deaths":0,"assists":0}}
                ],
                "teams": [
                    {"teamId":"Blue","won":true,"roundsWon":1,"numPoints":0},
                    {"teamId":"Red","won":false,"roundsWon":0,"numPoints":0}
                ]
            }"#,
        )
        .unwrap();
        let forfeit_entry = build_entry(&forfeit, "me", &Catalog::default()).unwrap();
        assert_eq!(forfeit_entry.score, [0, 0]);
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
            Mode::Competitive,
        );
        assert_eq!(rank, RankTier::from_tier(18));
        assert_eq!(rr, Some(64));
        apply_rank_summary(
            &mut rank,
            &mut rr,
            RankSummary {
                rank: RankTier::from_tier(19),
                rr: Some(2),
                peak: None,
            },
            Mode::Swiftplay,
        );
        assert_eq!((rank, rr), (RankTier::from_tier(19), Some(2)));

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
            Mode::Competitive,
        );
        assert_eq!(comp_rank, RankTier::from_tier(13));
        assert_eq!(comp_rr, None);

        // Current rank must not overwrite a historical ranked tier recorded in a Competitive match.
        apply_rank_summary(
            &mut comp_rank,
            &mut comp_rr,
            RankSummary {
                rank: RankTier::from_tier(15),
                rr: Some(42),
                peak: None,
            },
            Mode::Competitive,
        );
        assert_eq!(comp_rank, RankTier::from_tier(13));
        assert_eq!(comp_rr, None);
    }
}
