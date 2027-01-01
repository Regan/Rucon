use super::AppStore;
use crate::{
    signal::EventQueue,
    ui::{TrackerWindow, theme::layout},
};
use gpui::{
    AppContext, Entity, KeyUpEvent, Keystroke, Modifiers, Task, TestAppContext, VisualTestContext,
    WindowHandle, point, px, size,
};
use rucon_core::{
    Action, Connection, DisplayMode, HistoryEntry, HistoryState, MatchCommands, OverlayState, Tab,
    Tracker, Update,
};
use std::sync::Arc;

#[cfg(windows)]
mod screenshots;

struct NoCommands;
impl MatchCommands for NoCommands {}

fn test_store(
    cx: &mut TestAppContext,
    commands: impl MatchCommands,
    want_main: bool,
    close_to_tray: bool,
) -> Entity<AppStore> {
    cx.new(|_| fixture_store(commands, want_main, close_to_tray))
}

fn fixture_store(commands: impl MatchCommands, want_main: bool, close_to_tray: bool) -> AppStore {
    AppStore {
        tracker: Tracker::default(),
        overlay: OverlayState::new(),
        commands: Box::new(commands),
        settings: None,
        main_window: None,
        opening_main: false,
        want_main,
        overlay_window: None,
        overlay_size_key: (0, 0),
        valorant_display_id: None,
        hotkey: None,
        hotkey_probe_failed: false,
        tray: None,
        close_to_tray,
        quit_on_close: false,
        focus_wake: Arc::new(EventQueue::new()),
        _events_task: Task::ready(()),
        _hotkey_task: None,
        _tray_task: None,
        _focus_task: None,
        opening_overlay: false,
        update: None,
        downloading: false,
        failed: false,
    }
}

fn open_tracker(cx: &mut TestAppContext) -> (Entity<AppStore>, WindowHandle<TrackerWindow>) {
    // Exercise the actual windows without a live session or a system-wide hotkey.
    let store = test_store(cx, NoCommands, true, false);
    let height = store.read_with(cx, |s, _| layout::window_height(s.tracker()));
    let main = cx.open_window(size(px(layout::WINDOW_WIDTH), px(height)), |window, cx| {
        TrackerWindow::new(store.clone(), height as u32, window, cx)
    });
    store.update(cx, |s, _| s.main_window = Some(main));
    (store, main)
}

fn connect_and_focus(store: &Entity<AppStore>, cx: &mut TestAppContext) {
    store.update(cx, |s, cx| {
        s.receive_update(
            Update {
                connection: Connection::Connected,
                display_mode: DisplayMode::WindowedFullscreen,
                ..Default::default()
            },
            cx,
        );
        s.on_game_focus(true, cx);
    });
    cx.run_until_parked();
}

