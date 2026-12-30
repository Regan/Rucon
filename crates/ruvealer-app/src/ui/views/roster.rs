//! Live match and Agent Select roster view, supporting both team and FFA (Deathmatch) modes.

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
use ruvealer_core::{Action, HISTORY_LIMIT, Match, Mode, Phase, Player, Stats, Tracker};

const PLAYER_WIDTH: f32 = 186.;
const AGENT_WIDTH: f32 = 82.;
const RANK_WIDTH: f32 = 144.;
const PEAK_WIDTH: f32 = 136.;

#[derive(Clone, Copy)]
struct RosterContext {
    phase: Phase,
    career_mode: Mode,
    revealed: bool,
    ffa: bool,
}

impl RosterContext {
    const fn select(self) -> bool {
        matches!(self.phase, Phase::Select)
    }

    const fn row_height(self) -> f32 {
        if self.select() {
            layout::SELECT_ROW_HEIGHT
        } else {
            layout::LIVE_ROW_HEIGHT
        }
    }
}

/// Shared phase / map / mode / live-score title strip used by both the main
/// window and the always-on-top overlay header.
pub(in crate::ui) fn title_group(data: &Match) -> Div {
    let select = matches!(data.phase, Phase::Select);
    let ffa = data.mode.is_ffa();
    let mut heading = row().gap(px(14.)).child(bold(
        if select { "Agent select" } else { "Live match" },
        20.,
        colors::TEXT_PRIMARY,
    ));
    if !data.map.is_empty() {
        heading = heading.child(label(data.map.clone(), 15., colors::TEXT_SECONDARY));
    }
    heading = heading.child(label(data.mode.label(), 15., colors::TEXT_MUTED));
    if let Some([a, b]) = data.score {
        if ffa {
            heading = heading
                .child(bold(format!("{a} kills"), 16., colors::ACCENT_MINT).ml(px(6.)))
                .child(label(format!("Leader {b}"), 13., colors::TEXT_MUTED));
        } else {
            heading = heading
                .child(bold(a.to_string(), 20., colors::ACCENT_MINT).ml(px(6.)))
                .child(label("–", 15., colors::TEXT_SECONDARY))
                .child(bold(b.to_string(), 20., colors::ACCENT_RED));
        }
    }
    heading
}

/// Shared team / FFA roster tables rendered inside both the main window and overlay.
pub(in crate::ui) fn render_tables(tracker: &Tracker) -> Div {
    let data = tracker.game();
    let ctx = RosterContext {
        phase: data.phase,
        career_mode: data.mode.career_mode(),
        revealed: tracker.revealed(),
        ffa: data.mode.is_ffa(),
    };

    if ctx.ffa {
        let players: Vec<_> = data.players.iter().collect();
        return div().child(render_section(
            "LOBBY",
            colors::ACCENT_MINT,
            &players,
            ctx,
            0,
        ));
    }

    let allies: Vec<_> = data.team(true).collect();
    let mut container = div().child(render_section(
        "YOUR TEAM",
        colors::ACCENT_MINT,
        &allies,
        ctx,
        0,
    ));

    if ctx.select() {
        container = container.child(opponents_placeholder());
    } else {
        let enemies: Vec<_> = data.team(false).collect();
        container = container.child(div().mt(px(10.)).child(render_section(
            "OPPONENTS",
            colors::ACCENT_RED,
            &enemies,
            ctx,
            100,
        )));
    }
    container
}

pub(in crate::ui) fn render(tracker: &Tracker, cx: &Context<TrackerWindow>) -> Div {
    let data = tracker.game();
    let revealed = tracker.revealed();

    let mut bar = row()
        .h(px(layout::HEADING_HEIGHT))
        .justify_between()
        .child(title_group(data));
    if data.has_revealable_hidden() {
        bar = bar.child(
            button(
                "reveal",
                if revealed { "Revealed" } else { "Reveal" },
                revealed,
            )
            .on_click(cx.listener(|window, _, _, cx| window.dispatch(Action::ToggleReveal, cx))),
        );
    }

    div()
        .px(px(24.))
        .pb(px(16.))
        .child(bar)
        .child(render_tables(tracker))
}

fn opponents_placeholder() -> Div {
    div()
        .mt(px(12.))
        .child(
            row()
                .h(px(32.))
                .child(bold("OPPONENTS", 12., colors::ACCENT_RED)),
        )
        .child(
            row()
                .h(px(46.))
                .justify_center()
                .bg(rgb(colors::BG_CARD))
                .border_l(px(3.))
                .border_color(rgb(colors::BORDER_ENEMY))
                .child(label(
                    "Opponents appear once the match loads.",
                    13.,
                    colors::TEXT_MUTED,
                )),
        )
}

fn render_section(
    heading: &'static str,
    accent: u32,
    players: &[&Player],
    ctx: RosterContext,
    id_offset: usize,
) -> Div {
    let mut title = row()
        .h(px(35.))
        .justify_between()
        .child(bold(heading, 12., accent))
        .child(label(
            format!(
                "{}   /   Last {HISTORY_LIMIT} matches",
                ctx.career_mode.label()
            ),
            12.,
            colors::TEXT_SECONDARY,
        ));
    if ctx.select() && !ctx.ffa {
        let locked = players.iter().filter(|p| p.locked).count();
        title = title.child(label(
            format!("{locked} / {} locked", players.len()),
            12.,
            colors::TEXT_SECONDARY,
        ));
    }

    let mut block = div()
        .flex_shrink_0()
        .child(title)
        .child(columns(ctx.ffa, id_offset));
    if players.is_empty() {
        return block.child(
            row()
                .h(px(78.))
                .justify_center()
                .bg(rgb(colors::BG_CARD))
                .child(label(
                    "Waiting for players ...",
                    14.,
                    colors::TEXT_SECONDARY,
                )),
        );
    }

    let party_ids: Vec<Option<u8>> = if ctx.ffa {
        vec![None; players.len()]
    } else {
        players.iter().map(|p| p.party).collect()
    };
    for ((i, player), segments) in players.iter().enumerate().zip(party_rails(&party_ids)) {
        block = block.child(player_row(player, i, id_offset + i, ctx, segments));
    }
    block
}

