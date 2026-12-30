use crate::{
    assets::vectors,
    ui::{
        TrackerWindow,
        components::{bold, button, label, row, tooltip_view},
        store::{AppStore, OVERLAY_AUTO_HIDE},
        theme::{colors, layout},
    },
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, Connection, HistoryState, Phase, Tab};

pub(in crate::ui) fn render(store: &AppStore, cx: &Context<TrackerWindow>) -> Div {
    let tracker = store.tracker();
    let overlay = store.overlay();
    let phase = tracker.game().phase;
    let tab = tracker.tab();
    let (status, dot_color) = if tracker.previewing() {
        ("Sample data", colors::ACCENT_GOLD)
    } else {
        match tracker.connection() {
            Connection::ClientClosed => ("Riot Client closed", colors::TEXT_MUTED),
            Connection::GameClosed => ("VALORANT closed", colors::TEXT_MUTED),
            Connection::Error(_) => ("Connection issue", colors::ACCENT_RED),
            Connection::Connected => match phase {
                Phase::Waiting => ("In menus", colors::ACCENT_MINT),
                Phase::Select => ("Agent select", colors::ACCENT_MINT),
                Phase::Live => ("In match", colors::ACCENT_MINT),
            },
        }
    };

    let live_tab = button("tab-live", "Live", tab == Tab::Live)
        .on_click(cx.listener(|window, _, _, cx| window.dispatch(Action::SetTab(Tab::Live), cx)));
    let history_tab = button("tab-history", "Match History", tab == Tab::History).on_click(
        cx.listener(|window, _, _, cx| {
            if matches!(
                window.tracker(cx).history(),
                HistoryState::Idle | HistoryState::Error(_)
            ) {
                window.request_history(cx);
            }
            window.dispatch(Action::SetTab(Tab::History), cx);
        }),
    );

    let overlay_label: SharedString = match store.hotkey_label() {
        Some(hk) => format!("Overlay ({hk})").into(),
        None => "Overlay".into(),
    };
    let overlay_tip = match store.hotkey_label() {
        Some(hk) => format!(
            "Toggle always-on-top roster overlay ({hk}). Use Windowed Fullscreen in VALORANT."
        ),
        None => "Toggle always-on-top roster overlay. Use Windowed Fullscreen in VALORANT.".into(),
    };
    let overlay_btn = button("toggle-overlay", overlay_label, overlay.visible())
        .tooltip(move |_, cx| tooltip_view("In-Game Overlay", overlay_tip.clone(), cx))
        .on_click(cx.listener(|window, _, _, cx| window.toggle_overlay(cx)));

    let auto_enabled = overlay.auto_enabled();
    let auto_tip = format!(
        "Automatically show overlay in Agent Select & match loading screen, then hide after {}s.",
        OVERLAY_AUTO_HIDE.as_secs()
    );
    let auto_btn = button(
        "toggle-auto-overlay",
        if auto_enabled {
            "Auto: On"
        } else {
            "Auto: Off"
        },
        auto_enabled,
    )
    .tooltip(move |_, cx| tooltip_view("Auto-Show Overlay", auto_tip.clone(), cx))
    .on_click(cx.listener(|window, _, _, cx| window.toggle_auto_overlay(cx)));

    row()
        .h(px(layout::HEADER_HEIGHT))
        .flex_shrink_0()
        .justify_between()
        .px(px(24.))
        .bg(rgb(colors::BG_SURFACE))
        .border_b_1()
        .border_color(rgb(colors::BORDER_SUBTLE))
        .child(
            row()
                .gap(px(10.))
                .child(vectors::brand_mark())
                .child(bold("RUVEALER", 18., colors::TEXT_PRIMARY))
                .child(
                    div()
                        .mx(px(6.))
                        .w(px(1.))
                        .h(px(18.))
                        .bg(rgb(colors::BORDER_DIVIDER)),
                )
                .child(bold("VALORANT", 11., colors::TEXT_SECONDARY))
                .child(
                    row()
                        .ml(px(18.))
                        .gap(px(8.))
                        .child(live_tab)
                        .child(history_tab),
                ),
        )
        .child(
            row()
                .gap(px(12.))
                .child(row().gap(px(6.)).child(overlay_btn).child(auto_btn))
                .child(
                    row()
                        .gap(px(8.))
                        .child(div().size(px(7.)).rounded_full().bg(rgb(dot_color)))
                        .child(label(status, 13., colors::TEXT_SECONDARY)),
                ),
        )
}
