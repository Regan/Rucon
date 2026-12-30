//! Match model and application state. This crate has no IO or UI dependencies.

mod history;
mod model;
mod tracker;

pub use history::{Game, HISTORY_LIMIT, normalize_tier, summarize};
pub use model::{Career, Match, Mode, Phase, Player, Stats};
pub use tracker::{Preview, Tracker};

/// A source supplies complete replacements, never deltas to an earlier roster.
pub trait MatchSource {
    /// Return None if the last update is still current.
    fn poll(&mut self) -> Option<Update>;
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Update {
    pub game: Match,
    pub connection: Connection,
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
