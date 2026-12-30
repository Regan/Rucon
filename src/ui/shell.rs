use super::{
    TrackerWindow, art,
    components::{bold, button, label, row},
    theme::*,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Connection, HistoryState, Phase, Tab};

impl TrackerWindow {
    pub(super) fn header(&self, cx: &Context<Self>) -> Div {
        let phase = self.tracker.game().phase;
        let tab = self.tracker.tab();
        let (status, color) = if self.tracker.previewing() {
            ("Sample data", GOLD)
        } else {
            match self.tracker.connection() {
                Connection::ClientClosed => ("Riot Client closed", MUTED),
                Connection::GameClosed => ("VALORANT closed", MUTED),
                Connection::Error(_) => ("Connection issue", RED),
                Connection::Connected => match phase {
                    Phase::Waiting => ("In menus", MINT),
                    Phase::Select => ("Agent select", MINT),
                    Phase::Live => ("In match", MINT),
                },
            }
        };
        let live_tab = button("tab-live", "Live", tab == Tab::Live).on_click(cx.listener(
            |window, _, _, cx| {
                window.tracker.set_tab(Tab::Live);
                cx.notify();
            },
        ));
        let history_tab = button("tab-history", "Match History", tab == Tab::History).on_click(
            cx.listener(|window, _, _, cx| {
                window.tracker.set_tab(Tab::History);
                if matches!(
                    window.tracker.history(),
                    HistoryState::Idle | HistoryState::Error(_)
                ) {
                    window.request_history();
                }
                cx.notify();
            }),
        );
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
                    .child(bold("VALORANT", 11., MID))
                    .child(row().ml(px(18.)).gap(px(8.)).child(live_tab).child(history_tab)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                    .child(label(status, 13., MID)),
            )
    }

    pub(super) fn waiting(&self) -> Div {
        let (title, detail) = match self.tracker.connection() {
            Connection::ClientClosed | Connection::GameClosed => (
                "WAITING FOR VALORANT ...",
                "Start VALORANT to see stats of your teammates and opponents.".to_owned(),
            ),
            Connection::Error(e) => ("CONNECTION ISSUE", format!("{e}. Retrying ...")),
            Connection::Connected => (
                "WAITING FOR THE NEXT MATCH ...",
                "Join a match to see stats of your teammates and opponents.".to_owned(),
            ),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .pb(px(34.))
            .child(art::radar())
            .child(bold(title, 23., RED).mt(px(24.)))
            .child(label(detail, 15., MID).mt(px(10.)))
    }
}
