use super::{
    TrackerWindow, art,
    components::{bold, button, label, row},
    theme::*,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, HISTORY_LIMIT, Panel, Phase, Preview};

impl TrackerWindow {
    pub(super) fn header(&self, cx: &Context<Self>) -> Div {
        let data = self.tracker.game();
        let demo = self.tracker.previewing();
        let mut controls = row().gap(px(8.));
        if demo {
            controls = controls.child(bold("SAMPLE DATA", 11., GOLD).mr(px(6.)));
            for (phase, preview, title) in [
                (Phase::Select, Preview::Select, "Agent select"),
                (Phase::Live, Preview::Live, "Live match"),
            ] {
                controls = controls.child(
                    button(title, title, data.phase == phase)
                        .on_click(Self::on_action(cx, Action::Preview(preview))),
                );
            }
        } else {
            let status = match data.phase {
                Phase::Waiting => "Waiting",
                Phase::Select => "Agent select",
                Phase::Live => "In match",
            };
            controls =
                controls
                    .child(div().size(px(7.)).rounded_full().bg(rgb(
                        if data.phase == Phase::Waiting {
                            MUTED
                        } else {
                            MINT
                        },
                    )))
                    .child(label(status, 13., MID).mr(px(12.)));
        }

        let (title, action) = if demo {
            ("Exit preview", Action::ExitPreview)
        } else {
            ("Preview", Action::Preview(Preview::Live))
        };
        controls =
            controls.child(button("preview", title, false).on_click(Self::on_action(cx, action)));
        row()
            .h(px(60.))
            .flex_shrink_0()
            .justify_between()
            .px(px(24.))
            .bg(rgb(BAR))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .gap(px(10.))
                    .child(art::mark())
                    .child(bold("RUVEALER", 18., TEXT))
                    .child(div().mx(px(6.)).w(px(1.)).h(px(18.)).bg(rgb(0x344352)))
                    .child(bold("VALORANT", 11., MID)),
            )
            .child(controls)
    }

    pub(super) fn waiting() -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .pb(px(34.))
            .child(art::radar())
            .child(bold("WAITING FOR THE NEXT MATCH ...", 23., RED).mt(px(24.)))
            .child(
                label(
                    "Join a match to see stats of your teammates and opponents.",
                    15.,
                    MID,
                )
                .mt(px(10.)),
            )
    }

    pub(super) fn help(cx: &Context<Self>) -> Div {
        let sections = [
            ("01    Match detection", "Start VALORANT normally. Ruvealer reads the game log for match phase, map and completed rounds. Returning to the lobby clears the roster.".to_owned()),
            ("02    Rosters and scores", "The game log identifies the match phase, but does not list the players. This build has no direct live roster connection. Preview uses fictional players and never fills a real match.".to_owned()),
            ("03    Career stats", format!("Career uses up to {HISTORY_LIMIT} recent games per mode from available local records. No player history is downloaded by this build.")),
        ];
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .mx_auto()
            .max_w(px(670.))
            .p(px(32.))
            .child(bold("Data sources", 23., TEXT));
        for (heading, detail) in sections {
            content = content.child(bold(heading, 15., MINT)).child(detail);
        }
        content.child(
            button("back", "Back to tracker", true)
                .on_click(Self::on_action(cx, Action::ToggleHelp)),
        )
    }

    pub(super) fn footer(&self, cx: &Context<Self>) -> Div {
        let data = self.tracker.status();
        let help = self.tracker.panel() == Panel::Help;
        let status = if self.tracker.previewing() {
            "Preview only   /   Fictional players and stats"
        } else if data.bad_profiles {
            "Could not parse career profiles"
        } else if data.has_snapshot {
            "Local match data available"
        } else if data.log_found {
            "VALORANT log detected   /   Roster unavailable"
        } else {
            "Waiting for VALORANT   /   Local mode"
        };

        row()
            .flex_shrink_0()
            .h(px(44.))
            .px(px(24.))
            .border_t_1()
            .border_color(rgb(LINE))
            .justify_between()
            .child(label(status, 12., MUTED))
            .child(
                button("setup", if help { "Close" } else { "Data sources" }, help)
                    .on_click(Self::on_action(cx, Action::ToggleHelp)),
            )
    }
}
