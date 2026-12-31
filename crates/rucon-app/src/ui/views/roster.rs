//! Live match and Agent Select roster view, supporting both team and FFA (Deathmatch) modes.

use crate::ui::{
    components::{
        PartyCellData, bold, format_hs, glossary_label, label,
        player_table::{self, Identity, LIVE, RowLayout},
        rank_badge, row, stat_cell, table_header_bar,
    },
    theme::{colors, layout},
};
use gpui::{prelude::*, *};
use rucon_core::{HISTORY_LIMIT, Match, Mode, Phase, Player, Stats, Tracker};

const PEAK_WIDTH: f32 = 136.;

#[derive(Clone, Copy, PartialEq, Eq)]
struct RosterContext {
    phase: Phase,
    career_mode: Mode,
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
        ffa: data.mode.is_ffa(),
    };

    let mut container = div().child(render_section(&data.players, ctx, true));
    if !ctx.ffa {
        container = container.child(if ctx.select() {
            opponents_placeholder()
        } else {
            div()
                .mt(px(10.))
                .child(render_section(&data.players, ctx, false))
        });
    }
    container
}

pub(in crate::ui) fn render(tracker: &Tracker) -> Div {
    let bar = row()
        .h(px(layout::HEADING_HEIGHT))
        .child(title_group(tracker.game()));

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

fn render_section(data: &std::sync::Arc<[Player]>, ctx: RosterContext, ally: bool) -> Div {
    let (heading, accent, id_offset) = if ctx.ffa {
        ("LOBBY", colors::ACCENT_MINT, 0)
    } else if ally {
        ("YOUR TEAM", colors::ACCENT_MINT, 0)
    } else {
        ("OPPONENTS", colors::ACCENT_RED, 100)
    };
    let players: Vec<_> = data
        .iter()
        .enumerate()
        .filter(|(_, p)| ctx.ffa || p.teammate == ally)
        .collect();
    let mut title = row()
        .h(px(35.))
        .justify_between()
        .child(bold(heading, 12., accent))
        .child(label(
            format!(
                "{}   /   Up to {HISTORY_LIMIT} recent matches",
                ctx.career_mode.label()
            ),
            12.,
            colors::TEXT_SECONDARY,
        ));
    if ctx.select() && !ctx.ffa {
        let locked = players.iter().filter(|(_, p)| p.locked).count();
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
                .child(label("Waiting for players…", 14., colors::TEXT_SECONDARY)),
        );
    }

    let rails = player_table::rails(ctx.ffa, players.iter().map(|(_, p)| p.party));
    for ((i, (index, _)), segments) in players.into_iter().enumerate().zip(rails) {
        block = block.child(RowInput {
            players: data.clone(),
            index,
            row_index: i,
            click_id: id_offset + i,
            ctx,
            party: segments,
        });
    }
    block
}

fn columns(ffa: bool, id_offset: usize) -> Div {
    table_header_bar(
        ffa,
        "roster-col",
        "roster-stat",
        id_offset,
        &LIVE.headings(),
        &["K/D", "WIN %", "ACS", "HS %"],
    )
    .child(
        row()
            .flex_shrink_0()
            .pl(px(12.))
            .w(px(PEAK_WIDTH))
            .child(glossary_label(
                ("roster-peak", id_offset),
                "PEAK",
                11.,
                colors::TEXT_SECONDARY,
                true,
            )),
    )
}

/// Keep the rendered subtree while only the score or another row changes.
/// GPUI also invalidates it when bounds, text style or asset availability change.
#[derive(IntoElement)]
struct RowInput {
    players: std::sync::Arc<[Player]>,
    index: usize,
    row_index: usize,
    click_id: usize,
    ctx: RosterContext,
    party: PartyCellData,
}

struct PlayerRow {
    player: Player,
    row_index: usize,
    click_id: usize,
    ctx: RosterContext,
    party: PartyCellData,
}

