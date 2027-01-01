//! Shared reactive GPUI entity coordinating `Tracker`, `OverlayState`,
//! background `MatchEvents`, `MatchCommands`, VALORANT foreground focus,
//! and the global overlay hotkey.

mod windows;

use crate::{
    focus::{self, ForegroundTarget},
    hotkey::{self, GlobalHotkey},
    settings::{SettingsStore, SettingsWriter, UserSettings},
    signal::EventQueue,
    tray::{self, TrayAction, TrayController, TraySnapshot},
    ui::{TrackerWindow, overlay::OverlayWindow, status_label, theme::layout},
};
use gpui::{prelude::*, *};
use rucon_core::{
    Action, Connection, HistoryState, MatchCommands, MatchEvents, OverlayEffect, OverlayState, Tab,
    Tracker, Update,
};
use std::{sync::Arc, time::Duration};

const FOCUS_POLL_INTERVAL: Duration = Duration::from_millis(150);

pub(crate) struct AppStore {
    pub(in crate::ui) update: Option<semver::Version>,
    pub(in crate::ui) downloading: bool,
    pub(in crate::ui) failed: bool,
    tracker: Tracker,
    overlay: OverlayState,
    commands: Box<dyn MatchCommands>,
    settings: Option<SettingsWriter>,
    main_window: Option<WindowHandle<TrackerWindow>>,
    opening_main: bool,
    want_main: bool,
    overlay_window: Option<WindowHandle<OverlayWindow>>,
    overlay_size_key: (u32, u32),
    valorant_display_id: Option<u64>,
    hotkey: Option<GlobalHotkey>,
    hotkey_probe_failed: bool,
    tray: Option<TrayController>,
    close_to_tray: bool,
    quit_on_close: bool,
    focus_wake: Arc<EventQueue<()>>,
    _events_task: Task<()>,
    _hotkey_task: Option<Task<()>>,
    _tray_task: Option<Task<()>>,
    _focus_task: Option<Task<()>>,
    opening_overlay: bool,
}

