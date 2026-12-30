use super::{
    art,
    components::{bold, label, row},
    portraits,
    theme::*,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Mode, Phase, Player, StatView, Tracker};

const PLAYER_WIDTH: f32 = 171.;
const AGENT_WIDTH: f32 = 79.;
const RANK_WIDTH: f32 = 129.;

fn rank(tier: Option<u8>) -> Div {
    let Some(t) = tier.filter(|t| (3..=27).contains(t)) else {
        return label(if tier == Some(0) { "Unrated" } else { "—" }, 13., MUTED);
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
    row()
        .gap(px(7.))
        .child(art::badge(color))
        .child(bold(name, 12., color))
}

fn cell() -> Div {
    row().flex_1().min_w_0().justify_center()
}

pub(super) struct PlayerTable {
    select: bool,
    view: StatView,
    mode: Mode,
    masked: bool,
}

impl PlayerTable {
    pub(super) fn new(tracker: &Tracker) -> Self {
        Self {
            select: tracker.game().phase == Phase::Select,
            view: tracker.view(),
            mode: tracker.mode(),
            masked: tracker.masked(),
        }
    }

    pub(super) fn columns(&self) -> Div {
        let career = self.view == StatView::Career;
        let select = self.select;
        let labels: &[&str] = if career {
            &["K/D", "WIN %", "ACS", "HS %", "GAMES"]
        } else {
            &["KILLS", "DEATHS", "ASSISTS", "K/D"]
        };
        let mut bar = row().h(px(31.)).pl(px(61.)).pr(px(8.)).bg(rgb(BAR));
        for (title, w) in [
            ("PLAYER", PLAYER_WIDTH),
            ("AGENT", AGENT_WIDTH),
            ("RANK", RANK_WIDTH),
        ] {
            bar = bar.child(bold(title, 11., MID).w(px(w)));
        }
        for &title in labels {
            bar = bar.child(cell().child(bold(title, 11., MID)))
        }
        if career {
            bar = bar.child(row().pl(px(12.)).w(px(RANK_WIDTH)).child(bold(
                if select { "PICK" } else { "PEAK" },
                11.,
                MID,
            )))
        }
        bar
    }

    pub(super) fn player(&self, p: &Player, i: usize) -> Div {
        let select = self.select;
        let hidden = p.name.is_empty();
        let (name, tag) = display_name(p, i, self.masked);
        let line = row()
            .h(px(if select { 54. } else { 41. }))
            .pl(px(6.))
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
            .child({
                let face =
                    portraits::portrait(&p.agent, if select { 45. } else { 39. }, p.teammate);
                row().w(px(52.)).flex_shrink_0().child(face)
            })
            .child(
                row()
                    .w(px(PLAYER_WIDTH))
                    .pr(px(10.))
                    .overflow_hidden()
                    .gap(px(4.))
                    .child(
                        bold(
                            name,
                            14.,
                            if hidden {
                                MID
                            } else if p.local {
                                MINT
                            } else {
                                TEXT
                            },
                        )
                        .truncate(),
                    )
                    .child(label(tag, 11., MUTED).truncate()),
            )
            .child(
                label(
                    if p.agent.is_empty() && !select {
                        "—".to_owned()
                    } else if p.agent.is_empty() {
                        "Picking…".to_owned()
                    } else {
                        p.agent.clone()
                    },
                    13.,
                    MID,
                )
                .w(px(AGENT_WIDTH))
                .truncate(),
            )
            .child(div().w(px(RANK_WIDTH)).child(rank(p.rank)));

        match self.view {
            StatView::Career => self.career_cells(line, p),
            StatView::Scoreboard => scoreboard_cells(line, p),
        }
    }

    fn career_cells(&self, mut line: Div, p: &Player) -> Div {
        let select = self.select;
        let mode = self.mode;
        let hidden = p.name.is_empty();
        let accent = if p.teammate { MINT } else { RED };
        if let Some(c) = p.career_for(mode) {
            for v in [
                format!("{:.2}", c.kd),
                format!("{}%", c.win),
                c.acs.to_string(),
                format!("{}%", c.hs),
                c.games.to_string(),
            ] {
                line = line.child(cell().child(bold(v, 14., TEXT)))
            }
        } else {
            line = line.child(cell().child(label(
                if hidden {
                    "Private player"
                } else if mode == Mode::Unknown {
                    "Select a mode"
                } else if !p.career.is_empty() {
                    "No matches in this mode"
                } else {
                    "No shared stats"
                },
                12.,
                MUTED,
            )));
        }
        let last = if select {
            if p.agent.is_empty() {
                label("—", 12., MID)
            } else if p.locked {
                bold("Locked", 12., accent)
            } else {
                label("Selecting", 12., GOLD)
            }
        } else {
            rank(p.career.first().and_then(|c| c.peak))
        };
        line.child(div().w(px(RANK_WIDTH)).pl(px(12.)).child(last))
    }
}

fn scoreboard_cells(mut line: Div, p: &Player) -> Div {
    if let Some([k, d, a]) = p.kda {
        let ratio = if d == 0 {
            "—".into()
        } else {
            format!("{:.2}", k as f32 / d as f32)
        };
        for v in [k.to_string(), d.to_string(), a.to_string(), ratio] {
            line = line.child(cell().child(bold(v, 14., TEXT)));
        }
    } else {
        line = line.child(cell().child(label("Waiting for scoreboard", 12., MUTED)))
    }

    line
}

fn display_name(p: &Player, i: usize, mask: bool) -> (String, String) {
    let hidden = p.name.is_empty();
    if mask || hidden {
        (
            if p.local {
                "You".into()
            } else if hidden {
                "Hidden player".into()
            } else {
                format!("Player {}", i + 1)
            },
            String::new(),
        )
    } else {
        match p.name.rsplit_once('#') {
            Some((n, t)) => (n.to_string(), format!("#{t}")),
            None => (p.name.clone(), String::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Player, display_name};

    #[test]
    fn masking_never_displays_a_tag_or_reveals_a_missing_name() {
        let mut player = Player {
            name: "Ace#123".into(),
            ..Default::default()
        };
        assert_eq!(
            display_name(&player, 1, false),
            ("Ace".into(), "#123".into())
        );
        assert_eq!(
            display_name(&player, 1, true),
            ("Player 2".into(), String::new())
        );
        player.name.clear();
        for masked in [false, true] {
            assert_eq!(
                display_name(&player, 1, masked),
                ("Hidden player".into(), String::new())
            );
        }
    }
}
