//! Main desktop window and always-on-top overlay popup lifecycle management.

use super::AppStore;
use crate::ui::{
    TrackerWindow, components::clamp_size_to_work_area, overlay::OverlayWindow, theme::layout,
};
use gpui::{prelude::*, *};
use rucon_core::OverlayEffect;

impl AppStore {
    pub(crate) fn show_main_window(&mut self, cx: &mut Context<Self>) {
        self.want_main = true;
        if let Some(handle) = self.main_window {
            if handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
            {
                return;
            }
            self.main_window = None;
        }
        if self.opening_main {
            return;
        }
        self.opening_main = true;
        let raw_height = layout::window_height(&self.tracker);
        let (initial_width, initial_height) = clamp_size_to_work_area(
            layout::WINDOW_WIDTH,
            raw_height,
            layout::MIN_WINDOW_WIDTH,
            layout::MIN_WINDOW_HEIGHT,
            cx.primary_display(),
        );
        let bounds = Bounds::centered(None, size(px(initial_width), px(initial_height)), cx);
        let store = cx.entity();
        let open_task = cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Rucon".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(
                    px(layout::MIN_WINDOW_WIDTH),
                    px(layout::MIN_WINDOW_HEIGHT),
                )),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(move |cx| TrackerWindow::new(store, initial_height as u32, window, cx))
            },
        );
        self.sync_tray();
        cx.spawn(async move |this, cx| {
            let result = open_task.await;
            let _ = this.update(cx, |store, cx| {
                store.opening_main = false;
                if let Ok(handle) = result {
                    if store.want_main {
                        store.main_window = Some(handle);
                    } else {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                } else {
                    store.want_main = false;
                    if !store.close_to_tray && store.quit_on_close {
                        store.quit_app(cx);
                        return;
                    }
                }
                store.sync_tray();
            });
        })
        .detach();
    }

    pub(crate) fn hide_main_window(&mut self, cx: &mut Context<Self>) {
        self.want_main = false;
        if let Some(handle) = self.main_window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        self.sync_tray();
    }

    pub(crate) fn on_main_window_closed(&mut self, cx: &mut Context<Self>) {
        self.want_main = false;
        self.main_window = None;
        if self.close_to_tray {
            self.sync_tray();
        } else {
            self.shutdown_overlay(cx);
            self.tray = None;
            self.settings = None;
            if self.quit_on_close {
                cx.quit();
            }
        }
    }

    pub(crate) fn quit_app(&mut self, cx: &mut Context<Self>) {
        self.want_main = false;
        self.close_to_tray = false;
        self.quit_on_close = false;
        self.shutdown_overlay(cx);
        self.hide_main_window(cx);
        self.tray = None;
        self.settings = None;
        cx.quit();
    }

    pub(crate) fn on_app_quit(&mut self, cx: &mut Context<Self>) {
        self.want_main = false;
        self.shutdown_overlay(cx);
        self.tray = None;
        self.settings = None;
    }

    pub(crate) fn toggle_overlay(&mut self, cx: &mut Context<Self>) {
        let effect = self.overlay.toggle_manual();
        self.apply_overlay_effect(effect, cx);
        self.sync_tray();
        cx.notify();
    }

    /// The popup is already closing, either from its own button or a native close.
    pub(crate) fn on_overlay_closed(&mut self, cx: &mut Context<Self>) {
        self.overlay_window = None;
        self.overlay_size_key = (0, 0);
        let _ = self.overlay.dismiss();
        self.sync_tray();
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

    pub(super) fn apply_overlay_effect(&mut self, effect: OverlayEffect, cx: &mut Context<Self>) {
        match effect {
            OverlayEffect::None => {}
            OverlayEffect::Show => self.open_overlay_window(cx, false),
            OverlayEffect::Hide => self.close_overlay_window(cx),
        }
    }

    /// Re-opens the overlay centered with `focus: false` when phase/lobby height
    /// changes, avoiding Windows `SetWindowPos` top-pinned downward overflow and
    /// focus activation while loading into a match.
    pub(super) fn recenter_overlay_window(&mut self, cx: &mut Context<Self>) {
        self.open_overlay_window(cx, true);
    }

    fn overlay_display(&self, cx: &mut Context<Self>) -> Option<std::rc::Rc<dyn PlatformDisplay>> {
        if let Some(target_id) = self.valorant_display_id
            && let Some(display) = cx
                .displays()
                .into_iter()
                .find(|display| u64::from(display.id()) == target_id)
        {
            return Some(display);
        }
        self.main_window
            .and_then(|handle| {
                handle
                    .update(cx, |_, window, cx| window.display(cx))
                    .ok()
                    .flatten()
            })
            .or_else(|| cx.primary_display())
    }

    fn open_overlay_window(&mut self, cx: &mut Context<Self>, replace: bool) {
        if self.opening_overlay {
            return;
        }
        if !replace && let Some(handle) = self.overlay_window {
            if handle.update(cx, |_, _, _| ()).is_ok() {
                return;
            }
            self.overlay_window = None;
        }
        self.opening_overlay = true;
        let display = self.overlay_display(cx);
        let display_id = display.as_ref().map(|d| d.id());
        let (raw_width, raw_height) = layout::overlay_size(&self.tracker);
        let (width, height) = clamp_size_to_work_area(
            raw_width,
            raw_height,
            layout::MIN_WINDOW_WIDTH,
            190.,
            display,
        );
        let opened_key = (raw_width as u32, raw_height as u32);
        // If the user is actively interacting with the overlay during a recenter,
        // transfer focus to the replacement popup so Windows does not activate the
        // main window and immediately hide the overlay on the next focus poll.
        let keep_focus = replace
            && matches!(
                crate::focus::foreground_target(),
                crate::focus::ForegroundTarget::RuconOverlay
            );
        let bounds = Bounds::centered(display_id, size(px(width), px(height)), cx);
        let store = cx.entity();
        let open_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                focus: keep_focus,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: true,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| OverlayWindow::new(store, window, cx)),
        );
        cx.spawn(async move |this, cx| {
            let result = open_task.await;
            let _ = this.update(cx, |store, cx| {
                store.opening_overlay = false;
                if let Ok(handle) = result {
                    if store.overlay.visible() {
                        store.overlay_size_key = opened_key;
                        if let Some(previous) = store.overlay_window.replace(handle) {
                            let _ = previous.update(cx, |_, window, _| window.remove_window());
                        }
                        let (next_w, next_h) = layout::overlay_size(&store.tracker);
                        let target_key = (next_w as u32, next_h as u32);
                        if target_key != opened_key {
                            store.recenter_overlay_window(cx);
                        }
                    } else {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                } else if !replace {
                    let _ = store.overlay.dismiss();
                    cx.notify();
                }
                store.sync_tray();
            });
        })
        .detach();
    }

    fn close_overlay_window(&mut self, cx: &mut Context<Self>) {
        self.overlay_size_key = (0, 0);
        if let Some(handle) = self.overlay_window.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }
}
