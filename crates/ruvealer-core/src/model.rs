#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Waiting,
    Select,
    Live,
}

/// Queues known to the VALORANT match history API.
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

impl Mode {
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

    /// Queue id used by the match history endpoint.
    pub fn queue(self) -> &'static str {
        match self.career_mode() {
            Self::Unrated => "unrated",
            Self::Swiftplay => "swiftplay",
            Self::SpikeRush => "spikerush",
            Self::Deathmatch => "deathmatch",
            Self::TeamDeathmatch => "hurm",
            Self::Escalation => "ggteam",
            Self::Replication => "onefa",
            Self::Premier => "premier",
            _ => "competitive",
        }
    }

    /// Custom games and unrecognised queues have no history of their own, so
    /// they use competitive career statistics.
    pub fn career_mode(self) -> Self {
        match self {
            Self::Unknown | Self::Custom => Self::Competitive,
            mode => mode,
        }
    }

    pub fn label(self) -> &'static str {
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

/// Totals over a player's most recent matches in a single queue.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Career {
    pub games: u16,
    pub win: u8,
    pub kd: f32,
    pub acs: u16,
    pub hs: u8,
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
    /// Riot ID as `name#tag`. Empty until resolved or when hidden.
    pub name: String,
    pub agent: String,
    pub local: bool,
    pub teammate: bool,
    pub locked: bool,
    pub hidden: bool,
    /// Shared group ID for players queued together (only set for parties of 2+).
    pub party: Option<u8>,
    pub rank: Option<u8>,
    pub rr: Option<u16>,
    pub peak: Option<u8>,
    pub stats: Stats,
}

impl Player {
    pub fn riot_id(&self, revealed: bool) -> Option<(&str, &str)> {
        if self.hidden && !revealed {
            return None;
        }
        self.name
            .rsplit_once('#')
            .filter(|(name, tag)| !name.trim().is_empty() && !tag.trim().is_empty())
    }

    /// Tracker.gg profile for a visible (or revealed) Riot ID.
    pub fn tracker_url(&self, revealed: bool) -> Option<String> {
        let (name, tag) = self.riot_id(revealed)?;
        Some(tracker_profile_url(name, tag))
    }
}

pub(crate) fn tracker_profile_url(name: &str, tag: &str) -> String {
    format!(
        "https://tracker.gg/valorant/profile/riot/{}%23{}/overview",
        encode(name.trim()),
        encode(tag.trim())
    )
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[derive(Default, Clone, PartialEq, Debug)]
pub struct Match {
    pub phase: Phase,
    pub mode: Mode,
    pub map: String,
    /// Live round score as [your team, opponents].
    pub score: Option<[u16; 2]>,
    pub players: Vec<Player>,
}

impl Match {
    pub fn team(&self, teammate: bool) -> impl Iterator<Item = &Player> + Clone {
        self.players.iter().filter(move |p| p.teammate == teammate)
    }

    /// True if any hidden player has a resolved Riot ID that can be revealed.
    pub fn has_revealable_hidden(&self) -> bool {
        self.players
            .iter()
            .any(|p| p.hidden && p.riot_id(true).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_links_encode_riot_ids_and_respect_reveal() {
        let mut p = Player {
            name: "Ace Of #EU1".into(),
            ..Default::default()
        };
        assert_eq!(
            p.tracker_url(false).unwrap(),
            "https://tracker.gg/valorant/profile/riot/Ace%20Of%23EU1/overview"
        );
        p.name = "Ünï#ab".into();
        assert!(p.tracker_url(false).unwrap().contains("%C3%9Cn%C3%AF%23ab"));
        p.hidden = true;
        assert!(p.tracker_url(false).is_none());
        assert!(p.tracker_url(true).unwrap().contains("%C3%9Cn%C3%AF%23ab"));
        p.hidden = false;
        p.name = "NoTag".into();
        assert!(p.tracker_url(true).is_none());
    }

    #[test]
    fn custom_games_use_competitive_history() {
        assert_eq!(Mode::from_queue("").queue(), "competitive");
        assert_eq!(Mode::from_queue("hurm"), Mode::TeamDeathmatch);
        assert_eq!(Mode::from_queue("hurm").queue(), "hurm");
        assert_eq!(Mode::from_queue("snowball").career_mode(), Mode::Competitive);
    }
}
