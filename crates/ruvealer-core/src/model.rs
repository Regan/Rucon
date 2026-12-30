pub const TEAM_SIZE: usize = 5;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Waiting,
    Select,
    Live,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    #[default]
    Unknown,
    Competitive,
    Swiftplay,
    Unrated,
    SpikeRush,
    TeamDeathmatch,
    Deathmatch,
    Premier,
    Legacy,
}

impl Mode {
    pub const QUEUES: [Mode; 7] = [
        Self::Competitive,
        Self::Swiftplay,
        Self::Unrated,
        Self::SpikeRush,
        Self::TeamDeathmatch,
        Self::Deathmatch,
        Self::Premier,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Competitive => "Competitive",
            Self::Swiftplay => "Swiftplay",
            Self::Unrated => "Unrated",
            Self::SpikeRush => "Spike Rush",
            Self::TeamDeathmatch => "Team DM",
            Self::Deathmatch => "Deathmatch",
            Self::Premier => "Premier",
            Self::Unknown => "Select mode",
            Self::Legacy => "Legacy",
        }
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Career {
    pub mode: Mode,
    pub rank: Option<u8>,
    pub kd: f32,
    pub win: u8,
    pub acs: u16,
    pub hs: u8,
    pub games: u16,
    pub peak: Option<u8>,
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Player {
    pub name: String,
    pub agent: String,
    pub local: bool,
    pub teammate: bool,
    pub locked: bool,
    pub rank: Option<u8>,
    pub kda: Option<[u16; 3]>,
    pub career: Vec<Career>,
}

#[derive(PartialEq, Default, Debug)]
pub struct Match {
    pub mode: Mode,
    pub phase: Phase,
    pub completed: u16,
    pub map: String,
    pub score: Option<[u16; 2]>,
    pub players: Vec<Player>,
}

impl Player {
    pub fn career_for(&self, mode: Mode) -> Option<&Career> {
        self.career.iter().find(|entry| entry.mode == mode)
    }
}

impl Match {
    pub fn team(&self, teammate: bool) -> impl Iterator<Item = &Player> + Clone {
        self.players.iter().filter(move |p| p.teammate == teammate)
    }

    /// Missing scoreboards are different from reported zeroes.
    pub fn team_totals(&self, teammate: bool) -> Option<[u32; 3]> {
        self.team(teammate)
            .filter_map(|p| p.kda)
            .map(|stats| stats.map(u32::from))
            .reduce(|a, b| std::array::from_fn(|i| a[i] + b[i]))
    }

    pub fn available_modes(&self) -> impl Iterator<Item = Mode> {
        let legacy = self
            .players
            .iter()
            .any(|p| p.career_for(Mode::Legacy).is_some());
        Mode::QUEUES
            .into_iter()
            .chain(legacy.then_some(Mode::Legacy))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoreboard_ignores_missing_players_and_separates_teams() {
        let mut game = Match::default();
        assert_eq!(game.team_totals(true), None);
        for (teammate, kda) in [
            (true, Some([3, 0, 2])),
            (false, Some([0, 0, 0])),
            (true, None),
            (true, Some([1, 1, 4])),
        ] {
            game.players.push(Player {
                teammate,
                kda,
                ..Default::default()
            });
        }
        assert_eq!(game.team_totals(true), Some([4, 1, 6]));
        assert_eq!(game.team_totals(false), Some([0, 0, 0]));
    }
}
