//! Shared reactive GPUI entity coordinating `Tracker`, `OverlayState`,
//! background `MatchEvents`, `MatchCommands`, and the global overlay hotkey.

use crate::{
    hotkey::{self, GlobalHotkey},
    settings::{SettingsStore, UserSettings},
    ui::{components::clamp_height_to_work_area, overlay::OverlayWindow, theme::layout},
};
use gpui::{prelude::*, *};
use rucon_core::{
    Action, MatchCommands, MatchEvents, OverlayEffect, OverlayState, Tracker, Update,
};

pub(crate) struct AppStore {
    tracker: Tracker,
    overlay: OverlayState,
    commands: Box<dyn MatchCommands>,
    settings: Option<SettingsStore>,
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

        Self {
            tracker,
            overlay: OverlayState::with_auto_enabled(initial_settings.auto_show_overlay),
            commands: Box::new(commands),
            settings,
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
        if let Some(store) = &self.settings {
            store.save(&UserSettings {
                auto_show_overlay: self.overlay.auto_enabled(),
            });
        }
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
        let (width, raw_height) = layout::overlay_size(&self.tracker);
        let height = clamp_height_to_work_area(raw_height, 190., cx.primary_display());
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
                } else {
                    let _ = store.overlay.dismiss();
                    cx.notify();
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
mod tests;
