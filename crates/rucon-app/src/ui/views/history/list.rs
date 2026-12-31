//! Personal recent matches list view.

use super::{format_time_ago_at, now_millis, open_match_button, outcome_style};
use crate::{
    assets,
    ui::{
        TrackerWindow,
        components::{bold, button, format_hs, glossary_label, label, rank_badge, row, scrollbar},
        theme::{colors, layout},
    },
};
use gpui::{prelude::*, *};
use rucon_core::{Action, Connection, HistoryEntry, HistoryState, Tracker};

pub(super) fn render_list(
    tracker: &Tracker,
    scroll: &ScrollHandle,
    cx: &Context<TrackerWindow>,
) -> Div {
    let state = tracker.history();
    let loading = state.is_loading();
    let entries = state.entries();

    let refresh = button(
        "history-refresh",
        if loading { "Loading…" } else { "Refresh" },
        false,
    )
    .on_click(cx.listener(|window, _, _, cx| {
        if !window.tracker(cx).history().is_loading() {
            window.request_history(cx);
            cx.notify();
        }
    }));

    let heading = row()
        .h(px(layout::HEADING_HEIGHT))
        .flex_shrink_0()
        .justify_between()
        .child(
            row()
                .gap(px(14.))
                .child(bold("Match history", 23., colors::TEXT_PRIMARY))
                .child(label(
                    if matches!(state, HistoryState::Partial(_)) {
                        "Some matches couldn’t be refreshed. Try again shortly."
                    } else if entries.len() > layout::HISTORY_VISIBLE_ROWS {
                        "Scroll for older matches · Click a match to see its scoreboard"
                    } else {
                        "Click a match to inspect the scoreboard"
                    },
                    13.,
                    colors::TEXT_MUTED,
                )),
        )
        .child(refresh);

    let body = div()
        .h_full()
        .flex()
        .flex_col()
        .px(px(24.))
        .pb(px(layout::HISTORY_BOTTOM_PAD))
        .child(heading);

    if entries.is_empty() {
        let message = match tracker.connection() {
            Connection::ClientClosed | Connection::GameClosed => {
                "Start VALORANT to view your match history.".to_owned()
            }
            Connection::Error(e) => format!("Connection issue: {e}"),
            Connection::Connected => match state {
                HistoryState::Idle | HistoryState::Loading(_) => {
                    "Loading recent matches…".to_owned()
                }
                HistoryState::Ready(_) | HistoryState::Partial(_) => {
                    "No recent matches found.".to_owned()
                }
                HistoryState::Error(e) => format!("Could not load match history: {e}"),
            },
        };
        return body.child(
            row()
                .min_h(px(120.))
                .px(px(24.))
                .py(px(16.))
                .justify_center()
                .bg(rgb(colors::BG_CARD))
                .rounded(px(6.))
                .child(
                    div()
                        .max_w(px(680.))
                        .text_center()
                        .text_size(px(14.))
                        .text_color(rgb(colors::TEXT_SECONDARY))
                        .child(message),
                ),
        );
    }

    let mut list = div()
        .id("history-list")
        .flex()
        .flex_col()
        .h_full()
        .pr(px(24.))
        .gap(px(layout::HISTORY_CARD_GAP))
        .overflow_y_scroll()
        .track_scroll(scroll);
    let now_ms = now_millis();
    for (i, entry) in entries.iter().enumerate() {
        list = list.child(history_card(entry, i, now_ms, cx));
    }
    // Extend the scroll target into the right gutter so the wheel works over the thumb.
    body.child(
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .mr(px(-24.))
            .child(list)
            .child(scrollbar::render("history-scrollbar", scroll.clone())),
    )
}

fn history_card(
    entry: &HistoryEntry,
    i: usize,
    now_ms: u64,
    cx: &Context<TrackerWindow>,
) -> Stateful<Div> {
    let (outcome_text, accent) = outcome_style(entry.outcome, false);
    let [k, d, a] = entry.local_kda;
    let kd = entry.local_kd();
    let hs = format_hs(entry.local_hs);

    let score_el = if entry.mode.is_ffa() {
        row().w(px(86.)).justify_center().child(bold(
            format!("{} kills", entry.score[0]),
            15.,
            accent,
        ))
    } else {
        row()
            .w(px(86.))
            .justify_center()
            .gap(px(5.))
            .child(bold(entry.score[0].to_string(), 17., colors::ACCENT_MINT))
            .child(label("–", 14., colors::TEXT_SECONDARY))
            .child(bold(entry.score[1].to_string(), 17., colors::ACCENT_RED))
    };
    let when = format_time_ago_at(entry.started_ms, now_ms);
    let match_id = entry.match_id.clone();

    let mut card = row()
        .id(("history-match", i))
        .role(Role::Button)
        .focusable()
        .tab_index(0)
        .h(px(layout::HISTORY_CARD_HEIGHT))
        .flex_shrink_0()
        .pl(px(12.))
        .pr(px(16.))
        .bg(rgb(if i.is_multiple_of(2) {
            colors::ROW_EVEN
        } else {
            colors::ROW_ODD
        }))
        .hover(|s| s.bg(rgb(colors::ROW_HOVER)))
        .focus_visible(|s| {
            s.bg(rgb(colors::ROW_HOVER))
                .border_color(rgb(colors::ACCENT_MINT))
        })
        .cursor_pointer()
        .border_l(px(4.))
        .border_color(rgb(accent))
        .on_click(cx.listener(move |window, _, _, cx| {
            window.dispatch(Action::OpenMatch(match_id.clone()), cx);
        }))
        .child(
            row()
                .w(px(54.))
                .flex_shrink_0()
                .child(assets::agent_portrait(&entry.local_agent, 44., true)),
        )
        .child(
            div()
                .w(px(156.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(bold(entry.map.clone(), 15., colors::TEXT_PRIMARY))
                        .child(bold(outcome_text, 11., accent)),
                )
                .child(
                    row()
                        .gap(px(8.))
                        .child(label(entry.mode.label(), 12., colors::TEXT_SECONDARY))
                        .child(label(when, 11., colors::TEXT_MUTED)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.))
                .child(score_el)
                .when_some(entry.local_rr_change, |score, delta| {
                    score.child(super::rr_change(delta))
                }),
        )
        .child(
            div()
                .w(px(124.))
                .pl(px(10.))
                .child(rank_badge(entry.local_rank, entry.local_rr)),
        )
        .child(metric_stack("K / D / A", format!("{k} / {d} / {a}"), i * 4).min_w(px(76.)))
        .child(metric_stack("K/D", format!("{kd:.2}"), i * 4 + 1))
        .child(metric_stack("ACS", entry.local_acs.to_string(), i * 4 + 2))
        .child(metric_stack("HS %", hs, i * 4 + 3));

    if let Some(url) = entry.tracker_url() {
        card = card.child(open_match_button(
            ("history-open-match", i),
            url,
            true,
            true,
        ));
    }

    card.child(label("›", 18., colors::TEXT_MUTED).ml(px(8.)))
}

fn metric_stack(title: &'static str, value: String, tooltip_id: usize) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(glossary_label(
            ("history-metric", tooltip_id),
            title,
            10.,
            colors::TEXT_MUTED,
            false,
        ))
        .child(bold(value, 14., colors::TEXT_PRIMARY))
}
