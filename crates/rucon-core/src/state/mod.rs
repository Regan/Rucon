//! Unidirectional application state (MVU-style reducer).

mod overlay;
#[cfg(test)]
mod tests;

pub use overlay::{OverlayEffect, OverlayState};

use crate::{
    domain::{HistoryState, Match},
    ports::{Connection, DisplayMode, Update},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Live,
    History,
}

/// All user-initiated UI intents are routed through `Tracker::dispatch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    SetTab(Tab),
    OpenMatch(String),
    CloseMatch,
    DismissDisplayWarning,
}

#[derive(Default)]
pub struct Tracker {
    current: Update,
    roster_revision: u64,
    main_revision: u64,
    display_warning_dismissed: bool,
    tab: Tab,
    selected_match: Option<String>,
}

impl Tracker {
    #[must_use]
    pub fn game(&self) -> &Match {
        &self.current.game
    }

    #[must_use]
    pub fn history(&self) -> &HistoryState {
        &self.current.history
    }

    #[must_use]
    pub const fn main_revision(&self) -> u64 {
        self.main_revision
    }

    #[must_use]
    pub const fn roster_revision(&self) -> u64 {
        self.roster_revision
    }

    #[must_use]
    pub const fn connection(&self) -> &Connection {
        &self.current.connection
    }

    #[must_use]
    pub const fn display_mode(&self) -> DisplayMode {
        self.current.display_mode
    }

    #[must_use]
    pub const fn show_display_warning(&self) -> bool {
        !self.display_mode().supports_overlay() && !self.display_warning_dismissed
    }

    #[must_use]
    pub const fn tab(&self) -> Tab {
        self.tab
    }

    #[must_use]
    pub fn selected_match(&self) -> Option<&str> {
        self.selected_match.as_deref()
    }

    /// Applies a UI action to application state.
    pub fn dispatch(&mut self, action: Action) {
        self.main_revision = self.main_revision.wrapping_add(1);
        match action {
            Action::SetTab(tab) => {
                self.tab = tab;
                if tab == Tab::Live {
                    self.selected_match = None;
                }
            }
            Action::OpenMatch(match_id) => {
                self.tab = Tab::History;
                self.selected_match = Some(match_id);
            }
            Action::CloseMatch => self.selected_match = None,
            Action::DismissDisplayWarning => self.display_warning_dismissed = true,
        }
    }

    /// Applies an update from the match source. Returns `true` when the UI should redraw.
    pub fn receive(&mut self, next: Update) -> bool {
        let game_changed = !std::sync::Arc::ptr_eq(&self.current.game, &next.game)
            && self.current.game != next.game;
        let history_changed = !std::sync::Arc::ptr_eq(&self.current.history, &next.history)
            && self.current.history != next.history;
        let mode_changed = self.current.display_mode != next.display_mode;
        let header_changed = self.current.connection != next.connection
            || self.current.game.phase != next.game.phase
            || mode_changed;
        if !game_changed && !history_changed && !header_changed {
            return false;
        }
        let tab_changed = match self.tab {
            Tab::Live => game_changed,
            Tab::History => history_changed,
        };
        if header_changed || tab_changed {
            self.main_revision = self.main_revision.wrapping_add(1);
        }
        if game_changed {
            self.roster_revision = self.roster_revision.wrapping_add(1);
        }
        if mode_changed {
            self.display_warning_dismissed = false;
        }
        if next.connection != Connection::Connected
            || (matches!(&*next.history, HistoryState::Ready(_))
                && self
                    .selected_match
                    .as_deref()
                    .is_some_and(|id| next.history.find(id).is_none()))
        {
            self.selected_match = None;
        }
        self.current = next;
        true
    }
}
