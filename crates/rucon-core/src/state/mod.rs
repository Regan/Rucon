//! Unidirectional application state (MVU-style reducer).

mod overlay;
#[cfg(test)]
mod tests;

pub use overlay::{OverlayEffect, OverlayState};

use crate::{
    domain::{HistoryState, Match, Phase},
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
    ToggleReveal,
}

#[derive(Default)]
pub struct Tracker {
    current: Update,
    roster_revision: u64,
    revealed: bool,
    tab: Tab,
    selected_match: Option<String>,
}

impl Tracker {
    #[must_use]
    pub const fn game(&self) -> &Match {
        &self.current.game
    }

    #[must_use]
    pub fn history(&self) -> &HistoryState {
        &self.current.history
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
    pub const fn revealed(&self) -> bool {
        self.revealed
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
            Action::ToggleReveal => {
                self.revealed = !self.revealed;
                self.roster_revision = self.roster_revision.wrapping_add(1);
            }
        }
    }

    /// Applies an update from the match source. Returns `true` when the UI should redraw.
    pub fn receive(&mut self, next: Update) -> bool {
        if self.current == next {
            return false;
        }
        if self.current.game != next.game {
            self.roster_revision = self.roster_revision.wrapping_add(1);
        }
        let previous = self.current.game.phase;
        if previous != next.game.phase {
            let keep_reveal = previous == Phase::Select && next.game.phase == Phase::Live;
            if !keep_reveal {
                self.revealed = false;
            }
        }
        self.current = next;
        true
    }
}
