//! Hexagonal architecture ports defining boundaries between domain and adapters.

use crate::domain::{HistoryState, Match};

/// Single-consumer event stream delivering immutable state snapshots from an adapter.
pub trait MatchEvents: Send + 'static {
    /// Blocks until a newer snapshot is available, returning `None` when closed.
    fn next_update(&mut self) -> Option<Update>;

    /// Registers the current task for the next snapshot or a clean shutdown.
    fn poll_update(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Update>>;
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
    pub game: std::sync::Arc<Match>,
    pub connection: Connection,
    pub history: std::sync::Arc<HistoryState>,
    pub display_mode: DisplayMode,
}

/// VALORANT's configured Windows display mode read from local video settings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    #[default]
    Unknown,
    /// VALORANT "Fullscreen" mode (`FullscreenMode=0`); overlay & hotkey disabled.
    Fullscreen,
    /// VALORANT "Windowed Fullscreen" mode (`FullscreenMode=1`); only mode supporting overlay.
    WindowedFullscreen,
    /// VALORANT "Windowed" mode (`FullscreenMode=2`); overlay & hotkey disabled.
    Windowed,
}

impl DisplayMode {
    /// Returns `true` only when VALORANT is in Windowed Fullscreen
    /// (or `Unknown` when no local config file exists).
    #[must_use]
    pub const fn supports_overlay(self) -> bool {
        matches!(self, Self::WindowedFullscreen | Self::Unknown)
    }

    /// Display mode name matching VALORANT's `Settings → Video → General → Display Mode`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Fullscreen => "Fullscreen",
            Self::WindowedFullscreen => "Windowed Fullscreen",
            Self::Windowed => "Windowed",
            Self::Unknown => "Unknown",
        }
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