fn open_history(cx: &mut TestAppContext) -> (Entity<AppStore>, WindowHandle<TrackerWindow>, f32) {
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
fn overlay_survives_loading_hides_on_tab_out_and_recovers_after_restricted_display_modes(
    cx: &mut TestAppContext,
) {
    use rucon_core::{Match, Phase};
    let (store, _main) = open_tracker(cx);
    connect_and_focus(&store, cx);
    let send = |cx: &mut TestAppContext, display_mode, phase, score| {
        store.update(cx, |s, cx| {
            s.receive_update(
                Update {
                    connection: Connection::Connected,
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
    assert!(store.read_with(cx, |s, _| s.overlay_window.is_some()));
    assert_eq!(cx.windows().len(), 2);
    // Transitioning Select -> Live recenters the popup without leaking windows.
    for score in [[0, 0], [1, 0], [4, 3]] {
        send(cx, borderless, Phase::Live, Some(score));
        assert_eq!(cx.windows().len(), 2);
        assert!(store.read_with(cx, |s, _| s.overlay_window.is_some()));
    }
    // Tabbing out of VALORANT hides the overlay; tabbing back restores it cleanly.
    store.update(cx, |s, cx| s.on_game_focus(false, cx));
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert!(store.read_with(cx, |s, _| !s.overlay.visible()
        && s.overlay_window.is_none()));
    store.update(cx, |s, cx| s.on_game_focus(true, cx));
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 2);
    assert!(store.read_with(cx, |s, _| s.overlay.visible() && s.overlay_window.is_some()));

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
fn clicking_warning_close_reclaims_height_without_enabling_the_overlay(cx: &mut TestAppContext) {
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
    // While disconnected, toggle-overlay is non-actionable so tab order is:
    // tab-live (1), tab-history (2), toggle-auto-overlay (3).
    for _ in 0..3 {
        view.update(gpui::Window::focus_next);
    }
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

    // In Fullscreen or Windowed mode, the Auto-show switch is disabled and ignores clicks.
    store.update(cx, |s, cx| {
        s.receive_update(
            Update {
                connection: Connection::Connected,
                display_mode: DisplayMode::Fullscreen,
                ..Default::default()
            },
            cx,
        );
    });
    view.run_until_parked();
    view.simulate_click(label, Modifiers::default());
    assert!(store.read_with(cx, |s, _| s.overlay.auto_enabled()));
}

#[gpui::test]
fn tabs_are_keyboard_focusable_and_activate_with_space(cx: &mut TestAppContext) {
    let (store, main) = open_tracker(cx);
    let mut view = VisualTestContext::from_window(main.into(), cx);
    assert_eq!(store.read_with(cx, |s, _| s.tracker().tab()), Tab::Live);
    // Focus tab-live (1) then tab-history (2).
    view.update(gpui::Window::focus_next);
    view.update(gpui::Window::focus_next);
    view.simulate_keystrokes("space");
    view.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("space").unwrap(),
    });
    assert_eq!(store.read_with(cx, |s, _| s.tracker().tab()), Tab::History);
}

#[gpui::test]
fn close_button_removes_only_the_popup_and_allows_reopening(cx: &mut TestAppContext) {
    let (store, main) = open_tracker(cx);
    connect_and_focus(&store, cx);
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
    connect_and_focus(&store, cx);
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

#[gpui::test]
fn close_to_tray_keeps_overlay_alive_and_tray_actions_reopen_window(cx: &mut TestAppContext) {
    use crate::tray::TrayAction;
    let (store, main) = open_tracker(cx);
    connect_and_focus(&store, cx);
    store.update(cx, |s, cx| {
        s.close_to_tray = true;
        s.handle_tray_action(TrayAction::ToggleOverlay, cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 2);

    // Closing the main window hides to tray while keeping the overlay open.
    store.update(cx, |s, cx| {
        s.handle_tray_action(TrayAction::ToggleWindow, cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    store.read_with(cx, |s, _| {
        assert!(s.main_window.is_none());
        assert!(s.overlay.visible());
    });

    // Clicking the tray icon reopens the main window without disturbing the overlay.
    store.update(cx, |s, cx| {
        s.handle_tray_action(TrayAction::OpenOrFocus, cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 2);
    store.read_with(cx, |s, _| {
        assert!(s.main_window.is_some());
        assert_ne!(s.main_window, Some(main));
    });

    // Auto-show toggle works directly from the tray menu.
    store.update(cx, |s, cx| {
        s.handle_tray_action(TrayAction::ToggleAutoOverlay, cx);
    });
    store.read_with(cx, |s, _| assert!(!s.overlay.auto_enabled()));
}

#[gpui::test]
fn hiding_main_window_mid_open_does_not_leak_window(cx: &mut TestAppContext) {
    let (store, main) = open_tracker(cx);
    store.update(cx, |s, cx| {
        s.close_to_tray = true;
        s.hide_main_window(cx);
        s.show_main_window(cx);
        s.hide_main_window(cx);
    });
    cx.run_until_parked();
    assert!(cx.windows().is_empty() || cx.windows() == vec![main.into()]);
    store.read_with(cx, |s, _| {
        assert!(!s.want_main);
        assert!(!s.opening_main);
        assert!(s.main_window.is_none());
    });
}

#[gpui::test]
fn reconnecting_while_on_history_tab_requests_history_once(cx: &mut TestAppContext) {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct CountingCommands(Arc<AtomicUsize>);
    impl MatchCommands for CountingCommands {
        fn request_history(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let requests = Arc::new(AtomicUsize::new(0));
    let store = test_store(cx, CountingCommands(requests.clone()), false, false);

    // Reconnecting while on Live must not fetch history.
    store.update(cx, |s, cx| {
        s.receive_update(
            Update {
                connection: Connection::Connected,
                history: HistoryState::Idle.into(),
                ..Default::default()
            },
            cx,
        );
        s.receive_update(
            Update {
                connection: Connection::GameClosed,
                history: HistoryState::Idle.into(),
                ..Default::default()
            },
            cx,
        );
    });
    assert_eq!(requests.load(Ordering::SeqCst), 0);

    // Switching to History while disconnected and reconnecting triggers one request.
    store.update(cx, |s, cx| {
        s.dispatch(Action::SetTab(Tab::History), cx);
        s.receive_update(
            Update {
                connection: Connection::Connected,
                history: HistoryState::Idle.into(),
                ..Default::default()
            },
            cx,
        );
    });
    assert_eq!(requests.load(Ordering::SeqCst), 1);

    // Subsequent Connected updates must not re-request history.
    store.update(cx, |s, cx| {
        s.receive_update(
            Update {
                connection: Connection::Connected,
                history: HistoryState::Idle.into(),
                ..Default::default()
            },
            cx,
        );
    });
    assert_eq!(requests.load(Ordering::SeqCst), 1);

    // Disconnect -> reconnect while staying on History requests history again.
    store.update(cx, |s, cx| {
        s.receive_update(
            Update {
                connection: Connection::GameClosed,
                history: HistoryState::Idle.into(),
                ..Default::default()
            },
            cx,
        );
    });
    assert_eq!(requests.load(Ordering::SeqCst), 1);

    store.update(cx, |s, cx| {
        s.receive_update(
            Update {
                connection: Connection::Connected,
                history: HistoryState::Idle.into(),
                ..Default::default()
            },
            cx,
        );
    });
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[gpui::test]
fn revisiting_history_tab_after_partial_load_retries_and_tray_toggle_cancels_mid_open(
    cx: &mut TestAppContext,
) {
    use crate::tray::TrayAction;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct CountingCommands(Arc<AtomicUsize>);
    impl MatchCommands for CountingCommands {
        fn request_history(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let requests = Arc::new(AtomicUsize::new(0));
    let store = test_store(cx, CountingCommands(requests.clone()), true, true);
    let height = store.read_with(cx, |s, _| layout::window_height(s.tracker()));
    let main = cx.open_window(size(px(layout::WINDOW_WIDTH), px(height)), |window, cx| {
        TrackerWindow::new(store.clone(), height as u32, window, cx)
    });
    store.update(cx, |s, cx| {
        s.main_window = Some(main);
        s.tracker.receive(Update {
            connection: Connection::Connected,
            history: HistoryState::Partial(vec![
                HistoryEntry {
                    match_id: "m1".into(),
                    ..Default::default()
                }
                .into(),
            ])
            .into(),
            ..Default::default()
        });
        cx.notify();
    });
    let mut view = VisualTestContext::from_window(main.into(), cx);
    view.update(gpui::Window::focus_next);
    view.update(gpui::Window::focus_next);
    view.simulate_keystrokes("space");
    view.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("space").unwrap(),
    });
    assert_eq!(store.read_with(cx, |s, _| s.tracker().tab()), Tab::History);
    assert_eq!(requests.load(Ordering::SeqCst), 1);

    // Pressing Escape closes an open post-game scoreboard even when no child holds focus
    // (for example, right after clicking a history card that unmounted on open).
    store.update(cx, |s, cx| {
        s.dispatch(Action::OpenMatch("m1".into()), cx);
    });
    view.update(gpui::Window::blur);
    view.run_until_parked();
    assert_eq!(
        store.read_with(cx, |s, _| s.tracker().selected_match().map(str::to_owned)),
        Some("m1".into())
    );
    view.simulate_keystrokes("escape");
    assert_eq!(
        store.read_with(cx, |s, _| s.tracker().selected_match().map(str::to_owned)),
        None
    );

    // Toggling the main window from tray while a reopen is still in flight cancels the open.
    store.update(cx, |s, cx| {
        s.hide_main_window(cx);
        s.show_main_window(cx);
        s.handle_tray_action(TrayAction::ToggleWindow, cx);
    });
    cx.run_until_parked();
    store.read_with(cx, |s, _| {
        assert!(!s.want_main);
        assert!(!s.opening_main);
        assert!(s.main_window.is_none());
    });
}

#[gpui::test]
fn escape_dismisses_unfocused_overlay_and_unfocused_toggle_arms_for_focus(cx: &mut TestAppContext) {
    let (store, main) = open_tracker(cx);
    // Connect without focusing VALORANT, click Overlay to arm it, then focus VALORANT.
    store.update(cx, |s, cx| {
        s.receive_update(
            Update {
                connection: Connection::Connected,
                display_mode: DisplayMode::WindowedFullscreen,
                ..Default::default()
            },
            cx,
        );
        s.toggle_overlay(cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.windows(), vec![main.into()]);
    assert!(store.read_with(cx, |s, _| s.overlay.armed() && !s.overlay.visible()));

    store.update(cx, |s, cx| s.on_game_focus(true, cx));
    cx.run_until_parked();
    let handle = store.read_with(cx, |s, _| s.overlay_window.unwrap());
    assert_eq!(cx.windows().len(), 2);

    // Pressing Escape on the overlay without focusing any child closes only the popup.
    let mut popup = VisualTestContext::from_window(handle.into(), cx);
    popup.simulate_keystrokes("escape");
    assert_eq!(cx.windows(), vec![main.into()]);
    store.read_with(cx, |s, _| {
        assert!(!s.overlay.armed());
        assert!(!s.overlay.visible());
        assert!(s.overlay_window.is_none());
    });
}
