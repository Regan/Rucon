//! Live match and Agent Select roster view, supporting both team and FFA (Deathmatch) modes.

use crate::{
    assets::{self, vectors},
    ui::{
        TrackerWindow,
        components::{bold, button, label, player_link, rank_badge, row, stat_cell},
        theme::{colors, layout, party_color},
    },
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, HISTORY_LIMIT, Mode, Phase, Player, Stats, Tracker};

const PLAYER_WIDTH: f32 = 186.;
const AGENT_WIDTH: f32 = 82.;
const RANK_WIDTH: f32 = 144.;
const PEAK_WIDTH: f32 = 136.;

pub(in crate::ui) fn render(tracker: &Tracker, cx: &Context<TrackerWindow>) -> Div {
    let data = tracker.game();
    let select = data.phase == Phase::Select;
    let ffa = data.mode.is_ffa();

    let mut heading = row().gap(px(14.)).child(bold(
        if select { "Agent select" } else { "Live match" },
        23.,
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
                .child(bold(a.to_string(), 21., colors::ACCENT_MINT).ml(px(6.)))
                .child(label("–", 16., colors::TEXT_SECONDARY))
                .child(bold(b.to_string(), 21., colors::ACCENT_RED));
        }
    }

    let mut bar = row()
        .h(px(layout::HEADING_HEIGHT))
        .justify_between()
        .child(heading);
    if data.has_revealable_hidden() {
        let revealed = tracker.revealed();
        bar = bar.child(
            button(
                "reveal",
                if revealed { "Revealed" } else { "Reveal" },
                revealed,
            )
            .on_click(cx.listener(|window, _, _, cx| window.dispatch(Action::ToggleReveal, cx))),
        );
    }

    let mut body = div().px(px(24.)).pb(px(16.)).child(bar);
    if ffa {
        let players: Vec<_> = data.players.iter().collect();
        return body.child(render_section(
            "LOBBY",
            colors::ACCENT_MINT,
            &players,
            data.phase,
            data.mode.career_mode(),
            tracker.revealed(),
            true,
            0,
        ));
    }

    let allies: Vec<_> = data.team(true).collect();
    body = body.child(render_section(
        "YOUR TEAM",
        colors::ACCENT_MINT,
        &allies,
        data.phase,
        data.mode.career_mode(),
        tracker.revealed(),
        false,
        0,
    ));

    if select {
        body = body.child(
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
                ),
        );
    } else {
        let enemies: Vec<_> = data.team(false).collect();
        body = body.child(div().mt(px(10.)).child(render_section(
            "OPPONENTS",
            colors::ACCENT_RED,
            &enemies,
            data.phase,
            data.mode.career_mode(),
            tracker.revealed(),
            false,
            100,
        )));
    }
    body
}

#[allow(clippy::too_many_arguments)]
fn render_section(
    heading: &'static str,
    accent: u32,
    players: &[&Player],
    phase: Phase,
    career_mode: Mode,
    revealed: bool,
    ffa: bool,
    id_offset: usize,
) -> Div {
    let select = phase == Phase::Select;
    let mut title = row()
        .h(px(35.))
        .justify_between()
        .child(bold(heading, 12., accent))
        .child(label(
            format!("{}   /   Last {HISTORY_LIMIT} matches", career_mode.label()),
            12.,
            colors::TEXT_SECONDARY,
        ));
    if select && !ffa {
        let locked = players.iter().filter(|p| p.locked).count();
        title = title.child(label(
            format!("{locked} / {} locked", players.len()),
            12.,
            colors::TEXT_SECONDARY,
        ));
    }

    let mut block = div().flex_shrink_0().child(title).child(columns(ffa));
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

    for (i, player) in players.iter().enumerate() {
        let joins_top =
            !ffa && player.party.is_some() && i > 0 && players[i - 1].party == player.party;
        let joins_bottom = !ffa
            && player.party.is_some()
            && i + 1 < players.len()
            && players[i + 1].party == player.party;
        block = block.child(player_row(
            player,
            i,
            id_offset + i,
            select,
            ffa,
            career_mode,
            revealed,
            joins_top,
            joins_bottom,
        ));
    }
    block
}

