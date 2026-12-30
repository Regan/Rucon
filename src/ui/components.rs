use super::theme::{BAR, MID, TEXT};
use gpui::{prelude::*, *};

pub(super) fn row() -> Div {
    div().flex().items_center()
}

pub(super) fn label(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .whitespace_nowrap()
        .child(s.into())
}

pub(super) fn bold(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(s, size, color).font_weight(FontWeight::BOLD)
}

pub(super) fn button(id: &'static str, title: &'static str, active: bool) -> Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .h(px(30.))
        .px(px(13.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if active { 0x486176 } else { 0x324456 }))
        .bg(rgb(if active { 0x2a3c4f } else { BAR }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x35485c)))
        .child(bold(title, 12., if active { TEXT } else { MID }))
}
