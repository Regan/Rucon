use super::{Mode, RankTier, RiotId, riot_id::percent_encode};
use std::sync::Arc;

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
    pub riot_id: Option<RiotId>,
    /// Level recorded in this match, if available.
    pub account_level: Option<u32>,
    pub agent: String,
    pub local: bool,
    pub teammate: bool,
    /// Shared party color index for players who queued together (parties of 2+).
    pub party: Option<u8>,
    pub rank: Option<RankTier>,
    pub rr: Option<u16>,
    pub kills: u16,
    pub deaths: u16,
    pub assists: u16,
    pub acs: u16,
    pub hs: Option<u8>,
    pub adr: u16,
}

impl ScoreboardPlayer {
    #[must_use]
    pub fn tracker_url(&self) -> Option<String> {
        self.riot_id.as_ref().map(RiotId::tracker_url)
    }

    #[must_use]
    pub fn kd(&self) -> f32 {
        f32::from(self.kills) / f32::from(self.deaths.max(1))
    }

    #[must_use]
    pub const fn needs_rank_hydration(&self) -> bool {
        self.rank.is_none() || (self.rr.is_none() && matches!(self.rank, Some(t) if t.is_ranked()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HistoryEntry {
    pub match_id: String,
    pub map: String,
    pub mode: Mode,
    pub started_ms: u64,
    pub outcome: Outcome,
    /// Final score as `[your team, opponents]` (or `[your kills, leader kills]` in FFA).
    pub score: [u16; 2],
    pub local_agent: String,
    pub local_kda: [u16; 3],
    pub local_acs: u16,
    pub local_hs: Option<u8>,
    pub local_rank: Option<RankTier>,
    pub local_rr: Option<u16>,
    /// Signed competitive RR awarded for this match, independent of current RR.
    pub local_rr_change: Option<i32>,
    pub players: Vec<ScoreboardPlayer>,
}

impl HistoryEntry {
    pub fn team(&self, teammate: bool) -> impl Iterator<Item = &ScoreboardPlayer> {
        self.players.iter().filter(move |p| p.teammate == teammate)
    }

    #[must_use]
    pub fn local_kd(&self) -> f32 {
        f32::from(self.local_kda[0]) / f32::from(self.local_kda[1].max(1))
    }

    /// Tracker.gg match report URL for this match, if it has a non-empty ID.
    #[must_use]
    pub fn tracker_url(&self) -> Option<String> {
        let id = self.match_id.trim();
        (!id.is_empty())
            .then(|| format!("https://tracker.gg/valorant/match/{}", percent_encode(id)))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HistoryState {
    #[default]
    Idle,
    Loading(Vec<Arc<HistoryEntry>>),
    /// The refresh was interrupted. Available cards can still be inspected.
    Partial(Vec<Arc<HistoryEntry>>),
    Ready(Vec<Arc<HistoryEntry>>),
    Error(String),
}

impl HistoryState {
    #[must_use]
    pub fn entries(&self) -> &[Arc<HistoryEntry>] {
        match self {
            Self::Loading(v) | Self::Partial(v) | Self::Ready(v) => v,
            Self::Idle | Self::Error(_) => &[],
        }
    }

    #[must_use]
    pub fn find(&self, match_id: &str) -> Option<&HistoryEntry> {
        self.entries()
            .iter()
            .map(AsRef::as_ref)
            .find(|e| e.match_id == match_id)
    }

    #[must_use]
    pub const fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_tracker_match_urls_for_valid_match_ids() {
        let entry = HistoryEntry {
            match_id: "ddbad91f-b924-4059-8260-1fd841445d9d".into(),
            ..Default::default()
        };
        assert_eq!(
            entry.tracker_url().as_deref(),
            Some("https://tracker.gg/valorant/match/ddbad91f-b924-4059-8260-1fd841445d9d")
        );

        assert_eq!(HistoryEntry::default().tracker_url(), None);
        assert_eq!(
            HistoryEntry {
                match_id: "   ".into(),
                ..Default::default()
            }
            .tracker_url(),
            None
        );
    }

    #[test]
    fn hydration_kd_and_history_state_helpers_behave_consistently() {
        let mut p = ScoreboardPlayer {
            kills: 6,
            deaths: 0,
            ..Default::default()
        };
        assert_eq!(p.kd(), 6.0);
        assert!(p.needs_rank_hydration());
        p.rank = Some(RankTier::UNRATED);
        assert!(!p.needs_rank_hydration());
        p.rank = RankTier::from_tier(18);
        assert!(p.needs_rank_hydration());
        p.rr = Some(42);
        assert!(!p.needs_rank_hydration());

        let entry = Arc::new(HistoryEntry {
            match_id: "m1".into(),
            local_kda: [9, 0, 2],
            ..Default::default()
        });
        assert_eq!(entry.local_kd(), 9.0);
        assert!(!HistoryState::Idle.is_loading());
        assert!(HistoryState::Loading(vec![]).is_loading());
        assert_eq!(
            HistoryState::Partial(vec![entry.clone()])
                .find("m1")
                .map(|e| e.match_id.as_str()),
            Some("m1")
        );
        assert!(HistoryState::Error("fail".into()).entries().is_empty());
    }
}
