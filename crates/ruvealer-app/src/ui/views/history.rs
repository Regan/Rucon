//! Match History list and full Post-Game Scoreboard detail view.

use crate::{
    assets,
    ui::{
        TrackerWindow,
        components::{
            PartyCellData, bold, button, format_hs, glossary_label, label, party_cell, party_rails,
            player_link, rank_badge, row, stat_cell, table_row,
        },
        theme::{colors, layout},
    },
};
use gpui::{prelude::*, *};
use ruvealer_core::{
    Action, Connection, HistoryEntry, HistoryState, Outcome, ScoreboardPlayer, Tracker,
};
use std::time::{SystemTime, UNIX_EPOCH};

const SB_PLAYER_WIDTH: f32 = 186.;
const SB_AGENT_WIDTH: f32 = 76.;
const SB_RANK_WIDTH: f32 = 128.;

pub(in crate::ui) fn render(tracker: &Tracker, cx: &Context<TrackerWindow>) -> Div {
    if let Some(id) = tracker.selected_match()
        && let Some(entry) = tracker.history().find(id)
    {
        return render_detail(entry, cx);
    }
    render_list(tracker, cx)
}

fn render_list(tracker: &Tracker, cx: &Context<TrackerWindow>) -> Div {
    let state = tracker.history();
    let loading = state.is_loading();
    let entries = state.entries();

    let refresh = button(
        "history-refresh",
        if loading { "Loading …" } else { "Refresh" },
        false,
    )
    .on_click(cx.listener(|window, _, _, cx| {
        if !window.tracker.history().is_loading() {
            window.request_history();
            cx.notify();
        }
    }));

    let heading = row()
        .h(px(layout::HEADING_HEIGHT))
        .justify_between()
        .child(
            row()
                .gap(px(14.))
                .child(bold("Match history", 23., colors::TEXT_PRIMARY))
                .child(label(
                    "Click a match to inspect the scoreboard",
                    13.,
                    colors::TEXT_MUTED,
                )),
        )
        .child(refresh);

    let mut body = div().px(px(24.)).pb(px(20.)).child(heading);

    if entries.is_empty() {
        let message = if !tracker.previewing()
            && matches!(
                tracker.connection(),
                Connection::ClientClosed | Connection::GameClosed
            ) {
            "Start VALORANT to view your match history.".to_owned()
        } else {
            match state {
                HistoryState::Idle | HistoryState::Loading(_) => {
                    "Loading recent matches …".to_owned()
                }
                HistoryState::Ready(_) => "No recent matches found.".to_owned(),
                HistoryState::Error(e) => format!("Could not load match history: {e}"),
            }
        };
        return body.child(
            row()
                .h(px(120.))
                .justify_center()
                .bg(rgb(colors::BG_CARD))
                .rounded(px(6.))
                .child(label(message, 14., colors::TEXT_SECONDARY)),
        );
    }

    let mut list = div().flex().flex_col().gap(px(6.));
    for (i, entry) in entries.iter().enumerate() {
        list = list.child(history_card(entry, i, cx));
    }
    body = body.child(list);
    if loading {
        body = body.child(row().h(px(40.)).justify_center().child(label(
            "Loading more matches …",
            12.,
            colors::TEXT_MUTED,
        )));
    }
    body
}

fn history_card(entry: &HistoryEntry, i: usize, cx: &Context<TrackerWindow>) -> Stateful<Div> {
    let (outcome_text, accent) = outcome_style(entry.outcome, false);
    let [k, d, a] = entry.local_kda;
    let kd = f32::from(k) / f32::from(d.max(1));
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
    let when = format_time_ago(entry.started_ms);
    let match_id = entry.match_id.clone();

    let mut card = row()
        .id(("history-match", i))
        .h(px(64.))
        .pl(px(12.))
        .pr(px(16.))
        .bg(rgb(if i.is_multiple_of(2) {
            colors::ROW_EVEN
        } else {
            colors::ROW_ODD
        }))
        .hover(|s| s.bg(rgb(colors::ROW_HOVER)))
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
        .child(score_el)
        .child(
            div()
                .w(px(124.))
                .pl(px(10.))
                .child(rank_badge(entry.local_rank, entry.local_rr)),
        )
        .child(metric_stack(
            "K / D / A",
            format!("{k} / {d} / {a}"),
            i * 4,
        ))
        .child(metric_stack("K/D", format!("{kd:.2}"), i * 4 + 1))
        .child(metric_stack("ACS", entry.local_acs.to_string(), i * 4 + 2))
        .child(metric_stack("HS %", hs, i * 4 + 3));

    if let Some(url) = entry.tracker_url() {
        card = card.child(
            button(("history-open-match", i), "Open match ↗", false)
                .h(px(26.))
                .px(px(10.))
                .ml(px(8.))
                .flex_shrink_0()
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&url);
                }),
        );
    }

    card.child(label("›", 18., colors::TEXT_MUTED).ml(px(8.)))
}

