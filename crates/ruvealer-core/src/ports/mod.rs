//! Hexagonal architecture ports defining boundaries between domain and adapters.

use crate::domain::{HistoryState, Match};

/// Inbound data port: supplies complete immutable snapshots, never incremental deltas.
pub trait MatchSource {
    /// Returns the newest snapshot if state changed since the previous poll.
    fn poll(&mut self) -> Option<Update>;

    /// Requests an on-demand refresh of the local player's match history.
    fn request_history(&mut self) {}

    /// Requests rank lookups for players in a specific historical match scoreboard.
    fn request_match_ranks(&mut self, _match_id: &str) {}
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