fn columns(ffa: bool, id_offset: usize) -> Div {
    let left_pad = if ffa { 67. } else { 81. };
    let mut bar = row()
        .h(px(layout::TABLE_HEADER_HEIGHT))
        .pl(px(left_pad))
        .pr(px(8.))
        .bg(rgb(colors::BG_SURFACE));
    for (col_idx, (title, width)) in [
        ("PLAYER", PLAYER_WIDTH),
        ("AGENT", AGENT_WIDTH),
        ("RANK", RANK_WIDTH),
    ]
    .into_iter()
    .enumerate()
    {
        bar = bar.child(row().w(px(width)).child(glossary_label(
            ("roster-col", id_offset + col_idx),
            title,
            11.,
            colors::TEXT_SECONDARY,
            true,
        )));
    }
    for (col_idx, title) in ["K/D", "WIN %", "ACS", "HS %", "GAMES"]
        .into_iter()
        .enumerate()
    {
        bar = bar.child(stat_cell().child(glossary_label(
            ("roster-stat", id_offset + col_idx),
            title,
            11.,
            colors::TEXT_SECONDARY,
            true,
        )));
    }
    bar.child(row().pl(px(12.)).w(px(PEAK_WIDTH)).child(glossary_label(
        ("roster-peak", id_offset),
        "PEAK",
        11.,
        colors::TEXT_SECONDARY,
        true,
    )))
}

fn player_row(
    p: &Player,
    row_index: usize,
    click_id: usize,
    ctx: RosterContext,
    party: PartyCellData,
) -> Div {
    let height = ctx.row_height();
    let mut line = table_row(height, row_index, p.local, p.teammate, ctx.ffa);

    if !ctx.ffa {
        line = line.child(party_cell(("roster-party", click_id), party, height));
    }

    let (name, tag) = display_name(p, ctx.revealed);
    let name_color = if (p.hidden && !ctx.revealed) || p.riot_id.is_none() {
        colors::TEXT_SECONDARY
    } else if p.local {
        colors::ACCENT_MINT
    } else if p.hidden {
        colors::ACCENT_GOLD
    } else {
        colors::TEXT_PRIMARY
    };

    let (agent_text, agent_color) = if p.agent.is_empty() {
        (
            if ctx.select() { "Picking…" } else { "—" }.to_owned(),
            colors::TEXT_MUTED,
        )
    } else if ctx.select() && !p.locked {
        (p.agent.clone(), colors::ACCENT_GOLD)
    } else {
        (p.agent.clone(), colors::TEXT_SECONDARY)
    };

    line = line
        .child(
            row()
                .w(px(52.))
                .flex_shrink_0()
                .child(assets::agent_portrait(
                    &p.agent,
                    if ctx.select() { 45. } else { 39. },
                    p.local || (!ctx.ffa && p.teammate),
                )),
        )
        .child(player_link(
            "player-name",
            click_id,
            PLAYER_WIDTH,
            name,
            tag,
            name_color,
            p.tracker_url(ctx.revealed),
        ))
        .child(
            label(agent_text, 13., agent_color)
                .w(px(AGENT_WIDTH))
                .truncate(),
        )
        .child(div().w(px(RANK_WIDTH)).child(rank_badge(p.rank, p.rr)));

    let status_message = match p.stats {
        Stats::Ready(c) => {
            for value in [
                format!("{:.2}", c.kd),
                format!("{}%", c.win),
                c.acs.to_string(),
                format_hs(c.hs),
                c.games.to_string(),
            ] {
                line = line.child(stat_cell().child(bold(value, 14., colors::TEXT_PRIMARY)));
            }
            None
        }
        Stats::Loading => Some("Loading career …".to_owned()),
        Stats::Empty => Some(format!("No recent {} matches", ctx.career_mode.label())),
        Stats::Unavailable => Some("Career unavailable".to_owned()),
    };
    if let Some(message) = status_message {
        line = line.child(stat_cell().child(label(message, 12., colors::TEXT_MUTED)));
    }

    line.child(
        div()
            .w(px(PEAK_WIDTH))
            .pl(px(12.))
            .child(rank_badge(p.peak, None)),
    )
}

fn display_name(p: &Player, revealed: bool) -> (String, String) {
    if p.hidden && (!revealed || p.riot_id.is_none()) {
        return ("Hidden player".into(), String::new());
    }
    match p.visible_riot_id(revealed) {
        Some(id) => (id.name().to_owned(), format!("#{}", id.tag())),
        None if p.local => ("You".into(), String::new()),
        None => ("Loading …".into(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::display_name;
    use ruvealer_core::{Player, RiotId};

    #[test]
    fn names_split_tags_and_reveal_hidden_players_on_demand() {
        let mut player = Player {
            riot_id: RiotId::parse("Ace#123"),
            ..Default::default()
        };
        assert_eq!(display_name(&player, false), ("Ace".into(), "#123".into()));
        player.hidden = true;
        assert_eq!(
            display_name(&player, false),
            ("Hidden player".into(), String::new())
        );
        assert_eq!(display_name(&player, true), ("Ace".into(), "#123".into()));
        player.riot_id = None;
        assert_eq!(
            display_name(&player, true),
            ("Hidden player".into(), String::new())
        );
    }
}
