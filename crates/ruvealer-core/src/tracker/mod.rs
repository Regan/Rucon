mod preview;

use crate::{Connection, Match, Phase, Update};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    Select,
    Live,
}

#[derive(Default)]
pub struct Tracker {
    current: Update,
    preview: Option<Match>,
    revealed: bool,
}

impl Tracker {
    pub fn new(preview: Option<Preview>) -> Self {
        Self {
            preview: preview.map(preview::sample),
            ..Self::default()
        }
    }

    /// A preview never overwrites the latest real match.
    pub fn game(&self) -> &Match {
        self.preview.as_ref().unwrap_or(&self.current.game)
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
        }
        self.current = next;
        !self.previewing()
    }
}

#[cfg(test)]
mod tests;
