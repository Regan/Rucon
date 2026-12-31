//! Shared reactive GPUI entity coordinating `Tracker`, `OverlayState`,
//! background `MatchEvents`, `MatchCommands`, and the global overlay hotkey.

use crate::{
    hotkey::{self, GlobalHotkey},
    ui::{overlay::OverlayWindow, theme::layout},
};
use gpui::{prelude::*, *};
use rucon_core::{
    Action, MatchCommands, MatchEvents, OverlayEffect, OverlayState, Tracker, Update,
};

pub(crate) struct AppStore {
    tracker: Tracker,
    overlay: OverlayState,
    commands: Box<dyn MatchCommands>,
    overlay_window: Option<WindowHandle<OverlayWindow>>,
    hotkey: Option<GlobalHotkey>,
    _events_task: Task<()>,
    _hotkey_task: Option<Task<()>>,
    opening_overlay: bool,
}

impl AppStore {
    pub(crate) fn new(
        tracker: Tracker,
        mut events: impl MatchEvents,
        commands: impl MatchCommands,
        cx: &mut Context<Self>,
    ) -> Self {
        let hotkey = GlobalHotkey::new();
        let events_task = cx.spawn(async move |this, cx| {
            loop {
                let (next_events, update) = cx
                    .background_executor()
                    .spawn(async move {
                        let update = events.next_update();
                        (events, update)
                    })
                    .await;
                events = next_events;
                let Some(update) = update else {
                    break;
                };
                let alive = this.update(cx, |store, cx| store.receive_update(update, cx));
                if alive.is_err() {
                    break;
                }
            }
        });

        let hotkey_task = hotkey.as_ref().map(|_| {
            cx.spawn(async move |this, cx| {
                loop {
                    let pressed_id = cx
                        .background_executor()
                        .spawn(async move { hotkey::wait_for_press() })
                        .await;
                    let Some(pressed_id) = pressed_id else {
                        break;
                    };
                    let alive = this.update(cx, |store, cx| {
                        if store.overlay.supported()
                            && store.hotkey.as_ref().and_then(GlobalHotkey::active_id)
                                == Some(pressed_id)
                        {
                            store.toggle_overlay(cx);
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
        });

        Self {
            tracker,
            overlay: OverlayState::new(),
            commands: Box::new(commands),
            overlay_window: None,
            hotkey,
            _events_task: events_task,
            _hotkey_task: hotkey_task,
            opening_overlay: false,
        }
    }

    fn receive_update(&mut self, update: Update, cx: &mut Context<Self>) {
        let prev_supported = self.overlay.supported();
        let previous = self.tracker.main_revision();
        let roster = self.tracker.roster_revision();
        self.tracker.receive(update);
        let mode_effect = self.overlay.on_display_mode(self.tracker.display_mode());
        self.apply_overlay_effect(mode_effect, cx);
        let hotkey_changed = self.sync_hotkey();
        let game = self.tracker.game();
        let game_effect = self.overlay.on_game_update(game.phase, game.score);
        self.apply_overlay_effect(game_effect, cx);
        if previous != self.tracker.main_revision()
            || (self.overlay.visible() && roster != self.tracker.roster_revision())
            || prev_supported != self.overlay.supported()
            || hotkey_changed
            || mode_effect != OverlayEffect::None
            || game_effect != OverlayEffect::None
        {
            cx.notify();
        }
    }

    pub(crate) fn tracker(&self) -> &Tracker {
        &self.tracker
    }

    pub(crate) const fn overlay(&self) -> &OverlayState {
        &self.overlay
    }

    pub(crate) fn main_key(&self) -> (u64, bool, bool, Option<&'static str>) {
        (
            self.tracker.main_revision(),
            self.overlay.visible(),
            self.overlay.auto_enabled(),
            self.hotkey_label(),
        )
    }

    pub(crate) fn overlay_key(&self) -> (u64, Option<&'static str>) {
        (self.tracker.roster_revision(), self.hotkey_label())
    }

    pub(crate) fn hotkey_label(&self) -> Option<&'static str> {
        self.hotkey.as_ref().and_then(GlobalHotkey::label)
    }

    fn sync_hotkey(&mut self) -> bool {
        let enabled = self.overlay.supported();
        self.hotkey
            .as_mut()
            .is_some_and(|hk| hk.set_enabled(enabled))
    }

    pub(crate) fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        if let Action::OpenMatch(ref match_id) = action {
            self.commands.request_match_ranks(match_id);
        }
        self.tracker.dispatch(action);
        cx.notify();
    }

    pub(crate) fn request_history(&self) {
        self.commands.request_history();
    }

    pub(crate) fn toggle_overlay(&mut self, cx: &mut Context<Self>) {
        let effect = self.overlay.toggle_manual();
        self.apply_overlay_effect(effect, cx);
        cx.notify();
    }

    /// The popup is already closing, either from its own button or a native close.
    pub(crate) fn on_overlay_closed(&mut self, cx: &mut Context<Self>) {
        self.overlay_window = None;
        let _ = self.overlay.dismiss();
        cx.notify();
    }

    pub(crate) fn toggle_auto_overlay(&mut self, cx: &mut Context<Self>) {
        self.overlay.toggle_auto_enabled();
        cx.notify();
    }

    /// Closes any open overlay window and unregisters the global hotkey on exit.
    pub(crate) fn shutdown_overlay(&mut self, cx: &mut Context<Self>) {
        if let Some(hk) = self.hotkey.as_mut() {
            hk.set_enabled(false);
        }
        let _ = self.overlay.dismiss();
        self.close_overlay_window(cx);
    }

    fn apply_overlay_effect(&mut self, effect: OverlayEffect, cx: &mut Context<Self>) {
        match effect {
            OverlayEffect::None => {}
            OverlayEffect::Show => self.open_overlay_window(cx),
            OverlayEffect::Hide => self.close_overlay_window(cx),
        }
    }

    fn open_overlay_window(&mut self, cx: &mut Context<Self>) {
        if self.overlay_window.is_some() || self.opening_overlay {
            return;
        }
        self.opening_overlay = true;
        let (width, height) = layout::overlay_size(&self.tracker);
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let store = cx.entity();
        let initial_height = height as u32;
        let open_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                focus: false,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: true,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| OverlayWindow::new(store, initial_height, window, cx)),
        );
        cx.spawn(async move |this, cx| {
            let result = open_task.await;
            let _ = this.update(cx, |store, cx| {
                store.opening_overlay = false;
                if let Ok(handle) = result {
                    if store.overlay.visible() {
                        store.overlay_window = Some(handle);
                    } else {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
            });
        })
        .detach();
    }

    fn close_overlay_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.overlay_window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AppStore;
    use crate::ui::{TrackerWindow, layout};
    use gpui::{
        AppContext, Entity, KeyUpEvent, Keystroke, Modifiers, Task, TestAppContext,
        VisualTestContext, WindowHandle, point, px, size,
    };
    use rucon_core::{
        Action, DisplayMode, HistoryEntry, HistoryState, MatchCommands, OverlayState, Tab, Tracker,
        Update,
    };

    struct NoCommands;
    impl MatchCommands for NoCommands {}

    fn open_tracker(cx: &mut TestAppContext) -> (Entity<AppStore>, WindowHandle<TrackerWindow>) {
        // Exercise the actual windows without a live session or a system-wide hotkey.
        let store = cx.new(|_| AppStore {
            tracker: Tracker::default(),
            overlay: OverlayState::new(),
            commands: Box::new(NoCommands),
            overlay_window: None,
            hotkey: None,
            _events_task: Task::ready(()),
            _hotkey_task: None,
            opening_overlay: false,
        });
        let height = store.read_with(cx, |s, _| layout::window_height(s.tracker()));
        let main = cx.open_window(size(px(layout::WINDOW_WIDTH), px(height)), |window, cx| {
            TrackerWindow::new(store.clone(), height as u32, window, cx)
        });
        (store, main)
    }

    fn open_history(
        cx: &mut TestAppContext,
    ) -> (Entity<AppStore>, WindowHandle<TrackerWindow>, f32) {
        let (store, main) = open_tracker(cx);
        let entries = (1..=12)
            .map(|i| {
                HistoryEntry {
                    match_id: i.to_string(),
                    ..Default::default()
                }
                .into()
            })
            .collect::<Vec<_>>();
        let height = store.update(cx, |s, cx| {
            s.tracker.receive(Update {
                history: HistoryState::Loading(entries[..10].to_vec()).into(),
                ..Default::default()
            });
            s.dispatch(Action::SetTab(Tab::History), cx);
            let height = layout::window_height(s.tracker());
            s.tracker.receive(Update {
                history: HistoryState::Ready(entries).into(),
                ..Default::default()
            });
            assert_eq!(layout::window_height(s.tracker()), height);
            height
        });
        let view = VisualTestContext::from_window(main.into(), cx);
        view.simulate_resize(size(px(layout::WINDOW_WIDTH), px(height)));
        view.run_until_parked();
        (store, main, height)
    }

    #[gpui::test]
    fn history_scrollbar_drags_outside_the_track_and_jumps_back_on_click(cx: &mut TestAppContext) {
        let (store, main, height) = open_history(cx);
        let mut view = VisualTestContext::from_window(main.into(), cx);
        let top = layout::HEADER_HEIGHT + layout::HEADING_HEIGHT;
        let start = point(px(layout::WINDOW_WIDTH - 12.), px(top + 14.));
        let end = point(px(layout::WINDOW_WIDTH - 60.), px(top + 200.));
        let left = gpui::MouseButton::Left;
        let modifiers = Modifiers::default();
        view.simulate_mouse_down(start, left, modifiers);
        view.simulate_mouse_move(end, left, modifiers);
        view.simulate_mouse_up(end, left, modifiers);
        let bottom = point(px(130.), px(height - layout::HISTORY_BOTTOM_PAD - 8.));
        view.simulate_click(bottom, modifiers);
        store.read_with(cx, |s, _| {
            assert_eq!(s.tracker().selected_match(), Some("12"));
        });
        view.simulate_click(point(px(54.), px(top - 28.)), modifiers);
        view.simulate_click(start, modifiers);
        view.simulate_click(bottom, modifiers);
        store.read_with(cx, |s, _| {
            assert_eq!(s.tracker().selected_match(), Some("10"));
        });
    }

    #[gpui::test]
    fn history_shows_ten_rows_and_keeps_its_scroll_position_after_back(cx: &mut TestAppContext) {
        let (store, main, height) = open_history(cx);
        let mut view = VisualTestContext::from_window(main.into(), cx);
        let last_row = point(px(130.), px(height - layout::HISTORY_BOTTOM_PAD - 4.));
        let back = point(
            px(54.),
            px(layout::HEADER_HEIGHT + layout::HEADING_HEIGHT / 2.),
        );
        for expected in ["10", "12", "12"] {
            view.simulate_click(last_row, Modifiers::default());
            store.read_with(cx, |s, _| {
                assert_eq!(s.tracker().selected_match(), Some(expected));
            });
            view.simulate_click(back, Modifiers::default());
            store.read_with(cx, |s, _| assert_eq!(s.tracker().selected_match(), None));
            if expected == "10" {
                view.simulate_event(gpui::ScrollEvent {
                    position: last_row,
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-500.))),
                    modifiers: Modifiers::default(),
                    touch_phase: gpui::TouchPhase::Moved,
                    source: gpui::ScrollSource::Pointer,
                });
                view.run_until_parked();
            }
        }
    }

    #[gpui::test]
    fn overlay_survives_loading_and_recovers_after_restricted_display_modes(
        cx: &mut TestAppContext,
    ) {
        use rucon_core::{Match, Phase};
        let (store, _main) = open_tracker(cx);
        let send = |cx: &mut TestAppContext, display_mode, phase, score| {
            store.update(cx, |s, cx| {
                s.receive_update(
                    Update {
                        display_mode,
                        game: Match {
                            phase,
                            score,
                            ..Default::default()
                        }
                        .into(),
                        ..Default::default()
                    },
                    cx,
                );
            });
            cx.run_until_parked();
        };
        let borderless = DisplayMode::WindowedFullscreen;
        send(cx, borderless, Phase::Select, None);
        let popup = store.read_with(cx, |s, _| s.overlay_window.unwrap());
        for score in [[0, 0], [1, 0], [4, 3]] {
            send(cx, borderless, Phase::Live, Some(score));
            assert!(cx.windows().contains(&popup.into()));
        }
        for blocked in [DisplayMode::Fullscreen, DisplayMode::Windowed] {
            send(cx, blocked, Phase::Live, Some([4, 3]));
            store.update(cx, AppStore::toggle_overlay);
            cx.run_until_parked();
            assert_eq!(cx.windows().len(), 1);
            assert!(!store.read_with(cx, |s, _| s.overlay.supported()));
            send(cx, borderless, Phase::Live, Some([4, 3]));
            assert!(store.read_with(cx, |s, _| s.overlay.supported()));
            store.update(cx, AppStore::toggle_overlay);
            cx.run_until_parked();
            assert_eq!(cx.windows().len(), 2);
        }
    }

    #[gpui::test]
    fn restoring_main_window_renders_the_latest_warning_and_close_target(cx: &mut TestAppContext) {
        let (store, main) = open_tracker(cx);
        let mut view = VisualTestContext::from_window(main.into(), cx);
        view.simulate_visibility_change(gpui::WindowVisibility::Hidden);
        view.run_until_parked();
        for display_mode in [DisplayMode::WindowedFullscreen, DisplayMode::Windowed] {
            store.update(cx, |s, cx| {
                s.receive_update(
                    Update {
                        display_mode,
                        ..Default::default()
                    },
                    cx,
                );
            });
            view.run_until_parked();
        }
        assert!(store.read_with(cx, |s, _| s.tracker.show_display_warning()));
        view.simulate_visibility_change(gpui::WindowVisibility::Visible);
        view.run_until_parked();
        let close = point(
            px(layout::WINDOW_WIDTH - 37.),
            px(layout::HEADER_HEIGHT + layout::BANNER_HEIGHT / 2.),
        );
        view.simulate_click(close, Modifiers::default());
        assert!(!store.read_with(cx, |s, _| s.tracker.show_display_warning()));
    }

    #[gpui::test]
    fn clicking_warning_close_reclaims_height_without_enabling_the_overlay(
        cx: &mut TestAppContext,
    ) {
        let (store, main) = open_tracker(cx);
        let mut view = VisualTestContext::from_window(main.into(), cx);
        let initial = store.read_with(cx, |s, _| layout::window_height(s.tracker()));
        store.update(cx, |s, cx| {
            s.tracker.receive(Update {
                display_mode: DisplayMode::Windowed,
                ..Default::default()
            });
            s.overlay.on_display_mode(s.tracker.display_mode());
            cx.notify();
        });
        view.run_until_parked();
        store.read_with(cx, |s, _| {
            assert_eq!(
                layout::window_height(s.tracker()),
                initial + layout::BANNER_HEIGHT
            );
        });
        let close = point(
            px(layout::WINDOW_WIDTH - 37.),
            px(layout::HEADER_HEIGHT + layout::BANNER_HEIGHT / 2.),
        );
        view.simulate_click(close, Modifiers::default());
        store.read_with(cx, |s, _| {
            assert!(!s.tracker.show_display_warning());
            assert!(!s.overlay.supported());
            assert_eq!(layout::window_height(s.tracker()), initial);
        });
        assert_eq!(cx.windows(), vec![main.into()]);
    }

    #[gpui::test]
    fn auto_show_switch_toggles_without_opening_the_popup(cx: &mut TestAppContext) {
        let (store, main) = open_tracker(cx);
        let mut view = VisualTestContext::from_window(main.into(), cx);
        let enabled = || store.read_with(cx, |s, _| s.overlay.auto_enabled());
        assert!(enabled());
        view.update(gpui::Window::focus_next);
        view.simulate_keystrokes("space");
        view.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("space").unwrap(),
        });
        assert!(!enabled());
        let label = point(
            px(layout::WINDOW_WIDTH - 210.),
            px(layout::HEADER_HEIGHT / 2.),
        );
        view.simulate_click(label, Modifiers::default());
        assert!(enabled());
        assert_eq!(cx.windows(), vec![main.into()]);
    }

    #[gpui::test]
    fn close_button_removes_only_the_popup_and_allows_reopening(cx: &mut TestAppContext) {
        let (store, main) = open_tracker(cx);
        for _ in 0..2 {
            store.update(cx, AppStore::toggle_overlay);
            cx.run_until_parked();
            let handle = store.read_with(cx, |s, _| s.overlay_window.unwrap());
            assert_eq!(cx.windows().len(), 2);
            let mut popup = VisualTestContext::from_window(handle.into(), cx);
            // Click inside the rightmost header button, past the 18 px outer padding.
            let close = point(
                px(layout::OVERLAY_WIDTH - 32.),
                px(layout::OVERLAY_HEADER_HEIGHT / 2.),
            );
            popup.simulate_click(close, Modifiers::default());
            assert_eq!(cx.windows(), vec![main.into()]);
            store.read_with(cx, |s, _| {
                assert!(!s.overlay.visible());
                assert!(s.overlay_window.is_none());
            });
        }
    }

    #[gpui::test]
    fn toggling_overlay_closed_mid_open_does_not_leak_popup(cx: &mut TestAppContext) {
        let (store, main) = open_tracker(cx);
        store.update(cx, |s, cx| {
            s.toggle_overlay(cx);
            s.toggle_overlay(cx);
        });
        cx.run_until_parked();
        assert_eq!(cx.windows(), vec![main.into()]);
        store.read_with(cx, |s, _| {
            assert!(!s.overlay.visible());
            assert!(!s.opening_overlay);
            assert!(s.overlay_window.is_none());
        });
    }

    #[gpui::test]
    fn resized_short_history_window_scrolls_and_selects_bottom_row(cx: &mut TestAppContext) {
        let (store, main, _) = open_history(cx);
        let mut view = VisualTestContext::from_window(main.into(), cx);
        let short_height = 440.;
        view.simulate_resize(size(px(layout::WINDOW_WIDTH), px(short_height)));
        view.run_until_parked();
        let top = layout::HEADER_HEIGHT + layout::HEADING_HEIGHT;
        let start = point(px(layout::WINDOW_WIDTH - 12.), px(top + 20.));
        let end = point(px(layout::WINDOW_WIDTH - 12.), px(short_height - 10.));
        let left = gpui::MouseButton::Left;
        let modifiers = Modifiers::default();
        view.simulate_mouse_down(start, left, modifiers);
        view.simulate_mouse_move(end, left, modifiers);
        view.simulate_mouse_up(end, left, modifiers);
        let bottom = point(px(130.), px(short_height - layout::HISTORY_BOTTOM_PAD - 8.));
        view.simulate_click(bottom, modifiers);
        store.read_with(cx, |s, _| {
            assert_eq!(s.tracker().selected_match(), Some("12"));
        });
    }
}
