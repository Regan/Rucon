use super::{
    TrackerWindow,
    components::{bold, button, label, row},
    table,
    theme::*,
};
use gpui::{prelude::*, *};
use ruvealer_core::{HISTORY_LIMIT, Phase};

impl TrackerWindow {
    pub(super) fn roster(&self, cx: &Context<Self>) -> Div {
        let data = self.tracker.game();
        let select = data.phase == Phase::Select;
        let mut heading = row().gap(px(14.)).child(bold(
            if select { "Agent select" } else { "Live match" },
            23.,
            TEXT,
        ));
        if !data.map.is_empty() {
            heading = heading.child(label(data.map.clone(), 15., MID));
        }
        heading = heading.child(label(data.mode.label(), 15., MUTED));
        if let Some([a, b]) = data.score {
            heading = heading
                .child(bold(a.to_string(), 21., MINT).ml(px(6.)))
                .child(label("–", 16., MID))
                .child(bold(b.to_string(), 21., RED));
        }

        let mut bar = row().h(px(56.)).justify_between().child(heading);
        if data.has_revealable_hidden() {
            let revealed = self.tracker.revealed();
            bar = bar.child(
                button("reveal", if revealed { "Revealed" } else { "Reveal" }, revealed).on_click(
                    cx.listener(|window, _, _, cx| {
                        window.tracker.toggle_reveal();
                        cx.notify();
                    }),
                ),
            );
        }

        let mut body = div()
            .px(px(24.))
            .pb(px(16.))
            .child(bar)
            .child(self.team(true));
        if select {
            body = body.child(
                div()
                    .mt(px(12.))
                    .child(row().h(px(32.)).child(bold("OPPONENTS", 12., RED)))
                    .child(
                        row()
                            .h(px(46.))
                            .justify_center()
                            .bg(rgb(0x121c26))
                            .border_l(px(3.))
                            .border_color(rgb(0x753644))
                            .child(label(
                                "Opponents appear once the match loads.",
                                13.,
                                MUTED,
                            )),
                    ),
            );
        } else {
            body = body.child(div().mt(px(10.)).child(self.team(false)));
        }
        body
    }

    fn team(&self, ally: bool) -> Div {
        let data = self.tracker.game();
        let players: Vec<_> = data.team(ally).collect();
        let career = data.mode.career_mode();
        let mut title = row()
            .h(px(35.))
            .justify_between()
            .child(bold(
                if ally { "YOUR TEAM" } else { "OPPONENTS" },
                12.,
                if ally { MINT } else { RED },
            ))
            .child(label(
                format!("{}   /   Last {HISTORY_LIMIT} matches", career.label()),
                12.,
                MID,
            ));
        if data.phase == Phase::Select && ally {
            let count = players.iter().filter(|p| p.locked).count();
            let total = players.len();
            title = title.child(label(format!("{count} / {total} locked"), 12., MID));
        }
        let mut block = div()
            .flex_shrink_0()
            .child(title)
            .child(table::columns());
        if players.is_empty() {
            return block.child(
                row()
                    .h(px(78.))
                    .justify_center()
                    .bg(rgb(0x121c26))
                    .child(label("Waiting for players ...", 14., MID)),
            );
        }
        for (i, player) in players.iter().enumerate() {
            let joins_top = player.party.is_some()
                && i > 0
                && players[i - 1].party == player.party;
            let joins_bottom = player.party.is_some()
                && i + 1 < players.len()
                && players[i + 1].party == player.party;
            block = block.child(table::player(
                player,
                i,
                data.phase == Phase::Select,
                career,
                self.tracker.revealed(),
                joins_top,
                joins_bottom,
            ));
        }
        block
    }
}
