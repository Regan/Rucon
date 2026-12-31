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
        let q = queue.trim();
        if q.eq_ignore_ascii_case("competitive") {
            Self::Competitive
        } else if q.eq_ignore_ascii_case("unrated") {
            Self::Unrated
        } else if q.eq_ignore_ascii_case("swiftplay") {
            Self::Swiftplay
        } else if q.eq_ignore_ascii_case("spikerush") {
            Self::SpikeRush
        } else if q.eq_ignore_ascii_case("deathmatch") {
            Self::Deathmatch
        } else if q.eq_ignore_ascii_case("hurm") {
            Self::TeamDeathmatch
        } else if q.eq_ignore_ascii_case("ggteam") {
            Self::Escalation
        } else if q.eq_ignore_ascii_case("onefa") {
            Self::Replication
        } else if q.eq_ignore_ascii_case("premier") {
            Self::Premier
        } else if q.is_empty() || q.eq_ignore_ascii_case("custom") {
            Self::Custom
        } else {
            Self::Unknown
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
    /// Account progression level, independent of competitive rank and RR.
    pub account_level: Option<u32>,
    pub agent: String,
    pub local: bool,
    pub teammate: bool,
    pub locked: bool,
    pub hidden: bool,
    /// A successful name lookup omitted this player.
    pub name_unavailable: bool,
    /// Shared group ID for players queued together (only set for parties of 2+).
    pub party: Option<u8>,
    pub rank: Option<RankTier>,
    pub rr: Option<u16>,
    pub peak: Option<RankTier>,
    pub stats: Stats,
}

impl Player {
    /// Exclude hidden names from both display text and outbound profile links.
    #[must_use]
    pub fn visible_riot_id(&self) -> Option<&RiotId> {
        if self.hidden {
            return None;
        }
        self.riot_id.as_ref()
    }

    #[must_use]
    pub fn tracker_url(&self) -> Option<String> {
        self.visible_riot_id().map(RiotId::tracker_url)
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Match {
    pub phase: Phase,
    pub mode: Mode,
    pub map: String,
    /// Live round score as `[your team, opponents]` (or `[your kills, leader kills]` in FFA).
    pub score: Option<[u16; 2]>,
    pub players: std::sync::Arc<[Player]>,
}

impl Match {
    pub fn team(&self, teammate: bool) -> impl Iterator<Item = &Player> + Clone {
        self.players.iter().filter(move |p| p.teammate == teammate)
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
    fn hidden_players_have_no_visible_id_or_profile_link() {
        let mut p = Player {
            riot_id: RiotId::parse("Ace#001"),
            hidden: true,
            ..Default::default()
        };
        assert!(p.visible_riot_id().is_none());
        assert!(p.tracker_url().is_none());
        p.hidden = false;
        assert_eq!(p.visible_riot_id().unwrap().name(), "Ace");
        assert!(p.tracker_url().is_some());
    }
}
