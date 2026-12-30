use crate::{Match, Mode, Phase, Player, Profiles, TEAM_SIZE};

/// The game log is authoritative about the phase whenever it is available.
#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub struct MatchState {
    pub phase: Phase,
    pub mode: Mode,
    pub completed: u16,
    pub map: &'static str,
}

#[derive(Default)]
pub struct Snapshot {
    pub mode: Mode,
    pub live: bool,
    pub score: Option<[u16; 2]>,
    pub players: Vec<Player>,
}

impl MatchState {
    pub fn resolve(log: Option<&Self>, snapshot: Option<&Snapshot>) -> Self {
        let mut state = match (log, snapshot) {
            (Some(log), _) => *log,
            (None, Some(s)) if !s.players.is_empty() => Self {
                phase: if s.live { Phase::Live } else { Phase::Select },
                ..Self::default()
            },
            _ => Self::default(),
        };
        if let Some(s) = snapshot
            && s.mode != Mode::Unknown
        {
            state.mode = s.mode;
        }
        state
    }

    pub fn into_match(self, snapshot: Option<&Snapshot>, profiles: &Profiles) -> Match {
        let mut game = Match {
            phase: self.phase,
            mode: self.mode,
            completed: self.completed,
            map: self.map.into(),
            ..Match::default()
        };
        if let Some(snapshot) = snapshot
            && self.phase != Phase::Waiting
        {
            let live = self.phase == Phase::Live && snapshot.live;
            if live {
                game.score = snapshot.score;
            }
            game.players = snapshot.visible_players(live, profiles);
        }
        game
    }
}

impl Snapshot {
    fn visible_players(&self, live: bool, profiles: &Profiles) -> Vec<Player> {
        let mut counts = [0; 2];
        self.players
            .iter()
            .filter(|p| live || p.teammate)
            .filter_map(|p| {
                let count = &mut counts[p.teammate as usize];
                if *count >= TEAM_SIZE {
                    return None;
                }
                *count += 1;
                let mut player = p.clone();
                if !live {
                    player.kda = None;
                }
                player.career.clear();
                // Never infer an identity from an agent, a partial name, or prior matches.
                if let Some((name, tag)) = p
                    .name
                    .rsplit_once('#')
                    .filter(|(name, tag)| !name.trim().is_empty() && !tag.trim().is_empty())
                {
                    player.name = format!("{}#{}", name.trim(), tag.trim());
                    player.career = profiles.for_player(&player.name).to_vec();
                    player.rank = player
                        .rank
                        .or_else(|| player.career.first().and_then(|c| c.rank));
                } else {
                    player.name.clear();
                    player.rank = None;
                }
                Some(player)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Career, Profile};

    #[test]
    fn only_a_live_log_and_live_snapshot_together_allow_opponents_when_log_exists() {
        let mut snap = Snapshot {
            live: true,
            score: Some([1, 2]),
            players: vec![
                Player {
                    name: "A #123".into(),
                    teammate: true,
                    kda: Some([4, 1, 0]),
                    ..Default::default()
                },
                Player {
                    name: "Jett".into(),
                    teammate: true,
                    rank: Some(22),
                    ..Default::default()
                },
                Player {
                    name: "B#456".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let profiles = Profiles::from_records([(
            "A#123".into(),
            Profile::Summary {
                opted_in: true,
                career: Career {
                    games: 5,
                    rank: Some(21),
                    ..Default::default()
                },
            },
        )]);
        let build = |phase, snapshot: &Snapshot| {
            let state = MatchState {
                phase,
                ..Default::default()
            };
            MatchState::resolve(Some(&state), Some(snapshot)).into_match(Some(snapshot), &profiles)
        };
        assert!(build(Phase::Waiting, &snap).players.is_empty());
        let team = build(Phase::Select, &snap);
        assert_eq!(team.score, None);
        assert_eq!(team.players.len(), 2);
        assert_eq!(team.players[0].rank, Some(21));
        assert_eq!(team.players[0].kda, None);
        assert!(team.players[1].name.is_empty() && team.players[1].rank.is_none());
        let both = build(Phase::Live, &snap);
        assert_eq!(both.players.len(), 3);
        assert!(both.players[2].career.is_empty());
        assert_eq!(both.score, snap.score);
        snap.live = false;
        let incomplete = build(Phase::Live, &snap);
        assert_eq!(incomplete.players.len(), 2);
        assert_eq!(incomplete.score, None);
    }

    #[test]
    fn roster_is_capped_per_team() {
        let snap = Snapshot {
            live: true,
            players: (0..16)
                .map(|i| Player {
                    teammate: i < 10,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let game =
            MatchState::resolve(None, Some(&snap)).into_match(Some(&snap), &Profiles::default());
        assert_eq!(game.team(true).count(), TEAM_SIZE);
        assert_eq!(game.team(false).count(), TEAM_SIZE);
    }
}
