use super::{
    TrackerWindow,
    components::{bold, button, label, row},
    portraits, table,
    theme::*,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Connection, HistoryEntry, HistoryState, Mode, Outcome, ScoreboardPlayer};
use std::time::{SystemTime, UNIX_EPOCH};

const SB_PLAYER_WIDTH: f32 = 186.;
const SB_AGENT_WIDTH: f32 = 76.;
const SB_RANK_WIDTH: f32 = 128.;

impl TrackerWindow {
    pub(super) fn history(&self, cx: &Context<Self>) -> Div {
        if let Some(id) = self.tracker.selected_match()
            && let Some(entry) = self.tracker.history().find(id)
        {
            return self.history_detail(entry, cx);
        }
        self.history_list(cx)
    }

    fn history_list(&self, cx: &Context<Self>) -> Div {
        let state = self.tracker.history();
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
            .h(px(56.))
            .justify_between()
            .child(
                row()
                    .gap(px(14.))
                    .child(bold("Match history", 23., TEXT))
                    .child(label("Click a match to inspect the scoreboard", 13., MUTED)),
            )
            .child(refresh);

        let mut body = div().px(px(24.)).pb(px(20.)).child(heading);

        if entries.is_empty() {
            let message = if !self.tracker.previewing()
                && matches!(
                    self.tracker.connection(),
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
                    .bg(rgb(0x121c26))
                    .rounded(px(6.))
                    .child(label(message, 14., MID)),
            );
        }

        let mut list = div().flex().flex_col().gap(px(6.));
        for (i, entry) in entries.iter().enumerate() {
            list = list.child(self.history_row(entry, i, cx));
        }
        body = body.child(list);
        if loading {
            body = body.child(
                row()
                    .h(px(40.))
                    .justify_center()
                    .child(label("Loading more matches …", 12., MUTED)),
            );
        }
        body
    }

