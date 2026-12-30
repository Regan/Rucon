use super::{
    art,
    components::{bold, label, row},
    portraits,
    theme::*,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Mode, Player, Stats};

const PLAYER_WIDTH: f32 = 186.;
const AGENT_WIDTH: f32 = 82.;
const RANK_WIDTH: f32 = 144.;
const PEAK_WIDTH: f32 = 136.;
const PARTY_COLORS: [u32; 5] = [MINT, GOLD, 0xb59aff, 0xff7ea8, 0x70dcea];

pub(super) fn party_color(id: u8) -> u32 {
    PARTY_COLORS[usize::from(id) % PARTY_COLORS.len()]
}

pub(super) fn rank(tier: Option<u8>, rr: Option<u16>) -> Div {
    let Some(t) = tier.filter(|t| (3..=27).contains(t)) else {
        if tier == Some(0) {
            let mut r = row().gap(px(7.));
            if let Some(emblem) = portraits::rank_icon(0, 24.) {
                r = r.child(emblem);
            }
            return r.child(label("Unrated", 12., MUTED));
        }
        return label("—", 13., MUTED);
    };
    let (name, color) = [
        ("Iron", 0xababaf),
        ("Bronze", 0xd7986d),
        ("Silver", 0xc2d3e5),
        ("Gold", GOLD),
        ("Platinum", 0x70dcea),
        ("Diamond", 0xb59aff),
        ("Ascendant", 0x5ee2a2),
        ("Immortal", 0xff708c),
        ("Radiant", 0xffedab),
    ][(t / 3 - 1) as usize];
    let name = if t == 27 {
        name.to_string()
    } else {
        format!("{name} {}", t % 3 + 1)
    };
    let mut text = div().flex().flex_col().child(bold(name, 12., color));
    if let Some(rr) = rr {
        text = text.child(label(format!("{rr} RR"), 11., MID));
    }
    let mut r = row().gap(px(8.));
    if let Some(emblem) = portraits::rank_icon(t, 26.) {
        r = r.child(emblem);
    }
    r.child(text)
}

fn cell() -> Div {
    row().flex_1().min_w_0().justify_center()
}

pub(super) fn columns() -> Div {
    let mut bar = row().h(px(31.)).pl(px(75.)).pr(px(8.)).bg(rgb(BAR));
    for (title, w) in [
        ("PLAYER", PLAYER_WIDTH),
        ("AGENT", AGENT_WIDTH),
        ("RANK", RANK_WIDTH),
    ] {
        bar = bar.child(bold(title, 11., MID).w(px(w)));
    }
    for title in ["K/D", "WIN %", "ACS", "HS %", "GAMES"] {
        bar = bar.child(cell().child(bold(title, 11., MID)));
    }
    bar.child(
        row()
            .pl(px(12.))
            .w(px(PEAK_WIDTH))
            .child(bold("PEAK", 11., MID)),
    )
}

fn name_cell(p: &Player, i: usize, revealed: bool) -> AnyElement {
    let (name, tag) = display_name(p, revealed);
    let color = if (p.hidden && !revealed) || p.name.is_empty() {
        MID
    } else if p.local {
        MINT
    } else if p.hidden {
        GOLD
    } else {
        TEXT
    };
    let content = row()
        .w(px(PLAYER_WIDTH))
        .pr(px(10.))
        .overflow_hidden()
        .gap(px(4.))
        .child(bold(name, 14., color).truncate())
        .child(label(tag, 11., MUTED).truncate());
    match p.tracker_url(revealed) {
        // Clicking any visible or revealed Riot ID opens the player's Tracker.gg profile.
        Some(url) => content
            .id(("player-name", i))
            .cursor_pointer()
            .hover(|s| s.underline().text_color(rgb(MINT)))
            .on_click(move |_, _, cx| cx.open_url(&url))
            .into_any_element(),
        None => content.into_any_element(),
    }
}

fn agent_cell(p: &Player, select: bool) -> Div {
    let (text, color) = if p.agent.is_empty() {
        (if select { "Picking…" } else { "—" }.to_owned(), MUTED)
    } else if select && !p.locked {
        // Hovered but not yet locked in.
        (p.agent.clone(), GOLD)
    } else {
        (p.agent.clone(), MID)
    };
    label(text, 13., color).w(px(AGENT_WIDTH)).truncate()
}

pub(super) fn player(
    p: &Player,
    i: usize,
    select: bool,
    mode: Mode,
    revealed: bool,
    joins_top: bool,
    joins_bottom: bool,
) -> Div {
    let height = if select { 54. } else { 44. };
    let bracket: AnyElement = match p.party {
        Some(id) => art::party_bracket(party_color(id), joins_top, joins_bottom, height)
            .into_any_element(),
        None => div().w(px(16.)).flex_shrink_0().into_any_element(),
    };
    let mut line = row()
        .h(px(height))
        .pl(px(4.))
        .pr(px(8.))
        .bg(rgb(if p.local {
            0x193436
        } else if i.is_multiple_of(2) {
            0x17232f
        } else {
            0x141e29
        }))
        .border_l(px(3.))
        .border_color(rgb(if p.local {
            MINT
        } else if p.teammate {
            0x256459
        } else {
            0x753644
        }))
        .child(bracket)
        .child(
            row()
                .w(px(52.))
                .flex_shrink_0()
                .child(portraits::portrait(
                    &p.agent,
                    if select { 45. } else { 39. },
                    p.teammate,
                )),
        )
        .child(name_cell(p, i + if p.teammate { 0 } else { 100 }, revealed))
        .child(agent_cell(p, select))
        .child(div().w(px(RANK_WIDTH)).child(rank(p.rank, p.rr)));

    let message = match p.stats {
        Stats::Ready(c) => {
            for v in [
                format!("{:.2}", c.kd),
                format!("{}%", c.win),
                c.acs.to_string(),
                format!("{}%", c.hs),
                c.games.to_string(),
            ] {
                line = line.child(cell().child(bold(v, 14., TEXT)));
            }
            None
        }
        Stats::Loading => Some("Loading career …".to_owned()),
        Stats::Empty => Some(format!("No recent {} matches", mode.label())),
        Stats::Unavailable => Some("Career unavailable".to_owned()),
    };
    if let Some(message) = message {
        line = line.child(cell().child(label(message, 12., MUTED)));
    }
    line.child(
        div()
            .w(px(PEAK_WIDTH))
            .pl(px(12.))
            .child(rank(p.peak, None)),
    )
}

fn display_name(p: &Player, revealed: bool) -> (String, String) {
    if p.hidden && (!revealed || p.name.is_empty()) {
        return ("Hidden player".into(), String::new());
    }
    match p.riot_id(revealed) {
        Some((n, t)) => (n.to_string(), format!("#{t}")),
        None if p.local => ("You".into(), String::new()),
        None => ("Loading …".into(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Player, display_name};

    #[test]
    fn names_split_tags_and_reveal_hidden_players_on_demand() {
        let mut player = Player {
            name: "Ace#123".into(),
            ..Default::default()
        };
        assert_eq!(display_name(&player, false), ("Ace".into(), "#123".into()));
        player.hidden = true;
        assert_eq!(
            display_name(&player, false),
            ("Hidden player".into(), String::new())
        );
        assert_eq!(display_name(&player, true), ("Ace".into(), "#123".into()));
        player.name.clear();
        assert_eq!(
            display_name(&player, true),
            ("Hidden player".into(), String::new())
        );
    }
}
