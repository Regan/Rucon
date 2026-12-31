//! Main desktop window and always-on-top overlay popup lifecycle management.

use super::AppStore;
use crate::ui::{
    TrackerWindow, components::clamp_height_to_work_area, overlay::OverlayWindow, theme::layout,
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
        let initial_height =
            clamp_height_to_work_area(raw_height, layout::MIN_WINDOW_HEIGHT, cx.primary_display());
        let bounds = Bounds::centered(None, size(px(layout::WINDOW_WIDTH), px(initial_height)), cx);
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
                store.sync_tray();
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
