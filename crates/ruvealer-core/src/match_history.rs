use crate::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Outcome {
    #[default]
    Draw,
    Win,
    Loss,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ScoreboardPlayer {
    pub puuid: String,
    pub name: String,
    pub agent: String,
    pub local: bool,
    pub teammate: bool,
    /// Shared party color index for players who queued together (parties of 2+).
    pub party: Option<u8>,
    pub rank: Option<u8>,
    pub kills: u16,
    pub deaths: u16,
    pub assists: u16,
    pub acs: u16,
    pub hs: u8,
    pub adr: u16,
}

impl ScoreboardPlayer {
    pub fn riot_id(&self) -> Option<(&str, &str)> {
        self.name
            .rsplit_once('#')
            .filter(|(name, tag)| !name.trim().is_empty() && !tag.trim().is_empty())
    }

    pub fn tracker_url(&self) -> Option<String> {
        let (name, tag) = self.riot_id()?;
        Some(crate::model::tracker_profile_url(name, tag))
    }

    pub fn kd(&self) -> f32 {
        f32::from(self.kills) / f32::from(self.deaths.max(1))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HistoryEntry {
    pub match_id: String,
    pub map: String,
    pub mode: Mode,
    pub started_ms: u64,
    pub outcome: Outcome,
    /// Final round score as [your team, opponents].
    pub score: [u16; 2],
    pub local_agent: String,
    pub local_kda: [u16; 3],
    pub local_acs: u16,
    pub local_hs: u8,
    pub local_rank: Option<u8>,
    pub players: Vec<ScoreboardPlayer>,
}

impl HistoryEntry {
    pub fn team(&self, teammate: bool) -> impl Iterator<Item = &ScoreboardPlayer> {
        self.players.iter().filter(move |p| p.teammate == teammate)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HistoryState {
    #[default]
    Idle,
    Loading(Vec<HistoryEntry>),
    Ready(Vec<HistoryEntry>),
    Error(String),
}

impl HistoryState {
    pub fn entries(&self) -> &[HistoryEntry] {
        match self {
            Self::Loading(v) | Self::Ready(v) => v,
            Self::Idle | Self::Error(_) => &[],
        }
    }

    pub fn find(&self, match_id: &str) -> Option<&HistoryEntry> {
        self.entries().iter().find(|e| e.match_id == match_id)
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }
}
