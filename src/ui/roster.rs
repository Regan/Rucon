use super::{
    TrackerWindow,
    components::{bold, button, label, row},
    table::PlayerTable,
    theme::*,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, HISTORY_LIMIT, Mode, Phase, StatView, TEAM_SIZE};

impl TrackerWindow {
    pub(super) fn picker(&self, cx: &Context<Self>) -> Div {
        let mut grid = div().flex().flex_wrap().gap(px(10.));
        for mode in self.tracker.game().available_modes() {
            grid = grid.child(
                button(mode.label(), mode.label(), self.tracker.mode() == mode)
                    .on_click(Self::on_action(cx, Action::SelectMode(Some(mode)))),
            );
        }
        if !self.tracker.previewing() {
            grid = grid.child(
                button("auto", "Auto", self.tracker.auto_mode())
                    .on_click(Self::on_action(cx, Action::SelectMode(None))),
            );
        }
        div()
            .p(px(28.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(bold("Match history", 21., TEXT))
            .child(label(
                format!(
                    "Use up to {HISTORY_LIMIT} recent matches per player in the selected mode."
                ),
                14.,
                MID,
            ))
            .child(grid)
            .child(
                row().child(
                    button("cancel-pick", "Back", false)
                        .on_click(Self::on_action(cx, Action::CloseModes)),
                ),
            )
    }

    pub(super) fn roster(&self, cx: &Context<Self>) -> Div {
        let data = self.tracker.game();
        let select = data.phase == Phase::Select;
        let mut heading = row().gap(px(14.)).child(bold(
            if select { "Agent select" } else { "Live match" },
            23.,
            TEXT,
        ));
        if !data.map.is_empty() {
            heading = heading.child(label(data.map.clone(), 15., MID))
        }
        if let Some([a, b]) = data.score {
            heading = heading
                .child(bold(a.to_string(), 21., MINT))
                .child(label("–", 16., MID))
                .child(bold(b.to_string(), 21., RED))
        } else if data.completed > 0 {
            heading = heading.child(label(format!("{} rounds played", data.completed), 13., MID))
        }

        let mut body = div()
            .px(px(24.))
            .pb(px(16.))
            .child(
                row()
                    .h(px(60.))
                    .justify_between()
                    .child(heading)
                    .child(self.actions(cx)),
            )
            .child(self.team(true));
        if select {
            body = body
                .child(label("Opponents appear after the match starts.", 13., MUTED).mt(px(20.)))
        } else {
            body = body.child(div().mt(px(8.)).child(self.team(false)));
        }
        body
    }

    fn actions(&self, cx: &Context<Self>) -> Div {
        let mut actions = row().gap(px(6.));
        let view = self.tracker.view();
        if view == StatView::Career {
            let mode = self.tracker.mode();
            actions = actions.child(
                button("mode", mode.label(), mode == Mode::Unknown)
                    .child(label(" ▾", 11., MID))
                    .on_click(Self::on_action(cx, Action::OpenModes)),
            );
        }
        if self.tracker.game().phase == Phase::Live {
            for (value, title) in [
                (StatView::Scoreboard, "Scoreboard"),
                (StatView::Career, "Career"),
            ] {
                actions = actions.child(
                    button(title, title, view == value)
                        .on_click(Self::on_action(cx, Action::Show(value))),
                );
            }
        }
        let mask = self.tracker.masked();
        actions.child(
            button("mask", if mask { "Show names" } else { "Hide names" }, mask)
                .on_click(Self::on_action(cx, Action::ToggleMask)),
        )
    }

    fn team(&self, ally: bool) -> Div {
        let data = self.tracker.game();
        let players = data.team(ally);
        let table = PlayerTable::new(&self.tracker);
        let mut title = row().h(px(35.)).justify_between().child(bold(
            if ally { "YOUR TEAM" } else { "OPPONENTS" },
            12.,
            if ally { MINT } else { RED },
        ));
        if self.tracker.view() == StatView::Career {
            let message = match self.tracker.mode() {
                Mode::Unknown => "Choose a mode for recent stats".to_owned(),
                Mode::Legacy => "Legacy profiles  /  Unverified sample".to_owned(),
                mode => format!("{}   /   Last {HISTORY_LIMIT} matches", mode.label()),
            };
            title = title.child(label(message, 12., MID));
        }
        if data.phase == Phase::Select {
            let count = players.clone().filter(|p| p.locked).count();
            title = title.child(label(format!("{count} / {TEAM_SIZE} locked"), 12., MID));
        } else if self.tracker.view() == StatView::Scoreboard
            && let Some([k, d, a]) = data.team_totals(ally)
        {
            title = title.child(label(format!("{k} K    {d} D    {a} A"), 12., MID));
        }
        let mut block = div().flex_shrink_0().child(title).child(table.columns());
        if players.clone().next().is_none() {
            let message = if self.tracker.status().has_snapshot {
                "Waiting for roster updates…"
            } else {
                "Match detected. Player data is unavailable."
            };
            return block.child(
                row()
                    .h(px(78.))
                    .justify_center()
                    .bg(rgb(0x121c26))
                    .child(label(message, 14., MID)),
            );
        }
        for (i, player) in players.enumerate() {
            block = block.child(table.player(player, i));
        }
        block
    }
}
