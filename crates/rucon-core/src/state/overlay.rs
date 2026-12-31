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
/// Windowed Fullscreen display-mode gating, VALORANT connection & focus gating,
/// and manual global hotkey toggles.
/// The overlay never auto-closes on its own except when VALORANT leaves Windowed
/// Fullscreen, loses foreground focus, or disconnects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayState {
    auto_enabled: bool,
    supported: bool,
    connected: bool,
    game_focused: bool,
    desired_visible: bool,
    /// True when `desired_visible` was armed automatically while tabbed out and
    /// has not yet been shown to the user (so a dodged match returning to menus
    /// cancels it instead of popping an empty overlay on tab-back).
    unshown_auto: bool,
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
            connected: false,
            game_focused: false,
            desired_visible: false,
            unshown_auto: false,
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
    pub const fn connected(&self) -> bool {
        self.connected
    }

    #[must_use]
    pub const fn game_focused(&self) -> bool {
        self.game_focused
    }

    /// Returns `true` when the overlay and global shortcut are permitted to be active:
    /// VALORANT must be connected, focused in the foreground, and in Windowed Fullscreen.
    #[must_use]
    pub const fn can_display(&self) -> bool {
        self.supported && self.connected && self.game_focused
    }

    /// Returns `true` when the overlay is either currently shown or armed to appear
    /// as soon as VALORANT gains focus.
    #[must_use]
    pub const fn armed(&self) -> bool {
        self.desired_visible && self.supported && self.connected
    }

    /// Returns `true` when the overlay popup should currently be visible on screen.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.desired_visible && self.can_display()
    }

    /// Updates whether the Riot Client / VALORANT session is connected.
    /// Disconnecting immediately hides the overlay and clears pending visibility.
    pub fn on_connection(&mut self, connected: bool) -> OverlayEffect {
        if self.connected == connected {
            return OverlayEffect::None;
        }
        let was_shown = self.visible();
        self.connected = connected;
        if !connected {
            self.desired_visible = false;
            self.unshown_auto = false;
            self.game_focused = false;
            self.last_phase = Phase::Waiting;
        }
        if was_shown && !self.visible() {
            OverlayEffect::Hide
        } else {
            OverlayEffect::None
        }
    }

    /// Updates whether VALORANT (or the active overlay itself) has foreground focus.
    /// Tabbing out hides the popup temporarily; tabbing back restores it if still active.
    pub fn on_game_focus(&mut self, focused: bool) -> OverlayEffect {
        if !self.connected {
            self.game_focused = false;
            return OverlayEffect::None;
        }
        if self.game_focused == focused {
            return OverlayEffect::None;
        }
        let was_shown = self.visible();
        self.game_focused = focused;
        let now_shown = self.visible();
        if now_shown {
            self.unshown_auto = false;
        }
        match (was_shown, now_shown) {
            (false, true) => OverlayEffect::Show,
            (true, false) => OverlayEffect::Hide,
            _ => OverlayEffect::None,
        }
    }

    /// Updates whether the current VALORANT display mode supports an external overlay.
    /// Immediately closes any open overlay when switching to FullScreen or Windowed.
    pub fn on_display_mode(&mut self, mode: DisplayMode) -> OverlayEffect {
        let supported = mode.supports_overlay();
        if self.supported == supported {
            return OverlayEffect::None;
        }
        let was_shown = self.visible();
        self.supported = supported;
        if !supported {
            self.desired_visible = false;
            self.unshown_auto = false;
        }
        if was_shown && !self.visible() {
            OverlayEffect::Hide
        } else {
            OverlayEffect::None
        }
    }

    /// Evaluates a match snapshot update and opens the overlay automatically when
    /// entering Agent Select or the match loading screen (if supported, connected,
    /// and `auto_enabled`). If VALORANT is currently tabbed out, it stays hidden
    /// until focus returns (and cancels if a dodged match returns to menus first).
    pub fn on_game_update(&mut self, phase: Phase, score: Option<[u16; 2]>) -> OverlayEffect {
        if !self.connected {
            self.last_phase = Phase::Waiting;
            return OverlayEffect::None;
        }
        let prev_phase = self.last_phase;
        self.last_phase = phase;

        if phase == Phase::Waiting && self.unshown_auto {
            self.desired_visible = false;
            self.unshown_auto = false;
        }

        if !self.supported || !self.auto_enabled || phase == prev_phase {
            return OverlayEffect::None;
        }

        let should_open = match phase {
            Phase::Select => true,
            // Auto-show on Agent Select -> Live or a fresh loading screen (0-0 / None).
            // Avoids popping over gameplay if launched mid-match with rounds already played.
            Phase::Live => prev_phase == Phase::Select || score.is_none_or(|s| s == [0, 0]),
            Phase::Waiting => false,
        };

        if should_open && !self.desired_visible {
            self.desired_visible = true;
            if self.can_display() {
                self.unshown_auto = false;
                return OverlayEffect::Show;
            }
            self.unshown_auto = true;
        }
        OverlayEffect::None
    }

    /// Toggles the overlay from the global hotkey (active only while VALORANT is focused)
    /// or from the desktop header/tray button (arms/disarms while connected & supported,
    /// displaying only once VALORANT has focus).
    pub fn toggle_manual(&mut self) -> OverlayEffect {
        if !self.supported || !self.connected {
            return OverlayEffect::None;
        }
        let was_shown = self.visible();
        self.desired_visible = !self.desired_visible;
        self.unshown_auto = false;
        match (was_shown, self.visible()) {
            (false, true) => OverlayEffect::Show,
            (true, false) => OverlayEffect::Hide,
            _ => OverlayEffect::None,
        }
    }

    /// Hides the overlay (e.g. close button or external window dismissal).
    pub fn dismiss(&mut self) -> OverlayEffect {
        let was_shown = self.visible();
        self.desired_visible = false;
        self.unshown_auto = false;
        if was_shown {
            OverlayEffect::Hide
        } else {
            OverlayEffect::None
        }
    }

    /// Enables or disables automatic Agent Select / Loading Screen pop-ups.
    pub fn toggle_auto_enabled(&mut self) {
        self.auto_enabled = !self.auto_enabled;
        if !self.auto_enabled && self.unshown_auto {
            self.desired_visible = false;
            self.unshown_auto = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focused_state() -> OverlayState {
        let mut s = OverlayState::new();
        assert_eq!(s.on_connection(true), OverlayEffect::None);
        assert_eq!(s.on_game_focus(true), OverlayEffect::None);
        s
    }

    #[test]
    fn auto_shows_in_select_and_loading_screen_and_never_auto_closes() {
        let mut s = focused_state();
        assert!(s.auto_enabled());
        assert!(s.supported());
        assert!(s.can_display());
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
    fn mid_match_launch_and_large_scores_do_not_auto_popup_and_manual_toggle_works() {
        let mut s = focused_state();
        assert_eq!(
            s.on_game_update(Phase::Live, Some([4, 3])),
            OverlayEffect::None
        );
        assert!(!s.visible());

        // Regression test: u16 wrapping sum (32768 + 32768 == 0 mod 2^16) must not trigger auto-open.
        assert_eq!(s.on_game_update(Phase::Waiting, None), OverlayEffect::None);
        assert_eq!(
            s.on_game_update(Phase::Live, Some([32_768, 32_768])),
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
    fn overlay_requires_connected_and_focused_valorant_and_hides_when_tabbed_out() {
        let mut s = OverlayState::new();
        assert!(!s.can_display());
        assert!(!s.armed());
        assert_eq!(s.toggle_manual(), OverlayEffect::None);
        assert_eq!(s.on_game_focus(true), OverlayEffect::None);
        assert!(!s.game_focused());
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);

        // Connected but tabbed out -> stays hidden; focusing VALORANT reveals armed Select overlay.
        assert_eq!(s.on_connection(true), OverlayEffect::None);
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);
        assert!(!s.visible());
        assert!(s.armed());
        // Manual toggle while tabbed out disarms and re-arms without popping over other apps.
        assert_eq!(s.toggle_manual(), OverlayEffect::None);
        assert!(!s.armed());
        assert_eq!(s.toggle_manual(), OverlayEffect::None);
        assert!(s.armed());
        assert_eq!(s.on_game_focus(true), OverlayEffect::Show);
        assert!(s.visible());

        // Tabbing out hides immediately; tabbing back restores.
        assert_eq!(s.on_game_focus(false), OverlayEffect::Hide);
        assert!(!s.visible());
        assert!(s.armed());
        assert_eq!(s.on_game_focus(true), OverlayEffect::Show);
        assert!(s.visible());

        // Manual toggle off persists across tab-out/tab-in.
        assert_eq!(s.toggle_manual(), OverlayEffect::Hide);
        assert_eq!(s.on_game_focus(false), OverlayEffect::None);
        assert_eq!(s.on_game_focus(true), OverlayEffect::None);
        assert!(!s.visible());

        // Disconnect hides an active overlay and clears pending visibility.
        assert_eq!(s.toggle_manual(), OverlayEffect::Show);
        assert_eq!(s.on_connection(false), OverlayEffect::Hide);
        assert!(!s.visible());
        assert!(!s.armed());
        assert_eq!(s.on_connection(true), OverlayEffect::None);
        assert_eq!(s.on_game_focus(true), OverlayEffect::None);
        assert!(!s.visible());
    }

    #[test]
    fn dodged_match_or_disabling_auto_cancels_unshown_auto_open_while_tabbed_out() {
        let mut s = OverlayState::new();
        assert_eq!(s.on_connection(true), OverlayEffect::None);

        // Agent Select while tabbed out arms auto-open, then dodged back to menus cancels it.
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);
        assert!(s.armed());
        assert_eq!(s.on_game_update(Phase::Waiting, None), OverlayEffect::None);
        assert!(!s.armed());
        assert_eq!(s.on_game_focus(true), OverlayEffect::None);
        assert!(!s.visible());

        // Disabling auto-show while an unshown auto-open is pending also cancels it.
        assert_eq!(s.on_game_focus(false), OverlayEffect::None);
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);
        assert!(s.armed());
        s.toggle_auto_enabled();
        assert!(!s.armed());
        assert_eq!(s.on_game_focus(true), OverlayEffect::None);
        assert!(!s.visible());
    }

    #[test]
    fn non_windowed_fullscreen_modes_disable_and_hide_overlay() {
        let mut s = focused_state();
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
