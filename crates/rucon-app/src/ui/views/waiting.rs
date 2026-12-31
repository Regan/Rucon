use crate::{
    assets::vectors,
    ui::{components::bold, theme::colors},
};
use gpui::{prelude::*, *};
use rucon_core::{Connection, Tracker};

pub(in crate::ui) fn render(tracker: &Tracker) -> Div {
    let (title, detail) = match tracker.connection() {
        Connection::ClientClosed | Connection::GameClosed => (
            "WAITING FOR VALORANT…",
            "Start VALORANT to see stats of your teammates and opponents.".to_owned(),
        ),
        Connection::Error(e) => ("CONNECTION ISSUE", format!("{e}. Retrying…")),
        Connection::Connected => (
            "WAITING FOR THE NEXT MATCH…",
            "Join a match to see stats of your teammates and opponents.".to_owned(),
        ),
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_center()
        .items_center()
        .px(px(32.))
        .pb(px(34.))
        .child(vectors::radar())
        .child(bold(title, 23., colors::ACCENT_RED).mt(px(24.)))
        .child(
            div()
                .mt(px(10.))
                .max_w(px(640.))
                .text_center()
                .text_size(px(15.))
                .text_color(rgb(colors::TEXT_SECONDARY))
                .child(detail),
        )
}