fn render_detail(entry: &HistoryEntry, cx: &Context<TrackerWindow>) -> Div {
    let (outcome_text, accent) = outcome_style(entry.outcome, true);
    let back = button("history-back", "← Back", false)
        .on_click(cx.listener(|window, _, _, cx| window.dispatch(Action::CloseMatch, cx)));
    let mut heading = row()
        .gap(px(14.))
        .child(back)
        .child(bold(entry.map.clone(), 22., colors::TEXT_PRIMARY))
        .child(label(entry.mode.label(), 15., colors::TEXT_MUTED))
        .child(bold(outcome_text, 13., accent));
    if entry.mode.is_ffa() {
        heading = heading.child(
            bold(
                format!("{} kills", entry.score[0]),
                16.,
                colors::ACCENT_MINT,
            )
            .ml(px(4.)),
        );
    } else {
        heading = heading
            .child(bold(entry.score[0].to_string(), 20., colors::ACCENT_MINT).ml(px(4.)))
            .child(label("–", 15., colors::TEXT_SECONDARY))
            .child(bold(entry.score[1].to_string(), 20., colors::ACCENT_RED));
    }
    let when = format_time_ago(entry.started_ms);
    if !when.is_empty() {
        heading = heading.child(label(when, 13., colors::TEXT_MUTED).ml(px(6.)));
    }

    let mut header_bar = row()
        .h(px(layout::HEADING_HEIGHT))
        .justify_between()
        .child(heading);
    if let Some(url) = entry.tracker_url() {
        header_bar = header_bar.child(
            button("history-detail-open-match", "Open match ↗", false)
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
    }

    let mut body = div().px(px(24.)).pb(px(20.)).child(header_bar);

    if entry.mode.is_ffa() {
        let players: Vec<_> = entry.players.iter().collect();
        body = body.child(scoreboard_section(
            "PLAYERS",
            colors::ACCENT_MINT,
            &players,
            true,
            0,
        ));
    } else {
        let allies: Vec<_> = entry.team(true).collect();
        let enemies: Vec<_> = entry.team(false).collect();
        body = body
            .child(scoreboard_section(
                "YOUR TEAM",
                colors::ACCENT_MINT,
                &allies,
                false,
                0,
            ))
            .child(div().mt(px(10.)).child(scoreboard_section(
                "OPPONENTS",
                colors::ACCENT_RED,
                &enemies,
                false,
                100,
            )));
    }
    body
}

const fn outcome_style(outcome: Outcome, verbose: bool) -> (&'static str, u32) {
    match (outcome, verbose) {
        (Outcome::Win, false) => ("WIN", colors::ACCENT_MINT),
        (Outcome::Win, true) => ("VICTORY", colors::ACCENT_MINT),
        (Outcome::Loss, false) => ("LOSS", colors::ACCENT_RED),
        (Outcome::Loss, true) => ("DEFEAT", colors::ACCENT_RED),
        (Outcome::Draw, _) => ("DRAW", colors::ACCENT_GOLD),
    }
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

fn scoreboard_columns(ffa: bool, id_offset: usize) -> Div {
    let mut bar = row()
        .h(px(layout::TABLE_HEADER_HEIGHT))
        .pl(px(if ffa { 67. } else { 81. }))
        .pr(px(8.))
        .bg(rgb(colors::BG_SURFACE));
    for (col_idx, (title, w)) in [
        ("PLAYER", SB_PLAYER_WIDTH),
        ("AGENT", SB_AGENT_WIDTH),
        ("RANK", SB_RANK_WIDTH),
    ]
    .into_iter()
    .enumerate()
    {
        bar = bar.child(row().w(px(w)).child(glossary_label(
            ("sb-col", id_offset + col_idx),
            title,
            11.,
            colors::TEXT_SECONDARY,
            true,
        )));
    }
    let headers: &[&str] = if ffa {
        &["ACS", "K", "D", "A", "K/D"]
    } else {
        &["ACS", "K", "D", "A", "K/D", "HS %", "ADR"]
    };
    for (col_idx, &title) in headers.iter().enumerate() {
        bar = bar.child(stat_cell().child(glossary_label(
            ("sb-stat", id_offset + col_idx),
            title,
            11.,
            colors::TEXT_SECONDARY,
            true,
        )));
    }
    bar
}

fn scoreboard_section(
    heading: &'static str,
    accent: u32,
    players: &[&ScoreboardPlayer],
    ffa: bool,
    id_offset: usize,
) -> Div {
    let mut block = div()
        .flex_shrink_0()
        .child(row().h(px(34.)).child(bold(heading, 12., accent)))
        .child(scoreboard_columns(ffa, id_offset));
    let party_ids: Vec<Option<u8>> = if ffa {
        vec![None; players.len()]
    } else {
        players.iter().map(|p| p.party).collect()
    };
    for ((i, p), segments) in players.iter().enumerate().zip(party_rails(&party_ids)) {
        block = block.child(scoreboard_row(p, i, id_offset + i, ffa, segments));
    }
    block
}

fn scoreboard_row(
    p: &ScoreboardPlayer,
    i: usize,
    click_id: usize,
    ffa: bool,
    party: PartyCellData,
) -> Div {
    let (name_text, tag_text) = match &p.riot_id {
        Some(id) => (id.name().to_owned(), format!("#{}", id.tag())),
        None if p.local => ("You".into(), String::new()),
        None => ("Hidden player".into(), String::new()),
    };
    let name_color = if p.local {
        colors::ACCENT_MINT
    } else if p.riot_id.is_none() {
        colors::TEXT_SECONDARY
    } else {
        colors::TEXT_PRIMARY
    };

    let mut line = table_row(layout::LIVE_ROW_HEIGHT, i, p.local, p.teammate, ffa);

    if !ffa {
        line = line.child(party_cell(
            ("sb-party", click_id),
            party,
            layout::LIVE_ROW_HEIGHT,
        ));
    }

    line = line
        .child(
            row()
                .w(px(52.))
                .flex_shrink_0()
                .child(assets::agent_portrait(
                    &p.agent,
                    38.,
                    p.local || (!ffa && p.teammate),
                )),
        )
        .child(player_link(
            "sb-player",
            click_id,
            SB_PLAYER_WIDTH,
            name_text,
            tag_text,
            name_color,
            p.tracker_url(),
        ))
        .child(
            label(
                if p.agent.is_empty() {
                    "—".to_owned()
                } else {
                    p.agent.clone()
                },
                13.,
                colors::TEXT_SECONDARY,
            )
            .w(px(SB_AGENT_WIDTH))
            .truncate(),
        )
        .child(div().w(px(SB_RANK_WIDTH)).child(rank_badge(p.rank, p.rr)));

    let mut stats = vec![
        p.acs.to_string(),
        p.kills.to_string(),
        p.deaths.to_string(),
        p.assists.to_string(),
        format!("{:.2}", p.kd()),
    ];
    if !ffa {
        stats.push(format_hs(p.hs));
        stats.push(p.adr.to_string());
    }
    for v in stats {
        line = line.child(stat_cell().child(bold(v, 14., colors::TEXT_PRIMARY)));
    }
    line
}

fn format_time_ago(started_ms: u64) -> String {
    if started_ms == 0 {
        return String::new();
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let secs = now_ms.saturating_sub(started_ms) / 1000;
    if secs < 60 {
        "Just now".into()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}
