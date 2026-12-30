use super::theme::{BAR, MID, MINT, MUTED, TEXT};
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
        .active(|s| s.bg(rgb(0x233344)))
        .child(bold(title, 12., if active { TEXT } else { MID }))
}

/// Player name cell that highlights cleanly on hover and opens Tracker.gg on click.
pub(super) fn player_link(
    prefix: &'static str,
    id: usize,
    width: f32,
    name: String,
    tag: String,
    color: u32,
    url: Option<String>,
) -> Div {
    let container = row().w(px(width)).pr(px(8.));
    let Some(url) = url else {
        return container.child(
            row()
                .h(px(26.))
                .px(px(6.))
                .max_w_full()
                .overflow_hidden()
                .gap(px(4.))
                .child(bold(name, 14., color).line_height(px(16.)).truncate())
                .child(label(tag, 11., MUTED).line_height(px(14.)).truncate()),
        );
    };
    let group: SharedString = format!("{prefix}-{id}").into();
    // Brighten to luminous mint if already mint (local player), otherwise mint.
    let hover_name = if color == MINT { 0x8ef5e0 } else { MINT };
    container.child(
        row()
            .id((prefix, id))
            .group(group.clone())
            .h(px(26.))
            .px(px(6.))
            .max_w_full()
            .overflow_hidden()
            .gap(px(4.))
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(0xffffff12)))
            .active(|s| s.bg(rgba(0xffffff1e)))
            .on_click(move |_, _, cx| cx.open_url(&url))
            .child(
                bold(name, 14., color)
                    .line_height(px(16.))
                    .truncate()
                    .group_hover(group.clone(), move |s| s.text_color(rgb(hover_name))),
            )
            .child(
                label(tag, 11., MUTED)
                    .line_height(px(14.))
                    .truncate()
                    .group_hover(group.clone(), |s| s.text_color(rgb(MID))),
            )
            .child(
                label("↗", 11., hover_name)
                    .line_height(px(14.))
                    .flex_shrink_0()
                    .ml(px(1.))
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(0.85)),
            ),
    )
}
