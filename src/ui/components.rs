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
