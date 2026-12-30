mod preview;

use crate::{Connection, HistoryState, Match, Phase, Update};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    Select,
    Live,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Live,
    History,
}

#[derive(Default)]
pub struct Tracker {
    current: Update,
    preview: Option<Match>,
    preview_history: Option<HistoryState>,
    revealed: bool,
    tab: Tab,
    selected_match: Option<String>,
}

impl Tracker {
    pub fn new(preview: Option<Preview>) -> Self {
        Self {
            preview: preview.map(preview::sample),
            preview_history: preview.map(|_| preview::sample_history()),
            ..Self::default()
        }
    }

    /// A preview never overwrites the latest real match.
    pub fn game(&self) -> &Match {
        self.preview.as_ref().unwrap_or(&self.current.game)
    }

    pub fn history(&self) -> &HistoryState {
        self.preview_history
            .as_ref()
            .unwrap_or(&self.current.history)
    }

    pub fn previewing(&self) -> bool {
        self.preview.is_some()
    }

    pub fn connection(&self) -> &Connection {
        &self.current.connection
    }

    pub fn revealed(&self) -> bool {
        self.revealed
    }

    pub fn toggle_reveal(&mut self) {
        self.revealed = !self.revealed;
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        if tab == Tab::Live {
            self.selected_match = None;
        }
    }

    pub fn selected_match(&self) -> Option<&str> {
        self.selected_match.as_deref()
    }

    pub fn open_match(&mut self, match_id: String) {
        self.tab = Tab::History;
        self.selected_match = Some(match_id);
    }

    pub fn close_match(&mut self) {
        self.selected_match = None;
    }

    /// Returns true when the UI needs to redraw.
    pub fn receive(&mut self, next: Update) -> bool {
        if self.current == next {
            return false;
        }
        let previous = self.current.game.phase;
        if previous != next.game.phase {
            let keep_reveal =
                previous == Phase::Select && next.game.phase == Phase::Live && !self.previewing();
            if !keep_reveal {
                self.revealed = false;
            }
            self.preview = None;
            self.preview_history = None;
        }
        self.current = next;
        !self.previewing()
    }
}

#[cfg(test)]
mod tests;
