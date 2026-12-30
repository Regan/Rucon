//! Hexagonal architecture ports defining boundaries between domain and adapters.

use crate::domain::{HistoryState, Match};

/// Blocking event stream delivering immutable state snapshots from an adapter.
pub trait MatchEvents: Send + 'static {
    /// Blocks until a newer snapshot is available, returning `None` when closed.
    fn next_update(&mut self) -> Option<Update>;
}

/// Non-blocking outbound command port sent from the UI to the background adapter.
pub trait MatchCommands: Send + Sync + 'static {
    /// Requests an on-demand refresh of the local player's match history.
    fn request_history(&self) {}

    /// Requests rank lookups for players in a specific historical match scoreboard.
    fn request_match_ranks(&self, _match_id: &str) {}
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Update {
    pub game: Match,
    pub connection: Connection,
    pub history: HistoryState,
    pub display_mode: DisplayMode,
}

/// VALORANT's configured Windows display mode read from local video settings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    #[default]
    Unknown,
    /// Dedicated Direct3D fullscreen; Windows hides external topmost windows.
    ExclusiveFullscreen,
    /// Borderless windowed fullscreen; supports external always-on-top overlays.
    WindowedFullscreen,
    /// Standard window; supports external always-on-top overlays.
    Windowed,
}

impl DisplayMode {
    /// Returns `true` unless Exclusive Fullscreen is explicitly detected.
    #[must_use]
    pub const fn supports_overlay(self) -> bool {
        !matches!(self, Self::ExclusiveFullscreen)
    }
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
