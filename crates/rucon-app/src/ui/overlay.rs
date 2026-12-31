//! Borderless, always-on-top centered roster overlay (`WindowKind::PopUp`).
//!
//! Uses standard Windows topmost compositing (`focus: false`, transparent backdrop)
//! with zero process interaction or DirectX hooks.

use crate::{
    assets::vectors,
    ui::{
        components::{bold, button, label, row, scrollbar},
        store::AppStore,
        theme::{colors, layout},
        views::roster,
    },
};
use gpui::{prelude::*, *};
use rucon_core::{Connection, Phase};

pub(crate) struct OverlayWindow {
    store: Entity<AppStore>,
    scroll: ScrollHandle,
    _keys: Subscription,
}

impl OverlayWindow {
    pub(crate) fn new(
        store: Entity<AppStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut key = store.read(cx).overlay_key();
        cx.observe(&store, move |_, entity, cx| {
            let next = entity.read(cx).overlay_key();
            if key != next {
                key = next;
                cx.notify();
            }
        })
        .detach();
        let close_store = store.clone();
        window.on_window_should_close(cx, move |_, cx| {
            close_store.update(cx, AppStore::on_overlay_closed);
            true
        });
        let my_handle = window.window_handle();
        let key_store = store.clone();
        let _keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == my_handle
                && event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
            {
                window.remove_window();
                key_store.update(cx, AppStore::on_overlay_closed);
                cx.stop_propagation();
            }
        });
        Self {
            store,
            scroll: ScrollHandle::new(),
            _keys,
        }
    }
}

impl Render for OverlayWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store_ref = self.store.read(cx);
        let tracker = store_ref.tracker();

        let data = tracker.game();
        let phase = data.phase;
        let hotkey_label = store_ref.hotkey_label();

        let mut left = row().gap(px(10.)).child(vectors::brand_mark());
        if phase == Phase::Waiting {
            left = left
                .child(bold("RUCON", 15., colors::TEXT_PRIMARY))
                .child(label("Overlay", 12., colors::TEXT_MUTED));
        } else {
            left = left.child(roster::title_group(data));
        }

        let hint_text = match hotkey_label {
            Some(hk) => format!("{hk} to hide"),
            None => "Overlay".into(),
        };

        let dismiss_store = self.store.clone();
        let controls = row()
            .gap(px(8.))
            .child(label(hint_text, 11., colors::TEXT_MUTED))
            .child(
                button("overlay-close", "", false)
                    .aria_label("Close overlay")
                    .h(px(26.))
                    .px(px(9.))
                    .child(vectors::close_icon(11., colors::TEXT_SECONDARY))
                    .on_click(move |_, window, cx| {
                        // GPUI already borrowed this window to dispatch the click.
                        // Looking it up again through its handle would fail.
                        window.remove_window();
                        dismiss_store.update(cx, AppStore::on_overlay_closed);
                    }),
            );

        let top_bar = row()
            .h(px(layout::OVERLAY_HEADER_HEIGHT))
            .flex_shrink_0()
            .justify_between()
            .px(px(18.))
            .bg(rgba(colors::OVERLAY_HEADER_BG))
            .border_b_1()
            .border_color(rgb(colors::BORDER_SUBTLE))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .child(left),
            )
            .child(controls);

        let body: AnyElement = if phase == Phase::Waiting {
            let (title, subtitle) = match tracker.connection() {
                Connection::ClientClosed | Connection::GameClosed => (
                    "Waiting for VALORANT",
                    "Start VALORANT to see stats of your teammates and opponents.".to_owned(),
                ),
                Connection::Error(e) => ("Connection issue", format!("{e}. Retrying…")),
                Connection::Connected => (
                    "Waiting for a VALORANT match",
                    "Join a match to see stats of your teammates and opponents.".to_owned(),
                ),
            };
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(24.))
                .child(bold(title, 16., colors::TEXT_PRIMARY))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(colors::TEXT_MUTED))
                        .child(subtitle),
                )
                .into_any_element()
        } else {
            let scroll = self.scroll.clone();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("overlay-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .pl(px(18.))
                        .pr(px(24.))
                        .pb(px(14.))
                        .child(roster::render_tables(tracker)),
                )
                .child(scrollbar::render("overlay-scrollbar", scroll))
                .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgba(colors::OVERLAY_BG))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(colors::BTN_BORDER_ACTIVE))
            .overflow_hidden()
            .text_color(rgb(colors::TEXT_SECONDARY))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(top_bar)
            .child(body)
    }
}
