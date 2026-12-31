use crate::{
    assets::vectors,
    ui::{
        TrackerWindow,
        components::{bold, button, label, row, tooltip_view},
        status_label,
        store::AppStore,
        theme::{colors, layout},
    },
};
use gpui::{prelude::*, *};
use rucon_core::{Action, Connection, HistoryState, Tab};

pub(in crate::ui) fn render(store: &AppStore, cx: &Context<TrackerWindow>) -> Div {
    let tracker = store.tracker();
    let overlay = store.overlay();
    let phase = tracker.game().phase;
    let tab = tracker.tab();
    let status = status_label(tracker.connection(), phase);
    let dot_color = match tracker.connection() {
        Connection::ClientClosed | Connection::GameClosed => colors::TEXT_MUTED,
        Connection::Error(_) => colors::ACCENT_RED,
        Connection::Connected => colors::ACCENT_MINT,
    };

    let live_tab = button("tab-live", "Live", tab == Tab::Live)
        .on_click(cx.listener(|window, _, _, cx| window.dispatch(Action::SetTab(Tab::Live), cx)));
    let history_tab = button("tab-history", "Match History", tab == Tab::History).on_click(
        cx.listener(|window, _, _, cx| {
            if matches!(
                window.tracker(cx).history(),
                HistoryState::Idle | HistoryState::Partial(_) | HistoryState::Error(_)
            ) {
                window.request_history(cx);
            }
            window.dispatch(Action::SetTab(Tab::History), cx);
        }),
    );

    let overlay_controls: AnyElement = if overlay.supported() {
        let shortcut = store.hotkey_label();
        let overlay_label: SharedString = match shortcut {
            Some(hk) => format!("Overlay ({hk})").into(),
            None => "Overlay".into(),
        };
        let overlay_tip = if !overlay.connected() {
            "Start VALORANT in Windowed Fullscreen to use the in-game overlay and shortcut."
                .to_owned()
        } else if !overlay.game_focused() {
            match (overlay.armed(), shortcut) {
                (true, Some(hk)) => format!(
                    "Overlay ready ({hk}) — will appear when you switch back to VALORANT. Click to hide."
                ),
                (false, Some(hk)) => format!(
                    "Click or press {hk} in VALORANT to show the overlay. Hides automatically when you tab out."
                ),
                (true, None) => {
                    "Overlay ready — will appear when you switch back to VALORANT. Click to hide."
                        .into()
                }
                (false, None) => {
                    "Click to show the overlay when you switch back to VALORANT. Hides automatically when you tab out."
                        .into()
                }
            }
        } else {
            match shortcut {
                Some(hk) => format!(
                    "Toggle always-on-top roster overlay ({hk}). Hides automatically when you tab out of VALORANT."
                ),
                None => {
                    "Toggle always-on-top roster overlay. Hides automatically when you tab out of VALORANT."
                        .into()
                }
            }
        };
        let overlay_btn = button("toggle-overlay", overlay_label, overlay.armed())
            .tooltip(move |_, cx| tooltip_view("In-Game Overlay", overlay_tip.clone(), cx))
            .on_click(cx.listener(|window, _, _, cx| window.toggle_overlay(cx)));

        row()
            .gap(px(10.))
            .child(overlay_btn)
            .child(auto_overlay_switch(overlay.auto_enabled(), cx))
            .into_any_element()
    } else {
        let mode_label = tracker.display_mode().label();
        let tip_title = format!("Overlay disabled in {mode_label} mode");
        row()
            .id("overlay-disabled")
            .focusable()
            .tab_index(0)
            .justify_center()
            .h(px(30.))
            .px(px(12.))
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(colors::WARN_BORDER))
            .bg(rgb(colors::WARN_BG))
            .focus_visible(|s| s.border_color(rgb(colors::ACCENT_MINT)))
            .tooltip(move |_, cx| {
                tooltip_view(
                    tip_title.clone(),
                    "Set VALORANT to Windowed Fullscreen to enable the overlay and shortcut. Rucon detects the change automatically.",
                    cx,
                )
            })
            .child(bold("Overlay off", 12., colors::ACCENT_GOLD))
            .into_any_element()
    };

    row()
        .h(px(layout::HEADER_HEIGHT))
        .flex_shrink_0()
        .justify_between()
        .gap(px(12.))
        .px(px(20.))
        .bg(rgb(colors::BG_SURFACE))
        .border_b_1()
        .border_color(rgb(colors::BORDER_SUBTLE))
        .child(
            row()
                .flex_shrink_0()
                .gap(px(8.))
                .child(vectors::brand_mark())
                .child(bold("RUCON", 18., colors::TEXT_PRIMARY))
                .child(
                    div()
                        .mx(px(4.))
                        .w(px(1.))
                        .h(px(18.))
                        .bg(rgb(colors::BORDER_DIVIDER)),
                )
                .child(bold("VALORANT", 11., colors::TEXT_SECONDARY))
                .child(
                    row()
                        .ml(px(12.))
                        .gap(px(6.))
                        .child(live_tab)
                        .child(history_tab),
                ),
        )
        .child(
            row().min_w_0().gap(px(10.)).child(overlay_controls).child(
                row()
                    .min_w_0()
                    .gap(px(7.))
                    .child(
                        div()
                            .size(px(7.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(dot_color)),
                    )
                    .child(label(status, 13., colors::TEXT_SECONDARY).truncate()),
            ),
        )
}

fn auto_overlay_switch(enabled: bool, cx: &Context<TrackerWindow>) -> Stateful<Div> {
    let (track, knob) = if enabled {
        (colors::ACCENT_MINT, colors::BG_APP)
    } else {
        (colors::BTN_BORDER_ACTIVE, colors::TEXT_PRIMARY)
    };
    let switch = row()
        .w(px(32.))
        .h(px(18.))
        .px(px(3.))
        .rounded_full()
        .bg(rgb(track))
        .when(enabled, Styled::justify_end)
        .child(div().size(px(12.)).rounded_full().bg(rgb(knob)));

    const LABEL: &str = "Auto-show overlay";
    row()
        .id("toggle-auto-overlay")
        .role(Role::Switch)
        .aria_label(LABEL)
        .aria_toggled(if enabled { Toggled::True } else { Toggled::False })
        .focusable()
        .tab_index(0)
        .h(px(30.))
        .px(px(5.))
        .gap(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgba(0x0000_0000))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(colors::BTN_BG_PRESSED)))
        .focus_visible(|s| {
            s.border_color(rgb(colors::ACCENT_MINT))
                .bg(rgb(colors::BTN_BG_HOVER))
        })
        .child(label(LABEL, 13., colors::TEXT_PRIMARY))
        .child(switch)
        .tooltip(|_, cx| tooltip_view(
            LABEL,
            "Open the overlay automatically during agent select and match loading while VALORANT is focused.",
            cx,
        ))
        .on_click(cx.listener(|window, _, _, cx| window.toggle_auto_overlay(cx)))
}