fn columns(ffa: bool) -> Div {
    let left_pad = if ffa { 67. } else { 81. };
    let mut bar = row()
        .h(px(layout::TABLE_HEADER_HEIGHT))
        .pl(px(left_pad))
        .pr(px(8.))
        .bg(rgb(colors::BG_SURFACE));
    for (title, width) in [
        ("PLAYER", PLAYER_WIDTH),
        ("AGENT", AGENT_WIDTH),
        ("RANK", RANK_WIDTH),
    ] {
        bar = bar.child(bold(title, 11., colors::TEXT_SECONDARY).w(px(width)));
    }
    for title in ["K/D", "WIN %", "ACS", "HS %", "GAMES"] {
        bar = bar.child(stat_cell().child(bold(title, 11., colors::TEXT_SECONDARY)));
    }
    bar.child(
        row()
            .pl(px(12.))
            .w(px(PEAK_WIDTH))
            .child(bold("PEAK", 11., colors::TEXT_SECONDARY)),
    )
}

#[allow(clippy::too_many_arguments)]
fn player_row(
    p: &Player,
    i: usize,
    click_id: usize,
    select: bool,
    ffa: bool,
    mode: Mode,
    revealed: bool,
    joins_top: bool,
    joins_bottom: bool,
) -> Div {
    let height = if select {
        layout::SELECT_ROW_HEIGHT
    } else {
        layout::LIVE_ROW_HEIGHT
    };
    let mut line = row()
        .h(px(height))
        .pl(px(if ffa { 6. } else { 4. }))
        .pr(px(8.))
        .bg(rgb(if p.local {
            colors::ROW_LOCAL
        } else if i.is_multiple_of(2) {
            colors::ROW_EVEN
        } else {
            colors::ROW_ODD
        }))
        .border_l(px(3.))
        .border_color(rgb(if p.local {
            colors::ACCENT_MINT
        } else if ffa {
            colors::BORDER_SUBTLE
        } else if p.teammate {
            colors::BORDER_ALLY
        } else {
            colors::BORDER_ENEMY
        }));

    if !ffa {
        let bracket: AnyElement = match p.party {
            Some(id) => vectors::party_bracket(party_color(id), joins_top, joins_bottom, height)
                .into_any_element(),
            None => div().w(px(16.)).flex_shrink_0().into_any_element(),
        };
        line = line.child(bracket);
    }

    let (name, tag) = display_name(p, revealed);
    let name_color = if (p.hidden && !revealed) || p.riot_id.is_none() {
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
            if select { "Picking…" } else { "—" }.to_owned(),
            colors::TEXT_MUTED,
        )
    } else if select && !p.locked {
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
                    if select { 45. } else { 39. },
                    p.local || (!ffa && p.teammate),
                )),
        )
        .child(player_link(
            "player-name",
            click_id,
            PLAYER_WIDTH,
            name,
            tag,
            name_color,
            p.tracker_url(revealed),
        ))
        .child(
            label(agent_text, 13., agent_color)
                .w(px(AGENT_WIDTH))
                .truncate(),
        )
        .child(div().w(px(RANK_WIDTH)).child(rank_badge(p.rank, p.rr)));

    let status_message = match p.stats {
        Stats::Ready(c) => {
            let hs = c.hs.map_or_else(|| "—".into(), |h| format!("{h}%"));
            for value in [
                format!("{:.2}", c.kd),
                format!("{}%", c.win),
                c.acs.to_string(),
                hs,
                c.games.to_string(),
            ] {
                line = line.child(stat_cell().child(bold(value, 14., colors::TEXT_PRIMARY)));
            }
            None
        }
        Stats::Loading => Some("Loading career …".to_owned()),
        Stats::Empty => Some(format!("No recent {} matches", mode.label())),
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
