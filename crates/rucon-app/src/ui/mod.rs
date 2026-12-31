//! GPUI presentation layer: design tokens, shared store, main & overlay windows, and views.

pub(crate) mod components;
mod overlay;
mod store;
pub(crate) mod theme;
mod views;
mod window;

pub(crate) use store::AppStore;
pub(crate) use window::TrackerWindow;

use rucon_core::{Connection, Phase};

/// Shared human-readable connection & match phase status shown in the header and tray tooltip.
pub(crate) const fn status_label(connection: &Connection, phase: Phase) -> &'static str {
    match connection {
        Connection::ClientClosed => "Riot Client closed",
        Connection::GameClosed => "VALORANT closed",
        Connection::Error(_) => "Connection issue",
        Connection::Connected => match phase {
            Phase::Waiting => "In menus",
            Phase::Select => "Agent select",
            Phase::Live => "In match",
        },
    }
}
