//! Pure overlay visibility & auto-hide state machine (zero IO / UI dependencies).

use crate::domain::Phase;

/// Side effect the presentation layer should apply after an overlay state transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayEffect {
    None,
    /// Open or keep the overlay open and arm the auto-hide timer for this `generation`.
    ShowAuto(u64),
    /// Open or keep the overlay open indefinitely until the user toggles/dismisses it.
    ShowManual,
    /// Close the overlay window and cancel any pending auto-hide timer.
    Hide,
}

/// Coordinates automatic overlay pop-ups (Agent Select + Match Loading screen),
/// 20-second auto-hide timers, and manual global hotkey toggles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayState {
    auto_enabled: bool,
    visible: bool,
    auto_hide_armed: bool,
    generation: u64,
    last_phase: Phase,
    last_score: Option<[u16; 2]>,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayState {
    pub const fn new() -> Self {
        Self {
            auto_enabled: true,
            visible: false,
            auto_hide_armed: false,
            generation: 0,
            last_phase: Phase::Waiting,
            last_score: None,
        }
    }

    pub const fn auto_enabled(&self) -> bool {
        self.auto_enabled
    }

    pub const fn visible(&self) -> bool {
        self.visible
    }

    pub const fn auto_hide_armed(&self) -> bool {
        self.auto_hide_armed
    }

    /// Evaluates a match snapshot update and returns whether the overlay should
    /// automatically open (for Agent Select or Match Loading) or auto-hide.
    pub fn on_game_update(&mut self, phase: Phase, score: Option<[u16; 2]>) -> OverlayEffect {
        let prev_phase = self.last_phase;
        let prev_score = self.last_score;
        self.last_phase = phase;
        self.last_score = score;

        if phase != prev_phase {
            match phase {
                Phase::Select if self.auto_enabled => return self.show_auto(),
                Phase::Live if self.auto_enabled => {
                    // Auto-show on Agent Select -> Live or fresh loading screen (0-0 / None).
                    // Avoids popping over gameplay if launched mid-match with rounds already played.
                    let is_loading_in =
                        prev_phase == Phase::Select || score.is_none_or(|[a, b]| a + b == 0);
                    if is_loading_in {
                        return self.show_auto();
                    }
                }
                Phase::Waiting if self.visible && self.auto_hide_armed => {
                    return self.hide();
                }
                _ => {}
            }
            return OverlayEffect::None;
        }

        // Once round 1 completes (score moves past 0-0), dismiss an auto-shown loading overlay.
        if phase == Phase::Live
            && self.visible
            && self.auto_hide_armed
            && prev_score.is_none_or(|[a, b]| a + b == 0)
            && score.is_some_and(|[a, b]| a + b > 0)
        {
            return self.hide();
        }

        OverlayEffect::None
    }

    /// Toggles the overlay from the global hotkey or header button.
    /// Manual toggles stay visible until dismissed and cancel any pending auto-hide timer.
    pub fn toggle_manual(&mut self) -> OverlayEffect {
        if self.visible {
            self.hide()
        } else {
            self.visible = true;
            self.auto_hide_armed = false;
            self.generation = self.generation.wrapping_add(1);
            OverlayEffect::ShowManual
        }
    }

    /// Hides the overlay (e.g. close button or external window dismissal).
    pub fn dismiss(&mut self) -> OverlayEffect {
        if self.visible {
            self.hide()
        } else {
            self.auto_hide_armed = false;
            OverlayEffect::None
        }
    }

    /// Called when an auto-hide timer expires. Ignores stale generations or manual views.
    pub fn on_auto_hide_timeout(&mut self, generation: u64) -> OverlayEffect {
        if self.visible && self.auto_hide_armed && self.generation == generation {
            self.hide()
        } else {
            OverlayEffect::None
        }
    }

    /// Enables or disables automatic Agent Select / Loading Screen pop-ups.
    pub fn toggle_auto_enabled(&mut self) -> OverlayEffect {
        self.auto_enabled = !self.auto_enabled;
        if !self.auto_enabled && self.visible && self.auto_hide_armed {
            self.hide()
        } else {
            OverlayEffect::None
        }
    }

    fn show_auto(&mut self) -> OverlayEffect {
        self.visible = true;
        self.auto_hide_armed = true;
        self.generation = self.generation.wrapping_add(1);
        OverlayEffect::ShowAuto(self.generation)
    }

    fn hide(&mut self) -> OverlayEffect {
        self.visible = false;
        self.auto_hide_armed = false;
        self.generation = self.generation.wrapping_add(1);
        OverlayEffect::Hide
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_shows_in_select_and_loading_screen_and_respects_generation_timeouts() {
        let mut s = OverlayState::new();
        assert!(s.auto_enabled());
        assert!(!s.visible());

        // Enter Agent Select -> auto-show gen 1.
        assert_eq!(
            s.on_game_update(Phase::Select, None),
            OverlayEffect::ShowAuto(1)
        );
        assert!(s.visible() && s.auto_hide_armed());

        // Subsequent ticks in Agent Select do not re-trigger.
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);

        // Transition to Live loading screen -> refreshes auto-show timer to gen 2.
        assert_eq!(
            s.on_game_update(Phase::Live, Some([0, 0])),
            OverlayEffect::ShowAuto(2)
        );

        // Stale gen 1 timer is ignored.
        assert_eq!(s.on_auto_hide_timeout(1), OverlayEffect::None);
        assert!(s.visible());

        // Current gen 2 timer hides cleanly.
        assert_eq!(s.on_auto_hide_timeout(2), OverlayEffect::Hide);
        assert!(!s.visible());
    }

    #[test]
    fn auto_shown_loading_overlay_hides_when_round_one_scores_or_match_ends() {
        let mut s = OverlayState::new();
        assert_eq!(
            s.on_game_update(Phase::Live, Some([0, 0])),
            OverlayEffect::ShowAuto(1)
        );
        assert_eq!(
            s.on_game_update(Phase::Live, Some([1, 0])),
            OverlayEffect::Hide
        );
        assert!(!s.visible());

        // Launching mid-match (score already > 0) does not auto-popup over gameplay.
        let mut mid = OverlayState::new();
        assert_eq!(
            mid.on_game_update(Phase::Live, Some([4, 3])),
            OverlayEffect::None
        );
        assert!(!mid.visible());

        // Returning to menus hides an auto-shown select overlay.
        assert_eq!(
            mid.on_game_update(Phase::Select, None),
            OverlayEffect::ShowAuto(1)
        );
        assert_eq!(
            mid.on_game_update(Phase::Waiting, None),
            OverlayEffect::Hide
        );
    }

    #[test]
    fn manual_hotkey_toggle_stays_open_across_timers_and_works_when_auto_disabled() {
        let mut s = OverlayState::new();
        assert_eq!(s.toggle_auto_enabled(), OverlayEffect::None);
        assert!(!s.auto_enabled());

        // Phase changes no longer auto-show.
        assert_eq!(s.on_game_update(Phase::Select, None), OverlayEffect::None);
        assert_eq!(
            s.on_game_update(Phase::Live, Some([0, 0])),
            OverlayEffect::None
        );

        // Manual hotkey toggles on indefinitely.
        assert_eq!(s.toggle_manual(), OverlayEffect::ShowManual);
        assert!(s.visible() && !s.auto_hide_armed());

        // Score changes or returning to menus do NOT dismiss a manual overlay.
        assert_eq!(
            s.on_game_update(Phase::Live, Some([1, 0])),
            OverlayEffect::None
        );
        assert_eq!(s.on_game_update(Phase::Waiting, None), OverlayEffect::None);
        assert!(s.visible());

        // Pressing hotkey again hides it.
        assert_eq!(s.toggle_manual(), OverlayEffect::Hide);
        assert!(!s.visible());
    }
}
