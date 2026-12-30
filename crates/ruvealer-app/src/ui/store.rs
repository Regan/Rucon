//! Shared reactive GPUI entity coordinating `Tracker`, `OverlayState`,
//! background `MatchEvents`, `MatchCommands`, and the global overlay hotkey.

use crate::{
    hotkey::{self, GlobalHotkey},
    ui::{overlay::OverlayWindow, theme::layout},
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, MatchCommands, MatchEvents, OverlayEffect, OverlayState, Tracker};
use std::time::Duration;

pub(crate) const OVERLAY_AUTO_HIDE: Duration = Duration::from_secs(20);

pub(crate) struct AppStore {
    tracker: Tracker,
    overlay: OverlayState,
    commands: Box<dyn MatchCommands>,
    overlay_window: Option<WindowHandle<OverlayWindow>>,
    hotkey: Option<GlobalHotkey>,
    _events_task: Task<()>,
    _hotkey_task: Option<Task<()>>,
    _open_overlay_task: Option<Task<()>>,
    _auto_hide_task: Option<Task<()>>,
}

impl AppStore {
    pub(crate) fn new(
        tracker: Tracker,
        mut events: impl MatchEvents,
        commands: impl MatchCommands,
        cx: &mut Context<Self>,
    ) -> Self {
        let hotkey = GlobalHotkey::register_default();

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
                let alive = this.update(cx, |store, cx| {
                    let changed = store.tracker.receive(update);
                    let effect = if store.tracker.previewing() {
                        OverlayEffect::None
                    } else {
                        store
                            .overlay
                            .on_game_update(store.tracker.game().phase, store.tracker.game().score)
                    };
                    let overlay_changed = effect != OverlayEffect::None;
                    store.apply_overlay_effect(effect, cx);
                    if changed || overlay_changed {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        let hotkey_task = hotkey.as_ref().map(|hk| {
            let id = hk.id();
            cx.spawn(async move |this, cx| {
                loop {
                    let pressed = cx
                        .background_executor()
                        .spawn(async move { hotkey::wait_for_press(id) })
                        .await;
                    if !pressed {
                        break;
                    }
                    let alive = this.update(cx, |store, cx| store.toggle_overlay(cx));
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
            _open_overlay_task: None,
            _auto_hide_task: None,
        }
    }

    pub(crate) fn tracker(&self) -> &Tracker {
        &self.tracker
    }

    pub(crate) const fn overlay(&self) -> &OverlayState {
        &self.overlay
    }

    pub(crate) fn hotkey_label(&self) -> Option<&'static str> {
        self.hotkey.as_ref().map(GlobalHotkey::label)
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

    pub(crate) fn dismiss_overlay(&mut self, cx: &mut Context<Self>) {
        let effect = self.overlay.dismiss();
        self.apply_overlay_effect(effect, cx);
        cx.notify();
    }

    pub(crate) fn on_overlay_closed_externally(&mut self, cx: &mut Context<Self>) {
        self.overlay_window = None;
        self._auto_hide_task = None;
        let _ = self.overlay.dismiss();
        cx.notify();
    }

    pub(crate) fn toggle_auto_overlay(&mut self, cx: &mut Context<Self>) {
        let effect = self.overlay.toggle_auto_enabled();
        self.apply_overlay_effect(effect, cx);
        cx.notify();
    }

    /// Closes any open overlay window so quitting the main window exits cleanly.
    pub(crate) fn shutdown_overlay(&mut self, cx: &mut Context<Self>) {
        self._auto_hide_task = None;
        let _ = self.overlay.dismiss();
        self.close_overlay_window(cx);
    }

    fn apply_overlay_effect(&mut self, effect: OverlayEffect, cx: &mut Context<Self>) {
        match effect {
            OverlayEffect::None => {}
            OverlayEffect::ShowAuto(generation) => {
                self.open_overlay_window(cx);
                self._auto_hide_task = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(OVERLAY_AUTO_HIDE).await;
                    let _ = this.update(cx, |store, cx| {
                        let hide = store.overlay.on_auto_hide_timeout(generation);
                        store.apply_overlay_effect(hide, cx);
                        if hide != OverlayEffect::None {
                            cx.notify();
                        }
                    });
                }));
            }
            OverlayEffect::ShowManual => {
                self._auto_hide_task = None;
                self.open_overlay_window(cx);
            }
            OverlayEffect::Hide => {
                self._auto_hide_task = None;
                self.close_overlay_window(cx);
            }
        }
    }

    fn open_overlay_window(&mut self, cx: &mut Context<Self>) {
        if self.overlay_window.is_some() || self._open_overlay_task.is_some() {
            return;
        }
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
        self._open_overlay_task = Some(cx.spawn(async move |this, cx| {
            let result = open_task.await;
            let _ = this.update(cx, |store, cx| {
                store._open_overlay_task = None;
                if let Ok(handle) = result {
                    if store.overlay.visible() {
                        store.overlay_window = Some(handle);
                    } else {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
            });
        }));
    }

    fn close_overlay_window(&mut self, cx: &mut Context<Self>) {
        self._open_overlay_task = None;
        if let Some(handle) = self.overlay_window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
}
