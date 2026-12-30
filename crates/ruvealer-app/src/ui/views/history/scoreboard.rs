//! Full Post-Game Scoreboard detail view for a single historical match.

use super::{format_time_ago, open_match_button, outcome_style};
use crate::{
    assets,
    ui::{
        TrackerWindow,
        components::{
            PartyCellData, bold, button, format_hs, label, party_cell, party_rails, player_link,
            rank_badge, row, stat_cell, table_header_bar, table_row,
        },
        theme::{colors, layout},
    },
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, HistoryEntry, ScoreboardPlayer};

const SB_PLAYER_WIDTH: f32 = 186.;
const SB_AGENT_WIDTH: f32 = 76.;
const SB_RANK_WIDTH: f32 = 128.;

pub(super) fn render_detail(entry: &HistoryEntry, cx: &Context<TrackerWindow>) -> Div {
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
            &[
                ("PLAYER", SB_PLAYER_WIDTH),
                ("AGENT", SB_AGENT_WIDTH),
                ("RANK", SB_RANK_WIDTH),
            ],
            stat_cols,
        ));
    let party_ids: Vec<Option<u8>> = if ffa {
        vec![None; players.len()]
    } else {
        players.iter().map(|p| p.party).collect()
    };
    for ((i, p), party) in players.iter().enumerate().zip(party_rails(&party_ids)) {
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