    fn history_row(&self, entry: &HistoryEntry, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let (outcome_text, accent) = match entry.outcome {
            Outcome::Win => ("WIN", MINT),
            Outcome::Loss => ("LOSS", RED),
            Outcome::Draw => ("DRAW", GOLD),
        };
        let [k, d, a] = entry.local_kda;
        let kd = f32::from(k) / f32::from(d.max(1));
        let score_el = if entry.mode == Mode::Deathmatch {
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
                .child(bold(entry.score[0].to_string(), 17., MINT))
                .child(label("–", 14., MID))
                .child(bold(entry.score[1].to_string(), 17., RED))
        };
        let when = format_time_ago(entry.started_ms);
        let match_id = entry.match_id.clone();

        row()
            .id(("history-match", i))
            .h(px(64.))
            .pl(px(12.))
            .pr(px(16.))
            .bg(rgb(if i.is_multiple_of(2) {
                0x17232f
            } else {
                0x141e29
            }))
            .hover(|s| s.bg(rgb(0x1f2f3f)))
            .cursor_pointer()
            .border_l(px(4.))
            .border_color(rgb(accent))
            .on_click(cx.listener(move |window, _, _, cx| {
                window.tracker.open_match(match_id.clone());
                cx.notify();
            }))
            .child(
                row()
                    .w(px(54.))
                    .flex_shrink_0()
                    .child(portraits::portrait(&entry.local_agent, 44., true)),
            )
            .child(
                div()
                    .w(px(176.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(bold(entry.map.clone(), 15., TEXT))
                            .child(bold(outcome_text, 11., accent)),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(label(entry.mode.label(), 12., MID))
                            .child(label(when, 11., MUTED)),
                    ),
            )
            .child(score_el)
            .child(
                div()
                    .w(px(130.))
                    .pl(px(10.))
                    .child(table::rank(entry.local_rank, None)),
            )
            .child(stat_col("K / D / A", format!("{k} / {d} / {a}")))
            .child(stat_col("K/D", format!("{kd:.2}")))
            .child(stat_col("ACS", entry.local_acs.to_string()))
            .child(stat_col("HS %", format!("{}%", entry.local_hs)))
            .child(label("›", 18., MUTED).ml(px(8.)))
    }

    fn history_detail(&self, entry: &HistoryEntry, cx: &Context<Self>) -> Div {
        let (outcome_text, accent) = match entry.outcome {
            Outcome::Win => ("VICTORY", MINT),
            Outcome::Loss => ("DEFEAT", RED),
            Outcome::Draw => ("DRAW", GOLD),
        };
        let back = button("history-back", "← Back", false).on_click(cx.listener(
            |window, _, _, cx| {
                window.tracker.close_match();
                cx.notify();
            },
        ));
        let mut heading = row()
            .gap(px(14.))
            .child(back)
            .child(bold(entry.map.clone(), 22., TEXT))
            .child(label(entry.mode.label(), 15., MUTED))
            .child(bold(outcome_text, 13., accent));
        if entry.mode != Mode::Deathmatch {
            heading = heading
                .child(bold(entry.score[0].to_string(), 20., MINT).ml(px(4.)))
                .child(label("–", 15., MID))
                .child(bold(entry.score[1].to_string(), 20., RED));
        }
        let when = format_time_ago(entry.started_ms);
        if !when.is_empty() {
            heading = heading.child(label(when, 13., MUTED).ml(px(6.)));
        }

        let mut body = div()
            .px(px(24.))
            .pb(px(20.))
            .child(row().h(px(56.)).child(heading));

        if entry.mode == Mode::Deathmatch {
            let players: Vec<_> = entry.players.iter().collect();
            body = body.child(scoreboard_section("PLAYERS", MINT, &players, 0));
        } else {
            let allies: Vec<_> = entry.team(true).collect();
            let enemies: Vec<_> = entry.team(false).collect();
            body = body
                .child(scoreboard_section("YOUR TEAM", MINT, &allies, 0))
                .child(div().mt(px(10.)).child(scoreboard_section(
                    "OPPONENTS",
                    RED,
                    &enemies,
                    100,
                )));
        }
        body
    }
}

fn stat_col(title: &'static str, value: String) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(label(title, 10., MUTED))
        .child(bold(value, 14., TEXT))
}

fn cell() -> Div {
    row().flex_1().min_w_0().justify_center()
}

fn scoreboard_columns() -> Div {
    let mut bar = row().h(px(31.)).pl(px(73.)).pr(px(8.)).bg(rgb(BAR));
    for (title, w) in [
        ("PLAYER", SB_PLAYER_WIDTH),
        ("AGENT", SB_AGENT_WIDTH),
        ("RANK", SB_RANK_WIDTH),
    ] {
        bar = bar.child(bold(title, 11., MID).w(px(w)));
    }
    for title in ["ACS", "K", "D", "A", "K/D", "HS %", "ADR"] {
        bar = bar.child(cell().child(bold(title, 11., MID)));
    }
    bar
}

fn scoreboard_section(
    heading: &'static str,
    color: u32,
    players: &[&ScoreboardPlayer],
    id_offset: usize,
) -> Div {
    let mut block = div()
        .flex_shrink_0()
        .child(row().h(px(34.)).child(bold(heading, 12., color)))
        .child(scoreboard_columns());
    for (i, p) in players.iter().enumerate() {
        block = block.child(scoreboard_row(p, i, id_offset + i));
    }
    block
}

fn scoreboard_row(p: &ScoreboardPlayer, i: usize, click_id: usize) -> Div {
    let party_pip: AnyElement = match p.party {
        Some(id) => row()
            .w(px(14.))
            .flex_shrink_0()
            .justify_center()
            .child(
                div()
                    .w(px(4.))
                    .h(px(24.))
                    .rounded(px(2.))
                    .bg(rgb(table::party_color(id))),
            )
            .into_any_element(),
        None => div().w(px(14.)).flex_shrink_0().into_any_element(),
    };

    let (name_text, tag_text) = match p.riot_id() {
        Some((n, t)) => (n.to_string(), format!("#{t}")),
        None if p.local => ("You".into(), String::new()),
        None => ("Hidden player".into(), String::new()),
    };
    let name_color = if p.local {
        MINT
    } else if p.name.is_empty() {
        MID
    } else {
        TEXT
    };
    let name_row = row()
        .w(px(SB_PLAYER_WIDTH))
        .pr(px(10.))
        .overflow_hidden()
        .gap(px(4.))
        .child(bold(name_text, 14., name_color).truncate())
        .child(label(tag_text, 11., MUTED).truncate());
    let name_el: AnyElement = match p.tracker_url() {
        Some(url) => name_row
            .id(("sb-player", click_id))
            .cursor_pointer()
            .hover(|s| s.underline().text_color(rgb(MINT)))
            .on_click(move |_, _, cx| cx.open_url(&url))
            .into_any_element(),
        None => name_row.into_any_element(),
    };

    let mut line = row()
        .h(px(44.))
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
        .child(party_pip)
        .child(
            row()
                .w(px(52.))
                .flex_shrink_0()
                .child(portraits::portrait(&p.agent, 38., p.teammate)),
        )
        .child(name_el)
        .child(
            label(
                if p.agent.is_empty() {
                    "—".to_owned()
                } else {
                    p.agent.clone()
                },
                13.,
                MID,
            )
            .w(px(SB_AGENT_WIDTH))
            .truncate(),
        )
        .child(div().w(px(SB_RANK_WIDTH)).child(table::rank(p.rank, None)));

    for v in [
        p.acs.to_string(),
        p.kills.to_string(),
        p.deaths.to_string(),
        p.assists.to_string(),
        format!("{:.2}", p.kd()),
        format!("{}%", p.hs),
        p.adr.to_string(),
    ] {
        line = line.child(cell().child(bold(v, 14., TEXT)));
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
