//! Full Post-Game Scoreboard detail view for a single historical match.

use super::{format_time_ago, open_match_button, outcome_style};
use crate::{
    assets::vectors,
    ui::{
        TrackerWindow,
        components::{
            PartyCellData, bold, button, format_hs, label,
            player_table::{self, HISTORY, Identity, RowLayout},
            row, stat_cell, table_header_bar,
        },
        theme::{colors, layout},
    },
};
use gpui::{prelude::*, *};
use rucon_core::{Action, HistoryEntry, ScoreboardPlayer};

pub(super) fn render_detail(entry: &HistoryEntry, cx: &Context<TrackerWindow>) -> Div {
    let (outcome_text, accent) = outcome_style(entry.outcome, true);
    let back = button("history-back", "", false)
        .gap(px(6.))
        .child(vectors::arrow_left(12., colors::TEXT_SECONDARY))
        .child(bold("Back", 12., colors::TEXT_SECONDARY))
        .on_click(cx.listener(|window, _, _, cx| window.dispatch(Action::CloseMatch, cx)));
    let mut heading = row()
        .gap(px(14.))
        .child(back)
        .child(bold(entry.map.clone(), 22., colors::TEXT_PRIMARY))
        .child(label(entry.mode.label(), 15., colors::TEXT_MUTED))
        .child(bold(outcome_text, 13., accent));
    if entry.mode.is_ffa() {
        heading = heading
            .child(
                bold(
                    format!("{} kills", entry.score[0]),
                    16.,
                    colors::ACCENT_MINT,
                )
                .ml(px(4.)),
            )
            .child(label(
                format!("Leader {}", entry.score[1]),
                13.,
                colors::TEXT_MUTED,
            ));
    } else {
        heading = heading
            .child(bold(entry.score[0].to_string(), 20., colors::ACCENT_MINT).ml(px(4.)))
            .child(label("–", 15., colors::TEXT_SECONDARY))
            .child(bold(entry.score[1].to_string(), 20., colors::ACCENT_RED));
    }
    if let Some(delta) = entry.local_rr_change {
        heading = heading.child(super::rr_change(delta));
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
        header_bar = header_bar.child(open_match_button(
            "history-detail-open-match",
            url,
            false,
            false,
        ));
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

fn scoreboard_section(
    heading: &'static str,
    accent: u32,
    players: &[&ScoreboardPlayer],
    ffa: bool,
    id_offset: usize,
) -> Div {
    let stat_cols: &[&str] = if ffa {
        &["ACS", "K", "D", "A", "K/D"]
    } else {
        &["ACS", "K", "D", "A", "K/D", "HS %", "ADR"]
    };
    let mut block = div()
        .flex_shrink_0()
        .child(
            row()
                .h(px(layout::SECTION_HEADER_HEIGHT))
                .child(bold(heading, 12., accent)),
        )
        .child(table_header_bar(
            ffa,
            "sb-col",
            "sb-stat",
            id_offset,
            &HISTORY.headings(),
            stat_cols,
        ));
    if players.is_empty() {
        return block.child(
            row()
                .h(px(54.))
                .justify_center()
                .bg(rgb(colors::BG_CARD))
                .child(label("No players recorded.", 13., colors::TEXT_MUTED)),
        );
    }
    let rails = player_table::rails(ffa, players.iter().map(|p| p.party));
    for ((i, p), party) in players.iter().enumerate().zip(rails) {
        block = block.child(scoreboard_row(p, i, id_offset + i, ffa, party));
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

    let mut line = player_table::identity(
        HISTORY,
        RowLayout {
            height: layout::LIVE_ROW_HEIGHT,
            index: i,
            click_id,
            party,
            ffa,
        },
        Identity {
            local: p.local,
            teammate: p.teammate,
            name: name_text,
            tag: tag_text,
            name_color,
            url: p.tracker_url(),
            account_level: p.account_level,
            agent: &p.agent,
            agent_text: if p.agent.is_empty() {
                "—".into()
            } else {
                p.agent.clone()
            },
            agent_color: colors::TEXT_SECONDARY,
            portrait_size: 38.,
            tier: p.rank,
            rr: p.rr,
        },
    )
    .child(stat_cell().child(bold(p.acs.to_string(), 14., colors::TEXT_PRIMARY)))
    .child(stat_cell().child(bold(p.kills.to_string(), 14., colors::TEXT_PRIMARY)))
    .child(stat_cell().child(bold(p.deaths.to_string(), 14., colors::TEXT_PRIMARY)))
    .child(stat_cell().child(bold(p.assists.to_string(), 14., colors::TEXT_PRIMARY)))
    .child(stat_cell().child(bold(format!("{:.2}", p.kd()), 14., colors::TEXT_PRIMARY)));
    if !ffa {
        line = line
            .child(stat_cell().child(bold(format_hs(p.hs), 14., colors::TEXT_PRIMARY)))
            .child(stat_cell().child(bold(p.adr.to_string(), 14., colors::TEXT_PRIMARY)));
    }
    line
}
