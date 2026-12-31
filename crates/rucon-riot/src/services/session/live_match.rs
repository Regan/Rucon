//! Cached core-game state and `glz` pregame / live match fetchers.

use super::{
    LiveSession,
    roster::{RawPlayer, Roster},
};
use crate::{
    dto::presence::Presence,
    error::{Result, RiotError},
    services::queue_rank_tier,
};
use rucon_core::{Mode, Phase};
use std::time::Instant;

fn is_observer_team(team_id: &str) -> bool {
    team_id.eq_ignore_ascii_case("Neutral") || team_id.eq_ignore_ascii_case("Observer")
}

pub(super) struct CoreCache {
    fetched_at: Option<Instant>,
    queue_id: String,
    last_score: Option<[u16; 2]>,
    roster: Roster,
}

impl CoreCache {
    pub(super) fn require_id_check(&mut self) {
        self.fetched_at = None;
    }

    /// Returns true while local presence still describes this same live match.
    fn matches_map_and_queue(&self, p: &Presence) -> bool {
        if !p.map.is_empty() && !p.map.eq_ignore_ascii_case(&self.roster.map_id) {
            return false;
        }
        if !p.queue.is_empty()
            && !self.queue_id.is_empty()
            && !p.queue.eq_ignore_ascii_case(&self.queue_id)
        {
            return false;
        }
        true
    }

    fn matches_presence(&self, p: &Presence) -> bool {
        self.matches_map_and_queue(p)
            && !matches!((self.last_score, p.score), (Some([a,b]), Some([x,y])) if x < a || y < b)
    }
}

impl LiveSession {
    pub(super) fn fetch_pregame(&mut self, fallback_queue: &str) -> Result<Option<Roster>> {
        let id = match self.pregame_id.clone() {
            Some(id) => id,
            None => match self.client.pregame_match_id(self.client.puuid()) {
                Ok(r) => r.match_id,
                Err(RiotError::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            },
        };
        let game = match self.client.pregame_match(&id) {
            Ok(g) => g,
            Err(RiotError::NotFound) => {
                self.pregame_id = None;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        self.pregame_id = Some(id.clone());
        self.core = None;

        let mode = if game.provisioning_flow.eq_ignore_ascii_case("CustomGame") {
            Mode::Custom
        } else {
            let queue = if game.queue_id.is_empty() {
                fallback_queue
            } else {
                &game.queue_id
            };
            Mode::from_queue(queue)
        };
        let players: Vec<_> = game
            .ally_team
            .map(|t| t.players)
            .unwrap_or_default()
            .into_iter()
            .map(|p| RawPlayer {
                agent_id: p.character_id,
                locked: p.character_selection_state.eq_ignore_ascii_case("locked"),
                identity: p.player_identity.unwrap_or_default(),
                tier: queue_rank_tier(mode, p.competitive_tier),
                teammate: true,
                puuid: p.subject.into(),
            })
            .collect();
        Ok(Some(Roster {
            match_id: id,
            phase: Phase::Select,
            mode,
            map_id: game.map_id,
            score: None,
            players: players.into(),
        }))
    }

    pub(super) fn fetch_live(&mut self, presence: Option<&Presence>) -> Result<Option<Roster>> {
        self.pregame_id = None;
        let score = presence.and_then(|p| p.score);
        let mut identity_expired = false;
        if let Some(cache) = &mut self.core {
            let fresh = match presence {
                Some(_) => cache
                    .fetched_at
                    .is_some_and(|at| at.elapsed() < self.cfg.identity_refresh),
                None => cache
                    .fetched_at
                    .is_some_and(|at| at.elapsed() < self.cfg.core_fallback_refresh),
            };
            identity_expired = !fresh;
            let keep = fresh && presence.is_none_or(|p| cache.matches_presence(p));
            if keep {
                cache.last_score = score.or(cache.last_score);
                return Ok(Some(Roster {
                    score,
                    ..cache.roster.clone()
                }));
            }
        }

        let id = match self.client.core_match_id(self.client.puuid()) {
            Ok(r) => r.match_id,
            Err(RiotError::NotFound) => {
                self.core = None;
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        // Score corrections and missed transitions both require an ID check.
        // For FFA (Deathmatch) and Custom games, also refresh the roster on `identity_refresh`
        // so late-joining backfill players and mid-match roster updates appear.
        if let Some(cache) = &mut self.core
            && cache.roster.match_id == id
            && !(identity_expired
                && (cache.roster.mode.is_ffa() || cache.roster.mode == Mode::Custom))
        {
            cache.fetched_at = Some(Instant::now());
            if presence.is_some_and(|p| !cache.matches_map_and_queue(p)) {
                // An old presence can overlap a new game or vice versa.
                return Ok(Some(self.roster.clone()));
            }
            cache.last_score = score.or(cache.last_score);
            return Ok(Some(Roster {
                score,
                ..cache.roster.clone()
            }));
        }
        self.core = None;
        let game = match self.client.core_match(&id) {
            Ok(g) => g,
            Err(RiotError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };

        let is_custom = game.provisioning_flow.eq_ignore_ascii_case("CustomGame");
        let (mode, effective_queue) = if is_custom {
            // Custom games carry whatever stale `queueId` the party last used in presence;
            // leave `queue_id` empty so `CoreCache::matches_map_and_queue` compares only the map.
            (Mode::Custom, String::new())
        } else {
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
            (Mode::from_queue(&effective_queue), effective_queue)
        };

        let me = self.client.puuid();
        let my_team = game
            .players
            .iter()
            .find(|p| p.subject == me && !p.is_coach && !is_observer_team(&p.team_id))
            .map(|p| p.team_id.clone())
            .unwrap_or_else(|| "Blue".into());
        let players = game
            .players
            .into_iter()
            .filter(|p| !p.is_coach && !is_observer_team(&p.team_id))
            .map(|p| RawPlayer {
                agent_id: p.character_id,
                // FFA modes (Deathmatch) place everyone into one unified lobby.
                teammate: mode.is_ffa() || p.team_id == my_team,
                locked: true,
                identity: p.player_identity.unwrap_or_default(),
                tier: None,
                puuid: p.subject.into(),
            })
            .collect();

        let roster = Roster {
            match_id: id,
            phase: Phase::Live,
            mode,
            map_id: game.map_id,
            score: None,
            players,
        };
        let mut cache = CoreCache {
            fetched_at: Some(Instant::now()),
            queue_id: effective_queue,
            last_score: score,
            roster: roster.clone(),
        };
        if presence.is_some_and(|p| !cache.matches_map_and_queue(p)) {
            cache.last_score = None;
        }
        let score = cache.last_score;
        self.core = Some(cache);
        Ok(Some(Roster { score, ..roster }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_cache_invalidates_only_when_match_changes() {
        let cache = CoreCache {
            fetched_at: Some(Instant::now()),
            queue_id: "competitive".into(),
            last_score: Some([4, 2]),
            roster: Roster {
                map_id: "/Game/Maps/Ascent/Ascent".into(),
                ..Default::default()
            },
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
