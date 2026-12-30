mod preview;

use crate::{Match, Mode, Phase, SourceStatus, Update};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    Select,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StatView {
    #[default]
    Scoreboard,
    Career,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Waiting,
    Roster,
    Modes,
    Help,
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Preview(Preview),
    ExitPreview,
    Show(StatView),
    OpenModes,
    SelectMode(Option<Mode>),
    CloseModes,
    ToggleMask,
    ToggleHelp,
}

/// Transient controls reset together when leaving a match or preview.
#[derive(Default)]
struct Controls {
    mode: Option<Mode>,
    view: StatView,
    choosing_mode: bool,
    help: bool,
}

#[derive(Default)]
pub struct Tracker {
    current: Update,
    preview: Option<Match>,
    controls: Controls,
    masked: bool,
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

    pub fn status(&self) -> SourceStatus {
        self.current.status
    }

    pub fn mode(&self) -> Mode {
        self.controls.mode.unwrap_or(self.game().mode)
    }

    pub fn auto_mode(&self) -> bool {
        self.controls.mode.is_none() && !self.previewing()
    }

    pub fn masked(&self) -> bool {
        self.masked
    }

    pub fn view(&self) -> StatView {
        if self.game().phase == Phase::Select {
            StatView::Career
        } else {
            self.controls.view
        }
    }

    pub fn panel(&self) -> Panel {
        if self.controls.help {
            Panel::Help
        } else if self.controls.choosing_mode {
            Panel::Modes
        } else if self.game().phase == Phase::Waiting {
            Panel::Waiting
        } else {
            Panel::Roster
        }
    }

    pub fn poll_interval(&self) -> Duration {
        // Samples are local and never warrant faster disk polling.
        match self.current.game.phase {
            Phase::Waiting => Duration::from_secs(1),
            Phase::Select | Phase::Live => Duration::from_millis(350),
        }
    }

    /// Returns true when the UI needs to redraw.
    pub fn receive(&mut self, next: Update) -> bool {
        if self.current == next {
            return false;
        }
        let previous = self.current.game.phase;
        if previous != next.game.phase {
            let keep_mode =
                previous == Phase::Select && next.game.phase == Phase::Live && !self.previewing();
            self.controls = Controls {
                mode: self.controls.mode.filter(|_| keep_mode),
                ..Default::default()
            };
            self.preview = None;
        }
        self.current = next;
        !self.previewing()
    }

    pub fn dispatch(&mut self, action: Action) {
        match action {
            Action::Preview(phase) => {
                let mode = self.controls.mode.filter(|_| self.previewing());
                self.preview = Some(preview::sample(phase));
                self.controls = Controls {
                    mode,
                    ..Default::default()
                };
            }
            Action::ExitPreview => {
                self.preview = None;
                self.controls = Controls::default();
            }
            Action::Show(view) => self.controls.view = view,
            Action::OpenModes => self.controls.choosing_mode = true,
            Action::SelectMode(mode) => {
                self.controls.mode = mode;
                self.controls.choosing_mode = false;
            }
            Action::CloseModes => self.controls.choosing_mode = false,
            Action::ToggleHelp => self.controls.help = !self.controls.help,
            Action::ToggleMask => self.masked = !self.masked,
        }
    }
}

#[cfg(test)]
mod tests;
