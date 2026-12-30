mod preview;

use crate::{Connection, Match, Update};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    Select,
    Live,
}

#[derive(Default)]
pub struct Tracker {
    current: Update,
    preview: Option<Match>,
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

    /// Returns true when the UI needs to redraw.
    pub fn receive(&mut self, next: Update) -> bool {
        if self.current == next {
            return false;
        }
        if self.current.game.phase != next.game.phase {
            self.preview = None;
        }
        self.current = next;
        !self.previewing()
    }
}

#[cfg(test)]
mod tests;
