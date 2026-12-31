//! Translate a session's raw roster and current directory state into display rows.
use super::LiveSession;
use crate::dto::live::PlayerIdentity;
use rucon_core::{Match, Mode, Phase, Player, RankTier, assign_parties};
use std::{collections::HashSet, sync::OnceLock};

#[derive(Default)]
pub(super) struct PartyMembership {
    pub(super) id: String,
    pub(super) members: HashSet<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct RawPlayer {
    pub(super) puuid: std::sync::Arc<str>,
    pub(super) agent: String,
    pub(super) teammate: bool,
    pub(super) locked: bool,
    pub(super) identity: PlayerIdentity,
    pub(super) tier: Option<RankTier>,
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Roster {
    pub(super) match_id: String,
    pub(super) phase: Phase,
    pub(super) mode: Mode,
    pub(super) map: String,
    pub(super) score: Option<[u16; 2]>,
    pub(super) players: std::sync::Arc<[RawPlayer]>,
}

impl LiveSession {
    pub(super) fn is_hidden(&self, p: &RawPlayer) -> bool {
        p.identity.incognito
            && p.puuid.as_ref() != self.client.puuid()
            && !self.party.members.contains(p.puuid.as_ref())
    }

    pub(super) fn build_match(&self) -> Match {
        let r = &self.roster;
        let mut next_group = 0u8;
        let mut players = Vec::with_capacity(r.players.len());
        let teams: &[bool] = if r.mode.is_ffa() {
            &[true]
        } else {
            &[true, false]
        };

        for &ally in teams {
            self.append_team_players(ally, &mut next_group, &mut players);
        }

        Match {
            phase: r.phase,
            mode: r.mode,
            map: r.map.clone(),
            score: r.score,
            players,
        }
    }

    fn append_team_players(&self, ally: bool, next_group: &mut u8, out: &mut Vec<Player>) {
        let r = &self.roster;
        let team_raw: Vec<_> = r
            .players
            .iter()
            .filter(|p| r.mode.is_ffa() || p.teammate == ally)
            .collect();
        let puuids: Vec<_> = team_raw.iter().map(|p| p.puuid.as_ref()).collect();
        let (order, groups) = if r.mode.is_ffa() {
            let mut order: Vec<usize> = (0..team_raw.len()).collect();
            order.sort_by_key(|&i| team_raw[i].puuid.as_ref() != self.client.puuid());
            (order, vec![None; team_raw.len()])
        } else {
            let history_pairs = self.careers.shared_party_pairs(&puuids);
            let local_party = if ally {
                &self.party.members
            } else {
                static EMPTY: OnceLock<HashSet<String>> = OnceLock::new();
                EMPTY.get_or_init(HashSet::new)
            };
            assign_parties(
                &puuids,
                self.client.puuid(),
                local_party,
                &self.presence_parties,
                &history_pairs,
                next_group,
            )
        };

        for idx in order {
            let p = team_raw[idx];
            let local = p.puuid.as_ref() == self.client.puuid();
            let hidden = self.is_hidden(p);
            let (stats, ranks) = self.careers.get(&p.puuid, r.mode, &r.match_id);
            out.push(Player {
                puuid: p.puuid.to_string(),
                riot_id: if hidden {
                    None
                } else {
                    self.names.get(&p.puuid)
                },
                account_level: p.identity.visible_level(),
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
}
