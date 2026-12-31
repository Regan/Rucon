//! Cached core-game state and `glz` pregame / live match fetchers.

use super::{
    LiveSession,
    roster::{RawPlayer, Roster},
};
use crate::{
    dto::{
        live::{CoreGameMatch, MatchRef, PregameMatch},
        presence::Presence,
    },
    error::{Result, RiotError},
    transport::is_safe_path_segment,
};
use rucon_core::{Mode, Phase, RankTier};
use std::time::Instant;

pub(super) struct CoreCache {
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

impl LiveSession {
    pub(super) fn fetch_pregame(&mut self, fallback_queue: &str) -> Result<Option<Roster>> {
        let id = match self.pregame_id.clone() {
            Some(id) => id,
            None => match self
                .client
                .glz::<MatchRef>(&format!("/pregame/v1/players/{}", self.client.puuid))
            {
                Ok(r) if is_safe_path_segment(&r.match_id) => r.match_id,
                Ok(_) | Err(RiotError::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            },
        };
        if !is_safe_path_segment(&id) {
            self.pregame_id = None;
            return Ok(None);
        }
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
        let players: Vec<_> = game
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
                identity: p.player_identity.unwrap_or_default(),
                tier: u8::try_from(p.competitive_tier)
                    .ok()
                    .and_then(RankTier::from_tier),
                teammate: true,
                puuid: p.subject.into(),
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
            players: players.into(),
        }))
    }

    pub(super) fn fetch_live(&mut self, presence: Option<&Presence>) -> Result<Option<Roster>> {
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
            Ok(r) if is_safe_path_segment(&r.match_id) => r.match_id,
            Ok(_) | Err(RiotError::NotFound) => return Ok(None),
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
                identity: p.player_identity.unwrap_or_default(),
                tier: None,
                puuid: p.subject.into(),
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
