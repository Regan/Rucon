//! Translate a session's raw roster and current directory state into display rows.
use super::LiveSession;
use crate::{dto::live::PlayerIdentity, services::names::NameStatus};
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
    pub(super) agent_id: String,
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
    pub(super) map_id: String,
    pub(super) score: Option<[u16; 2]>,
    pub(super) players: std::sync::Arc<[RawPlayer]>,
}

impl LiveSession {
    pub(super) fn is_hidden(&self, p: &RawPlayer) -> bool {
        p.identity.incognito
            && p.puuid.as_ref() != self.client.puuid()
            && !(self.party_valid_until > std::time::Instant::now()
                && self.party.members.contains(self.client.puuid())
                && self.party.members.contains(p.puuid.as_ref())
                && self
                    .presence_parties
                    .get(p.puuid.as_ref())
                    .is_none_or(|id| *id == self.party.id))
    }

    pub(super) fn build_match(&self) -> Match {
        let r = &self.roster;
        let catalog = self.catalog.read().unwrap().clone();
        let mut next_group = 0u8;
        let mut players = Vec::with_capacity(r.players.len());
        let teams: &[bool] = if r.mode.is_ffa() {
            &[true]
        } else {
            &[true, false]
        };

        for &ally in teams {
            self.append_team_players(&catalog, ally, &mut next_group, &mut players);
        }

        Match {
            phase: r.phase,
            mode: r.mode,
            map: catalog.map(&r.map_id),
            score: r.score,
            players: players.into(),
        }
    }

    fn append_team_players(
        &self,
        catalog: &crate::storage::Catalog,
        ally: bool,
        next_group: &mut u8,
        out: &mut Vec<Player>,
    ) {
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
            let (riot_id, name_unavailable) = if hidden {
                (None, false)
            } else {
                match self.names.status(&p.puuid) {
                    NameStatus::Pending => (None, false),
                    NameStatus::Unavailable => (None, true),
                    NameStatus::Resolved(id) => (Some(id), false),
                }
            };
            let (stats, ranks) = self.careers.snapshot(&p.puuid, r.mode);
            out.push(Player {
                puuid: p.puuid.to_string(),
                riot_id,
                account_level: p.identity.visible_level(),
                agent: catalog.agent(&p.agent_id),
                name_unavailable,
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
