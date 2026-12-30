//! Match model and application state. This crate has no IO or UI dependencies.

mod history;
mod match_history;
mod model;
mod tracker;

pub use history::{Game, HISTORY_LIMIT, normalize_tier, summarize};
pub use match_history::{HistoryEntry, HistoryState, Outcome, ScoreboardPlayer};
pub use model::{Career, Match, Mode, Phase, Player, Stats};
pub use tracker::{Preview, Tab, Tracker};

/// A source supplies complete replacements, never deltas to an earlier roster.
pub trait MatchSource {
    /// Return None if the last update is still current.
    fn poll(&mut self) -> Option<Update>;
    /// Request a fetch/refresh of the local player's recent match history.
    fn request_history(&mut self) {}
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Update {
    pub game: Match,
    pub connection: Connection,
    pub history: HistoryState,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Connection {
    /// The Riot Client lockfile is missing.
    #[default]
    ClientClosed,
    /// The Riot Client is running but VALORANT has not been launched.
    GameClosed,
    Connected,
    Error(String),
}
