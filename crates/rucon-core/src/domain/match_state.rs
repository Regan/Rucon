use super::{Career, RankTier, RiotId};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Waiting,
    Select,
    Live,
}

/// Queues known to VALORANT.
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Mode {
    #[default]
    Unknown,
    Custom,
    Competitive,
    Unrated,
    Swiftplay,
    SpikeRush,
    Deathmatch,
    TeamDeathmatch,
    Escalation,
    Replication,
    Premier,
}

/// A queue's presentation and statistics source are independent choices.
struct QueuePolicy {
    free_for_all: bool,
    history: Mode,
}

impl Mode {
    const fn policy(self) -> QueuePolicy {
        match self {
            Self::Deathmatch => QueuePolicy {
                free_for_all: true,
                history: Self::Competitive,
            },
            Self::Custom | Self::Unknown => QueuePolicy {
                free_for_all: false,
                history: Self::Competitive,
            },
            history => QueuePolicy {
                free_for_all: false,
                history,
            },
        }
    }

    #[must_use]
    pub fn from_queue(queue: &str) -> Self {
        match queue.trim().to_ascii_lowercase().as_str() {
            "competitive" => Self::Competitive,
            "unrated" => Self::Unrated,
            "swiftplay" => Self::Swiftplay,
            "spikerush" => Self::SpikeRush,
            "deathmatch" => Self::Deathmatch,
            "hurm" => Self::TeamDeathmatch,
            "ggteam" => Self::Escalation,
            "onefa" => Self::Replication,
            "premier" => Self::Premier,
            "" | "custom" => Self::Custom,
            _ => Self::Unknown,
        }
    }

    /// True for free-for-all modes with no allied/enemy team split.
    #[must_use]
    pub const fn is_ffa(self) -> bool {
        self.policy().free_for_all
    }

    /// Queue used for career stats. Custom, Deathmatch (no meaningful round ACS/HS%),
    /// and unrecognised queues show Competitive career statistics.
    #[must_use]
    pub const fn career_mode(self) -> Self {
        self.policy().history
    }

    /// Queue parameter passed to Riot's match-history endpoint.
    #[must_use]
    pub const fn queue_id(self) -> &'static str {
        match self.career_mode() {
            Self::Unrated => "unrated",
            Self::Swiftplay => "swiftplay",
            Self::SpikeRush => "spikerush",
            Self::TeamDeathmatch => "hurm",
            Self::Escalation => "ggteam",
            Self::Replication => "onefa",
            Self::Premier => "premier",
            _ => "competitive",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown queue",
            Self::Custom => "Custom game",
            Self::Competitive => "Competitive",
            Self::Unrated => "Unrated",
            Self::Swiftplay => "Swiftplay",
            Self::SpikeRush => "Spike Rush",
            Self::Deathmatch => "Deathmatch",
            Self::TeamDeathmatch => "Team Deathmatch",
            Self::Escalation => "Escalation",
            Self::Replication => "Replication",
            Self::Premier => "Premier",
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum Stats {
    #[default]
    Loading,
    Ready(Career),
    /// The player has no recent matches in this queue.
    Empty,
    Unavailable,
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Player {
    pub puuid: String,
    pub riot_id: Option<RiotId>,
    pub agent: String,
    pub local: bool,
    pub teammate: bool,
    pub locked: bool,
    pub hidden: bool,
    /// Shared group ID for players queued together (only set for parties of 2+).
    pub party: Option<u8>,
    pub rank: Option<RankTier>,
    pub rr: Option<u16>,
    pub peak: Option<RankTier>,
    pub stats: Stats,
}

impl Player {
    /// Returns the player's Riot ID if visible (or explicitly revealed).
    #[must_use]
    pub fn visible_riot_id(&self, revealed: bool) -> Option<&RiotId> {
        if self.hidden && !revealed {
            return None;
        }
        self.riot_id.as_ref()
    }

    #[must_use]
    pub fn tracker_url(&self, revealed: bool) -> Option<String> {
        self.visible_riot_id(revealed).map(RiotId::tracker_url)
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Match {
    pub phase: Phase,
    pub mode: Mode,
    pub map: String,
    /// Live round score as `[your team, opponents]` (or `[your kills, leader kills]` in FFA).
    pub score: Option<[u16; 2]>,
    pub players: Vec<Player>,
}

impl Match {
    pub fn team(&self, teammate: bool) -> impl Iterator<Item = &Player> + Clone {
        self.players.iter().filter(move |p| p.teammate == teammate)
    }

    /// True if any hidden player has a resolved Riot ID that can be revealed.
    #[must_use]
    pub fn has_revealable_hidden(&self) -> bool {
        self.players.iter().any(|p| p.hidden && p.riot_id.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_and_deathmatch_use_competitive_career_stats() {
        assert_eq!(Mode::from_queue("").queue_id(), "competitive");
        assert_eq!(
            Mode::from_queue("deathmatch").career_mode(),
            Mode::Competitive
        );
        assert!(Mode::Deathmatch.is_ffa());
        assert!(!Mode::Competitive.is_ffa());
        assert_eq!(Mode::from_queue("hurm"), Mode::TeamDeathmatch);
        assert_eq!(Mode::from_queue("hurm").queue_id(), "hurm");
    }

    #[test]
    fn hidden_players_respect_reveal_flag() {
        let p = Player {
            riot_id: RiotId::parse("Ace#001"),
            hidden: true,
            ..Default::default()
        };
        assert!(p.visible_riot_id(false).is_none());
        assert!(p.tracker_url(false).is_none());
        assert_eq!(p.visible_riot_id(true).unwrap().name(), "Ace");
        assert!(p.tracker_url(true).is_some());
    }
}
