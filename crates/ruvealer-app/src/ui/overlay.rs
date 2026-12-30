//! Borderless, always-on-top centered roster overlay (`WindowKind::PopUp`).
//!
//! Uses standard Windows topmost compositing (`focus: false`, transparent backdrop)
//! with zero process interaction or DirectX hooks.

use crate::{
    assets::vectors,
    ui::{
        components::{bold, button, label, row},
        store::{AppStore, OVERLAY_AUTO_HIDE},
        theme::{colors, layout},
        views::roster,
    },
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, Phase};

pub(crate) struct OverlayWindow {
    store: Entity<AppStore>,
    sized_height: u32,
}

impl OverlayWindow {
    pub(crate) fn new(
        store: Entity<AppStore>,
        initial_height: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let close_store = store.clone();
        window.on_window_should_close(cx, move |_, cx| {
            close_store.update(cx, |s, cx| s.on_overlay_closed_externally(cx));
            true
        });
        Self {
            store,
            sized_height: initial_height,
        }
    }
}

impl Render for OverlayWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store_ref = self.store.read(cx);
        let tracker = store_ref.tracker();
        let (_, target_height) = layout::overlay_size(tracker);
        let key = target_height as u32;
        if key != self.sized_height {
            self.sized_height = key;
            let width = window.viewport_size().width;
            window.resize(size(width, px(target_height)));
        }

        let data = tracker.game();
        let phase = data.phase;
        let auto_armed = store_ref.overlay().auto_hide_armed();
        let hotkey_label = store_ref.hotkey_label();

        let mut left = row().gap(px(10.)).child(vectors::brand_mark());
        if phase == Phase::Waiting {
            left = left
                .child(bold("RUVEALER", 15., colors::TEXT_PRIMARY))
                .child(label("Overlay", 12., colors::TEXT_MUTED));
        } else {
            left = left.child(roster::title_group(data));
        }

        let hint_text = match (auto_armed, hotkey_label) {
            (true, Some(hk)) => format!("Auto-hides in {}s  ·  {hk}", OVERLAY_AUTO_HIDE.as_secs()),
            (true, None) => format!("Auto-hides in {}s", OVERLAY_AUTO_HIDE.as_secs()),
            (false, Some(hk)) => format!("{hk} to hide"),
            (false, None) => "Overlay".into(),
        };

        let mut controls = row()
            .gap(px(8.))
            .child(label(hint_text, 11., colors::TEXT_MUTED));

        if phase != Phase::Waiting && data.has_revealable_hidden() {
            let revealed = tracker.revealed();
            let reveal_store = self.store.clone();
            controls = controls.child(
                button(
                    "overlay-reveal",
                    if revealed { "Revealed" } else { "Reveal" },
                    revealed,
                )
                .h(px(26.))
                .px(px(10.))
                .on_click(move |_, _, cx| {
                    reveal_store.update(cx, |s, cx| s.dispatch(Action::ToggleReveal, cx));
                }),
            );
        }

        let dismiss_store = self.store.clone();
        controls = controls.child(
            button("overlay-close", "✕", false)
                .h(px(26.))
                .px(px(9.))
                .on_click(move |_, _, cx| {
                    dismiss_store.update(cx, |s, cx| s.dismiss_overlay(cx));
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
            let subtitle = match hotkey_label {
                Some(hk) => format!(
                    "Auto-shows in Agent Select & match loading screen  ·  Press {hk} anytime to toggle"
                ),
                None => "Auto-shows in Agent Select & match loading screen".into(),
            };
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(24.))
                .child(bold(
                    "Waiting for a VALORANT match",
                    16.,
                    colors::TEXT_PRIMARY,
                ))
                .child(label(subtitle, 12., colors::TEXT_MUTED))
                .into_any_element()
        } else {
            div()
                .id("overlay-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(18.))
                .pb(px(14.))
                .child(roster::render_tables(tracker))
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
