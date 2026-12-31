//! Pure overlay visibility state machine (zero IO / UI dependencies).

use crate::{domain::Phase, ports::DisplayMode};

/// Side effect the presentation layer should apply after an overlay state transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayEffect {
    None,
    /// Open or keep the overlay open until the user toggles or dismisses it.
    Show,
    /// Close the overlay window.
    Hide,
}

/// Coordinates automatic overlay pop-ups (Agent Select + Match Loading screen),
/// Windowed Fullscreen display-mode gating, and manual global hotkey toggles.
/// The overlay never auto-closes on its own except when VALORANT leaves Windowed Fullscreen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayState {
    auto_enabled: bool,
    supported: bool,
    visible: bool,
    last_phase: Phase,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayState {
    #[must_use]
    pub const fn new() -> Self {
        Self::with_auto_enabled(true)
    }

    #[must_use]
    pub const fn with_auto_enabled(auto_enabled: bool) -> Self {
        Self {
            auto_enabled,
            supported: true,
            visible: false,
            last_phase: Phase::Waiting,
        }
    }

    #[must_use]
    pub const fn auto_enabled(&self) -> bool {
        self.auto_enabled
    }

    /// Returns `true` only when VALORANT is in Windowed Fullscreen (or config is unknown).
    #[must_use]
    pub const fn supported(&self) -> bool {
        self.supported
    }

    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// Updates whether the current VALORANT display mode supports an external overlay.
    /// Immediately closes any open overlay when switching to FullScreen or Windowed.
    pub fn on_display_mode(&mut self, mode: DisplayMode) -> OverlayEffect {
        let supported = mode.supports_overlay();
        if self.supported == supported {
            return OverlayEffect::None;
        }
        self.supported = supported;
        if !supported && self.visible {
            self.visible = false;
            OverlayEffect::Hide
        } else {
            OverlayEffect::None
        }
    }

    /// Evaluates a match snapshot update and opens the overlay automatically when
    /// entering Agent Select or the match loading screen (if supported and `auto_enabled`).
    pub fn on_game_update(&mut self, phase: Phase, score: Option<[u16; 2]>) -> OverlayEffect {
        let prev_phase = self.last_phase;
        self.last_phase = phase;

        if !self.supported || !self.auto_enabled || phase == prev_phase {
            return OverlayEffect::None;
        }

        let should_open = match phase {
            Phase::Select => true,
            // Auto-show on Agent Select -> Live or a fresh loading screen (0-0 / None).
            // Avoids popping over gameplay if launched mid-match with rounds already played.
            Phase::Live => prev_phase == Phase::Select || score.is_none_or(|[a, b]| a + b == 0),
            Phase::Waiting => false,
        };

        if should_open && !self.visible {
            self.visible = true;
            OverlayEffect::Show
        } else {
            OverlayEffect::None
        }
    }

    /// Toggles the overlay from the global hotkey or header button.
    /// No-op when VALORANT is not in Windowed Fullscreen (unless closing an already visible window).
    pub fn toggle_manual(&mut self) -> OverlayEffect {
        if self.visible {
            self.visible = false;
            OverlayEffect::Hide
        } else if self.supported {
            self.visible = true;
            OverlayEffect::Show
        } else {
            OverlayEffect::None
        }
    }

    /// Hides the overlay (e.g. close button or external window dismissal).
    pub fn dismiss(&mut self) -> OverlayEffect {
        if self.visible {
            self.visible = false;
            OverlayEffect::Hide
        } else {
            OverlayEffect::None
        }
    }

    /// Enables or disables automatic Agent Select / Loading Screen pop-ups.
    pub fn toggle_auto_enabled(&mut self) {
        self.auto_enabled = !self.auto_enabled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_shows_in_select_and_loading_screen_and_never_auto_closes() {
        let mut s = OverlayState::new();
        assert!(s.auto_enabled());
        assert!(s.supported());
        assert!(!s.visible());

        // Enter Agent Select -> auto-show.
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::Show);
        assert!(s.visible());

        // Stays open across Agent Select ticks, Live loading, score changes, and menus.
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);
        assert_eq!(
            s.on_game_update(Phase::Live, Some([0, 0])),
            OverlayEffect::None
        );
        assert_eq!(
            s.on_game_update(Phase::Live, Some([1, 0])),
            OverlayEffect::None
        );
        assert_eq!(s.on_game_update(Phase::Waiting, None), OverlayEffect::None);
        assert!(s.visible());

        // User dismisses it, then entering Live loading screen auto-shows again.
        assert_eq!(s.dismiss(), OverlayEffect::Hide);
        assert!(!s.visible());
        assert_eq!(
            s.on_game_update(Phase::Live, Some([0, 0])),
            OverlayEffect::Show
        );
        assert!(s.visible());
    }

    #[test]
    fn mid_match_launch_does_not_auto_popup_and_manual_toggle_always_works() {
        let mut s = OverlayState::new();
        assert_eq!(
            s.on_game_update(Phase::Live, Some([4, 3])),
            OverlayEffect::None
        );
        assert!(!s.visible());

        // Disable auto-show; phase transitions stay quiet, manual hotkey still toggles.
        s.toggle_auto_enabled();
        assert!(!s.auto_enabled());
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);
        assert_eq!(
            s.on_game_update(Phase::Live, Some([0, 0])),
            OverlayEffect::None
        );

        assert_eq!(s.toggle_manual(), OverlayEffect::Show);
        assert!(s.visible());
        assert_eq!(s.toggle_manual(), OverlayEffect::Hide);
        assert!(!s.visible());
    }

    #[test]
    fn non_windowed_fullscreen_modes_disable_and_hide_overlay() {
        let mut s = OverlayState::new();
        assert_eq!(s.toggle_manual(), OverlayEffect::Show);
        assert!(s.visible());

        // Switching VALORANT to FullScreen immediately hides and blocks overlay.
        assert_eq!(
            s.on_display_mode(DisplayMode::Fullscreen),
            OverlayEffect::Hide
        );
        assert!(!s.supported());
        assert!(!s.visible());
        assert_eq!(s.toggle_manual(), OverlayEffect::None);
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);

        // Switching back to Windowed Fullscreen re-enables both manual and auto overlay.
        assert_eq!(
            s.on_display_mode(DisplayMode::WindowedFullscreen),
            OverlayEffect::None
        );
        assert!(s.supported());
        assert_eq!(s.toggle_manual(), OverlayEffect::Show);
        assert!(s.visible());

        // Switching VALORANT to Windowed also immediately hides and blocks overlay.
        assert_eq!(
            s.on_display_mode(DisplayMode::Windowed),
            OverlayEffect::Hide
        );
        assert!(!s.supported());
        assert!(!s.visible());
        assert_eq!(s.toggle_manual(), OverlayEffect::None);
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);
    }
}
