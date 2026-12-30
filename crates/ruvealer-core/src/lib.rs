//! Match rules and application state. This crate has no IO or UI dependencies.

mod history;
mod model;
mod roster;
mod tracker;

pub use history::{Game, HISTORY_LIMIT, Profile, Profiles};
pub use model::{Career, Match, Mode, Phase, Player, TEAM_SIZE};
pub use roster::{MatchState, Snapshot};
pub use tracker::{Action, Panel, Preview, StatView, Tracker};

/// A source supplies complete replacements, never deltas to an earlier roster.
pub trait MatchSource {
    /// Return None if the last update is still current. An empty match clears it.
    fn poll(&mut self) -> Option<Update>;
}

#[derive(Debug, Default, PartialEq)]
pub struct Update {
    pub game: Match,
    pub status: SourceStatus,
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct SourceStatus {
    pub log_found: bool,
    pub has_snapshot: bool,
    pub bad_profiles: bool,
}
