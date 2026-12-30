use crate::{
    assets::vectors,
    ui::{
        components::{bold, label},
        theme::colors,
    },
};
use gpui::{prelude::*, *};
use ruvealer_core::{Connection, Tracker};

pub(in crate::ui) fn render(tracker: &Tracker) -> Div {
    let (title, detail) = match tracker.connection() {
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
        .child(vectors::radar())
        .child(bold(title, 23., colors::ACCENT_RED).mt(px(24.)))
        .child(label(detail, 15., colors::TEXT_SECONDARY).mt(px(10.)))
}