impl AppStore {
    pub(crate) fn check_updates(&mut self, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async { crate::updater::check().ok().flatten() });
        cx.spawn(async move |this, cx| {
            if let Some(version) = task.await {
                let _ = this.update(cx, |store, cx| {
                    store.update = Some(version);
                    cx.refresh_windows();
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.update.clone() else {
            return;
        };
        if self.downloading {
            return;
        }
        self.downloading = true;
        cx.refresh_windows();
        let task = cx
            .background_executor()
            .spawn(async move { crate::updater::download(&version) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |store, cx| {
                match result.and_then(crate::updater::Download::install) {
                    Ok(()) => store.quit_app(cx),
                    Err(_) => {
                        store.downloading = false;
                        store.failed = true;
                        cx.refresh_windows();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn new(
        tracker: Tracker,
        mut events: impl MatchEvents,
        commands: impl MatchCommands,
        settings: Option<SettingsStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_settings = settings
            .as_ref()
            .map(SettingsStore::load)
            .unwrap_or_default();
        let hotkey = GlobalHotkey::new();
        let events_task = cx.spawn(async move |this, cx| {
            loop {
                let update = std::future::poll_fn(|cx| events.poll_update(cx)).await;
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
                    let pressed_id = hotkey::next_press().await;
                    let alive = this.update(cx, |store, cx| {
                        if store.overlay.can_display()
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

        let tray = TrayController::new(initial_settings.auto_show_overlay);
        let close_to_tray = tray.is_some();
        let tray_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let action = tray::next_action().await;
                let alive = this.update(cx, |store, cx| store.handle_tray_action(action, cx));
                if alive.is_err() {
                    break;
                }
            }
        }));

        let focus_wake = Arc::new(EventQueue::new());
        let focus_signal = focus_wake.clone();
        let focus_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let connected = this
                    .read_with(cx, |store, _| {
                        *store.tracker.connection() == Connection::Connected
                    })
                    .unwrap_or(false);
                if !connected {
                    focus_signal.next().await;
                    continue;
                }
                let target = focus::foreground_target();
                let alive = this.update(cx, |store, cx| store.on_foreground_change(target, cx));
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(FOCUS_POLL_INTERVAL).await;
            }
        }));

        let mut store = Self {
            tracker,
            overlay: OverlayState::with_auto_enabled(initial_settings.auto_show_overlay),
            commands: Box::new(commands),
            settings: settings.map(SettingsWriter::new),
            main_window: None,
            opening_main: false,
            want_main: false,
            overlay_window: None,
            overlay_size_key: (0, 0),
            valorant_display_id: None,
            hotkey,
            hotkey_probe_failed: false,
            tray,
            close_to_tray,
            quit_on_close: !close_to_tray,
            focus_wake,
            _events_task: events_task,
            _hotkey_task: hotkey_task,
            _tray_task: tray_task,
            _focus_task: focus_task,
            opening_overlay: false,
            update: None,
            downloading: false,
            failed: false,
        };
        store.sync_tray();
        store
    }

    fn receive_update(&mut self, update: Update, cx: &mut Context<Self>) {
        let was_connected = *self.tracker.connection() == Connection::Connected;
        let prev_supported = self.overlay.supported();
        let prev_can_display = self.overlay.can_display();
        let prev_armed = self.overlay.armed();
        let previous = self.tracker.main_revision();
        let roster = self.tracker.roster_revision();
        self.tracker.receive(update);
        let is_connected = *self.tracker.connection() == Connection::Connected;
        if !is_connected {
            self.valorant_display_id = None;
        }
        if !was_connected && is_connected {
            self.focus_wake.push(());
            if self.tracker.tab() == Tab::History
                && matches!(
                    self.tracker.history(),
                    HistoryState::Idle | HistoryState::Partial(_) | HistoryState::Error(_)
                )
            {
                self.commands.request_history();
            }
        }
        let conn_effect = self.overlay.on_connection(is_connected);
        self.apply_overlay_effect(conn_effect, cx);
        let mode_effect = self.overlay.on_display_mode(self.tracker.display_mode());
        self.apply_overlay_effect(mode_effect, cx);
        let game = self.tracker.game();
        let game_effect = self.overlay.on_game_update(game.phase, game.score);
        self.apply_overlay_effect(game_effect, cx);
        if self.overlay.visible() && self.overlay_window.is_some() {
            let (w, h) = layout::overlay_size(&self.tracker);
            let target_key = (w as u32, h as u32);
            if target_key != self.overlay_size_key {
                self.recenter_overlay_window(cx);
            }
        }
        let hotkey_changed = self.sync_hotkey();
        self.sync_tray();
        if previous != self.tracker.main_revision()
            || (self.overlay.visible() && roster != self.tracker.roster_revision())
            || prev_supported != self.overlay.supported()
            || prev_can_display != self.overlay.can_display()
            || prev_armed != self.overlay.armed()
            || hotkey_changed
            || conn_effect != OverlayEffect::None
            || mode_effect != OverlayEffect::None
            || game_effect != OverlayEffect::None
        {
            cx.notify();
        }
    }

    fn on_foreground_change(&mut self, target: ForegroundTarget, cx: &mut Context<Self>) {
        let focused = match target {
            ForegroundTarget::Valorant(display_id) => {
                if display_id.is_some() {
                    self.valorant_display_id = display_id;
                }
                true
            }
            ForegroundTarget::RuconOverlay => self.overlay.visible() || self.opening_overlay,
            ForegroundTarget::Other => false,
        };
        self.on_game_focus(focused, cx);
    }

    pub(crate) fn on_game_focus(&mut self, focused: bool, cx: &mut Context<Self>) {
        let prev_can_display = self.overlay.can_display();
        let prev_focused = self.overlay.game_focused();
        let effect = self.overlay.on_game_focus(focused);
        self.apply_overlay_effect(effect, cx);
        let hotkey_changed = self.sync_hotkey();
        self.sync_tray();
        if effect != OverlayEffect::None
            || prev_can_display != self.overlay.can_display()
            || prev_focused != self.overlay.game_focused()
            || hotkey_changed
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

    pub(crate) fn main_key(&self) -> (u64, bool, bool, bool, bool, bool, Option<&'static str>) {
        (
            self.tracker.main_revision(),
            self.overlay.armed(),
            self.overlay.supported(),
            self.overlay.connected(),
            self.overlay.game_focused(),
            self.overlay.auto_enabled(),
            self.hotkey_label(),
        )
    }

    pub(crate) fn overlay_key(&self) -> (u64, Option<&'static str>) {
        (self.tracker.roster_revision(), self.hotkey_label())
    }

    pub(crate) fn hotkey_label(&self) -> Option<&'static str> {
        (!self.hotkey_probe_failed)
            .then(|| self.hotkey.as_ref().map(GlobalHotkey::label))
            .flatten()
    }

    fn sync_hotkey(&mut self) -> bool {
        let enabled = self.overlay.can_display();
        if !enabled {
            let cleared_failure = std::mem::take(&mut self.hotkey_probe_failed);
            let unregistered = self.hotkey.as_mut().is_some_and(|hk| hk.set_enabled(false));
            return cleared_failure || unregistered;
        }
        if self.hotkey_probe_failed {
            return false;
        }
        let Some(hk) = self.hotkey.as_mut() else {
            return false;
        };
        let was_registered = hk.is_registered();
        let changed = hk.set_enabled(true);
        if !was_registered && !changed {
            self.hotkey_probe_failed = true;
            return true;
        }
        changed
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

    pub(crate) fn handle_tray_action(&mut self, action: TrayAction, cx: &mut Context<Self>) {
        match action {
            TrayAction::OpenOrFocus => self.show_main_window(cx),
            TrayAction::ToggleWindow => {
                if self.main_window.is_some() || self.want_main {
                    self.hide_main_window(cx);
                } else {
                    self.show_main_window(cx);
                }
            }
            TrayAction::ToggleOverlay => self.toggle_overlay(cx),
            TrayAction::ToggleAutoOverlay => self.toggle_auto_overlay(cx),
            TrayAction::Quit => self.quit_app(cx),
        }
    }

    pub(super) fn sync_tray(&mut self) {
        let hotkey = self.hotkey_label();
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        let status = status_label(self.tracker.connection(), self.tracker.game().phase);
        tray.sync(TraySnapshot {
            main_open: self.main_window.is_some() || self.want_main,
            overlay_armed: self.overlay.armed(),
            overlay_supported: self.overlay.supported(),
            overlay_connected: self.overlay.connected(),
            overlay_focused: self.overlay.game_focused(),
            auto_enabled: self.overlay.auto_enabled(),
            hotkey,
            status,
        });
    }

    pub(crate) fn toggle_auto_overlay(&mut self, cx: &mut Context<Self>) {
        self.overlay.toggle_auto_enabled();
        if let Some(store) = &mut self.settings {
            store.queue(UserSettings {
                auto_show_overlay: self.overlay.auto_enabled(),
            });
        }
        self.sync_tray();
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
