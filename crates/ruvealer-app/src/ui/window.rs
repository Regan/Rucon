//! Root GPUI window observing `AppStore` for dynamic auto-sizing and view dispatch.

use crate::ui::{
    store::AppStore,
    theme::{colors, layout},
    views,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, Phase, Tab, Tracker};

pub(crate) struct TrackerWindow {
    store: Entity<AppStore>,
    sized_height: u32,
}

impl TrackerWindow {
    pub(crate) fn new(
        store: Entity<AppStore>,
        initial_height: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let close_store = store.clone();
        window.on_window_should_close(cx, move |_, cx| {
            close_store.update(cx, |s, cx| s.shutdown_overlay(cx));
            true
        });
        Self {
            store,
            sized_height: initial_height,
        }
    }

    pub(super) fn tracker<'a>(&self, cx: &'a App) -> &'a Tracker {
        self.store.read(cx).tracker()
    }

    pub(super) fn dispatch(&self, action: Action, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| s.dispatch(action, cx));
    }

    pub(super) fn request_history(&self, cx: &App) {
        self.store.read(cx).request_history();
    }

    pub(super) fn toggle_overlay(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| s.toggle_overlay(cx));
    }

    pub(super) fn toggle_auto_overlay(&self, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| s.toggle_auto_overlay(cx));
    }
}

impl Render for TrackerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let tracker = store.tracker();
        let target_height = layout::window_height(tracker);
        let key = target_height as u32;
        if key != self.sized_height {
            self.sized_height = key;
            if !window.is_maximized() && !window.is_fullscreen() {
                let width = window.viewport_size().width;
                window.resize(size(width, px(target_height)));
            }
        }

        let content = match tracker.tab() {
            Tab::Live => {
                if tracker.game().phase == Phase::Waiting {
                    views::waiting::render(tracker)
                } else {
                    views::roster::render(tracker, cx)
                }
            }
            Tab::History => views::history::render(tracker, cx),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(colors::BG_APP))
            .text_color(rgb(colors::TEXT_SECONDARY))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(views::header::render(store, cx))
            .child(
                div()
                    .id("main")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}
