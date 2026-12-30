//! Core domain models, value objects, ports, and unidirectional application state.
//!
//! This crate intentionally has zero IO, serialization, or UI dependencies.

pub mod domain;
pub mod ports;
pub mod state;

pub use domain::{
    Career, CompletedGame, HISTORY_LIMIT, HistoryEntry, HistoryState, Match, Mode, Outcome, Phase,
    Player, RankDivision, RankTier, RiotId, ScoreboardPlayer, Stats, assign_parties, per_round,
    percent, summarize,
};
pub use ports::{Connection, DisplayMode, MatchCommands, MatchEvents, Update};
pub use state::{Action, OverlayEffect, OverlayState, Preview, Tab, Tracker};