impl RenderOnce for RowInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = StyleRefinement::default()
            .w_full()
            .h(px(self.ctx.row_height()));
        let slot = window.use_keyed_state(("live-row", self.click_id), cx, |_, _| {
            None::<Entity<PlayerRow>>
        });
        let player = &self.players[self.index];
        // Reuse the cached `Entity<PlayerRow>` verbatim when its inputs are unchanged
        // so `.cached(style)` hits GPUI's prepaint/paint cache. When any field changes,
        // swap in a fresh entity so GPUI renders it immediately in this same Prepaint
        // pass instead of reusing stale cached quads until an unrelated redraw.
        let row = slot.update(cx, |cached, cx| {
            if let Some(row) = cached {
                let old = row.read(cx);
                if old.player == *player
                    && old.row_index == self.row_index
                    && old.click_id == self.click_id
                    && old.ctx == self.ctx
                    && old.party == self.party
                {
                    return row.clone();
                }
            }
            let row = cx.new(|_| PlayerRow {
                player: player.clone(),
                row_index: self.row_index,
                click_id: self.click_id,
                ctx: self.ctx,
                party: self.party,
            });
            *cached = Some(row.clone());
            row
        });
        row.cached(style)
    }
}

impl Render for PlayerRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        player_row(
            &self.player,
            self.row_index,
            self.click_id,
            self.ctx,
            self.party.clone(),
        )
    }
}

fn player_row(
    p: &Player,
    row_index: usize,
    click_id: usize,
    ctx: RosterContext,
    party: PartyCellData,
) -> Div {
    let (name, tag) = display_name(p);
    let name_color = if p.local {
        colors::ACCENT_MINT
    } else if p.visible_riot_id().is_none() {
        colors::TEXT_SECONDARY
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

    let mut line = player_table::identity(
        LIVE,
        RowLayout {
            height: ctx.row_height(),
            index: row_index,
            click_id,
            party,
            ffa: ctx.ffa,
        },
        Identity {
            local: p.local,
            teammate: p.teammate,
            name,
            tag,
            name_color,
            url: p.tracker_url(),
            account_level: p.account_level,
            agent: &p.agent,
            agent_text,
            agent_color,
            portrait_size: if ctx.select() { 45. } else { 39. },
            tier: p.rank,
            rr: p.rr,
        },
    );
    let status_message = match p.stats {
        Stats::Ready(c) => {
            for value in [
                format!("{:.2}", c.kd),
                format!("{}%", c.win),
                c.acs.to_string(),
                format_hs(c.hs),
            ] {
                line = line.child(stat_cell().child(bold(value, 14., colors::TEXT_PRIMARY)));
            }
            None
        }
        Stats::Loading => Some("Loading career…".to_owned()),
        Stats::Empty => Some(format!("No recent {} matches", ctx.career_mode.label())),
        Stats::Unavailable => Some("Career unavailable".to_owned()),
    };
    if let Some(message) = status_message {
        line = line.child(
            stat_cell()
                .px(px(6.))
                .child(label(message, 12., colors::TEXT_MUTED).truncate()),
        );
    }

    // GPUI lays a cached subtree out as a root, outside the table's stretch rules.
    line.w_full().child(
        div()
            .w(px(PEAK_WIDTH))
            .flex_shrink_0()
            .pl(px(12.))
            .child(rank_badge(p.peak, None)),
    )
}

fn display_name(p: &Player) -> (String, String) {
    if p.hidden {
        return ("Hidden player".into(), String::new());
    }
    match p.visible_riot_id() {
        Some(id) => (id.name().to_owned(), format!("#{}", id.tag())),
        None if p.local => ("You".into(), String::new()),
        None if p.name_unavailable => ("Unavailable".into(), String::new()),
        None => ("Loading…".into(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::display_name;
    use rucon_core::{Player, RiotId};

    #[test]
    fn names_split_tags_and_never_show_hidden_ids() {
        let mut player = Player {
            riot_id: RiotId::parse("Ace#123"),
            ..Default::default()
        };
        assert_eq!(display_name(&player), ("Ace".into(), "#123".into()));
        player.hidden = true;
        assert_eq!(
            display_name(&player),
            ("Hidden player".into(), String::new())
        );
        player.riot_id = None;
        assert_eq!(
            display_name(&player),
            ("Hidden player".into(), String::new())
        );
    }
}
