use crate::{
    assets::vectors,
    ui::{
        TrackerWindow,
        components::{bold, button, label, row},
        theme::{colors, layout},
    },
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, Connection, HistoryState, Phase, Tab, Tracker};

pub(in crate::ui) fn render(tracker: &Tracker, cx: &Context<TrackerWindow>) -> Div {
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
                window.tracker.history(),
                HistoryState::Idle | HistoryState::Error(_)
            ) {
                window.request_history();
            }
            window.dispatch(Action::SetTab(Tab::History), cx);
        }),
    );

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
                .gap(px(8.))
                .child(div().size(px(7.)).rounded_full().bg(rgb(dot_color)))
                .child(label(status, 13., colors::TEXT_SECONDARY)),
        )
}
