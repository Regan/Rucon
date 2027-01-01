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

    let shortcut = store.hotkey_label();
    let overlay_label: SharedString = match shortcut {
        Some(hk) => format!("Overlay ({hk})").into(),
        None => "Overlay".into(),
    };
    let overlay_controls = if overlay.supported() {
        let overlay_btn: AnyElement = if overlay.connected() {
            let overlay_tip = if !overlay.game_focused() {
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
            button("toggle-overlay", overlay_label, overlay.armed())
                .tooltip(move |_, cx| tooltip_view("In-Game Overlay", overlay_tip.clone(), cx))
                .on_click(cx.listener(|window, _, _, cx| window.toggle_overlay(cx)))
                .into_any_element()
        } else {
            disabled_overlay_button(
                overlay_label,
                "In-Game Overlay",
                "Start VALORANT in Windowed Fullscreen to use the in-game overlay and shortcut.",
            )
            .into_any_element()
        };

        row()
            .gap(px(10.))
            .child(overlay_btn)
            .child(auto_overlay_switch(overlay.auto_enabled(), None, cx))
    } else {
        let mode_label = tracker.display_mode().label();
        let tip_title = format!("Overlay disabled in {mode_label} mode");
        let tip_body = "Set VALORANT to Windowed Fullscreen to enable the overlay and shortcut. Rucon detects the change automatically.";
        row()
            .gap(px(10.))
            .child(disabled_overlay_button(
                overlay_label,
                tip_title.clone(),
                tip_body,
            ))
            .child(auto_overlay_switch(
                overlay.auto_enabled(),
                Some((tip_title, tip_body)),
                cx,
            ))
    };

    let update_control = if let Some(version) = &store.update {
        let tip = format!("Install Rucon {version} and restart. A backup stays in the app folder.");
        let title = if store.downloading {
            "Updating..."
        } else if store.failed {
            "Retry update"
        } else {
            "Update & restart"
        };
        button("update", title, true)
            .tooltip(move |_, cx| tooltip_view("Rucon update", tip.clone(), cx))
            .on_click(cx.listener(|window, _, _, cx| window.install_update(cx)))
            .into_any_element()
    } else {
        bold("VALORANT", 11., colors::TEXT_SECONDARY).into_any_element()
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
                .child(update_control)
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

fn disabled_overlay_button(
    title: SharedString,
    tip_title: impl Into<SharedString>,
    tip_body: &'static str,
) -> Stateful<Div> {
    let tip_title = tip_title.into();
    row()
        .id("toggle-overlay-disabled")
        .role(Role::Button)
        .justify_center()
        .h(px(30.))
        .px(px(13.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(colors::BORDER_SUBTLE))
        .bg(rgb(colors::BG_APP))
        .opacity(0.45)
        .cursor_default()
        .tooltip(move |_, cx| tooltip_view(tip_title.clone(), tip_body, cx))
        .child(bold(title, 12., colors::TEXT_MUTED))
}

fn auto_overlay_switch(
    enabled: bool,
    disabled_reason: Option<(String, &'static str)>,
    cx: &Context<TrackerWindow>,
) -> Stateful<Div> {
    let disabled = disabled_reason.is_some();
    let (track, knob, text_color) = if disabled {
        (
            colors::BORDER_SUBTLE,
            colors::TEXT_MUTED,
            colors::TEXT_MUTED,
        )
    } else if enabled {
        (colors::ACCENT_MINT, colors::BG_APP, colors::TEXT_PRIMARY)
    } else {
        (
            colors::BTN_BORDER_ACTIVE,
            colors::TEXT_PRIMARY,
            colors::TEXT_PRIMARY,
        )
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
    let base = row()
        .id(if disabled {
            "toggle-auto-overlay-disabled"
        } else {
            "toggle-auto-overlay"
        })
        .role(Role::Switch)
        .aria_label(LABEL)
        .aria_toggled(if enabled {
            Toggled::True
        } else {
            Toggled::False
        })
        .h(px(30.))
        .px(px(5.))
        .gap(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgba(0x0000_0000))
        .child(label(LABEL, 13., text_color))
        .child(switch);

    if let Some((tip_title, tip_body)) = disabled_reason {
        return base
            .opacity(0.45)
            .cursor_default()
            .tooltip(move |_, cx| tooltip_view(tip_title.clone(), tip_body, cx));
    }

    base.focusable()
        .tab_index(0)
        .cursor_pointer()
        .hover(|s| s.bg(rgb(colors::BTN_BG_PRESSED)))
        .focus_visible(|s| {
            s.border_color(rgb(colors::ACCENT_MINT))
                .bg(rgb(colors::BTN_BG_HOVER))
        })
        .tooltip(|_, cx| tooltip_view(
            LABEL,
            "Open the overlay automatically during agent select and match loading while VALORANT is focused.",
            cx,
        ))
        .on_click(cx.listener(|window, _, _, cx| window.toggle_auto_overlay(cx)))
}
