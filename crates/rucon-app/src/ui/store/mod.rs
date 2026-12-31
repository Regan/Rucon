//! Shared reactive GPUI entity coordinating `Tracker`, `OverlayState`,
//! background `MatchEvents`, `MatchCommands`, and the global overlay hotkey.

mod windows;

use crate::{
    hotkey::{self, GlobalHotkey},
    settings::{SettingsStore, UserSettings},
    tray::{self, TrayAction, TrayController, TraySnapshot},
    ui::{TrackerWindow, overlay::OverlayWindow, status_label},
};
use gpui::{prelude::*, *};
use rucon_core::{
    Action, Connection, HistoryState, MatchCommands, MatchEvents, OverlayEffect, OverlayState, Tab,
    Tracker, Update,
};

pub(crate) struct AppStore {
    tracker: Tracker,
    overlay: OverlayState,
    commands: Box<dyn MatchCommands>,
    settings: Option<SettingsStore>,
    main_window: Option<WindowHandle<TrackerWindow>>,
    opening_main: bool,
    want_main: bool,
    overlay_window: Option<WindowHandle<OverlayWindow>>,
    hotkey: Option<GlobalHotkey>,
    tray: Option<TrayController>,
    close_to_tray: bool,
    quit_on_close: bool,
    _events_task: Task<()>,
    _hotkey_task: Option<Task<()>>,
    _tray_task: Option<Task<()>>,
    opening_overlay: bool,
}

impl AppStore {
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
                    let pressed_id = hotkey::next_press().await;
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

        Self {
            tracker,
            overlay: OverlayState::with_auto_enabled(initial_settings.auto_show_overlay),
            commands: Box::new(commands),
            settings,
            main_window: None,
            opening_main: false,
            want_main: false,
            overlay_window: None,
            hotkey,
            tray,
            close_to_tray,
            quit_on_close: !close_to_tray,
            _events_task: events_task,
            _hotkey_task: hotkey_task,
            _tray_task: tray_task,
            opening_overlay: false,
        }
    }

    fn receive_update(&mut self, update: Update, cx: &mut Context<Self>) {
        let was_connected = *self.tracker.connection() == Connection::Connected;
        let prev_supported = self.overlay.supported();
        let previous = self.tracker.main_revision();
        let roster = self.tracker.roster_revision();
        self.tracker.receive(update);
        if !was_connected
            && *self.tracker.connection() == Connection::Connected
            && self.tracker.tab() == Tab::History
            && matches!(self.tracker.history(), HistoryState::Idle)
        {
            self.commands.request_history();
        }
        let mode_effect = self.overlay.on_display_mode(self.tracker.display_mode());
        self.apply_overlay_effect(mode_effect, cx);
        let hotkey_changed = self.sync_hotkey();
        let game = self.tracker.game();
        let game_effect = self.overlay.on_game_update(game.phase, game.score);
        self.apply_overlay_effect(game_effect, cx);
        self.sync_tray();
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

    pub(crate) fn handle_tray_action(&mut self, action: TrayAction, cx: &mut Context<Self>) {
        match action {
            TrayAction::OpenOrFocus => self.show_main_window(cx),
            TrayAction::ToggleWindow => {
                if self.main_window.is_some() {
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
            main_open: self.main_window.is_some(),
            overlay_visible: self.overlay.visible(),
            overlay_supported: self.overlay.supported(),
            auto_enabled: self.overlay.auto_enabled(),
            hotkey,
            status,
        });
    }

    pub(crate) fn toggle_auto_overlay(&mut self, cx: &mut Context<Self>) {
        self.overlay.toggle_auto_enabled();
        if let Some(store) = &self.settings {
            store.save(&UserSettings {
                auto_show_overlay: self.overlay.auto_enabled(),
            });
        }
        self.sync_tray();
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
