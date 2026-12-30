//! Reusable GPUI presentation primitives shared across all views.

use crate::{
    assets,
    ui::theme::{colors, rank_color},
};
use gpui::{prelude::*, *};
use ruvealer_core::RankTier;

pub(crate) fn row() -> Div {
    div().flex().items_center()
}

pub(crate) fn label(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .whitespace_nowrap()
        .child(s.into())
}

pub(crate) fn bold(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    label(s, size, color).font_weight(FontWeight::BOLD)
}

pub(crate) fn stat_cell() -> Div {
    row().flex_1().min_w_0().justify_center()
}

pub(crate) fn format_hs(hs: Option<u8>) -> String {
    hs.map_or_else(|| "—".into(), |h| format!("{h}%"))
}

/// Standardized table row container with zebra striping and team/local left accent border.
pub(crate) fn table_row(
    height: f32,
    row_index: usize,
    local: bool,
    teammate: bool,
    ffa: bool,
) -> Div {
    row()
        .h(px(height))
        .pl(px(if ffa { 6. } else { 4. }))
        .pr(px(8.))
        .bg(rgb(if local {
            colors::ROW_LOCAL
        } else if row_index.is_multiple_of(2) {
            colors::ROW_EVEN
        } else {
            colors::ROW_ODD
        }))
        .border_l(px(3.))
        .border_color(rgb(if local {
            colors::ACCENT_MINT
        } else if ffa {
            colors::BORDER_SUBTLE
        } else if teammate {
            colors::BORDER_ALLY
        } else {
            colors::BORDER_ENEMY
        }))
}

pub(crate) fn button(id: &'static str, title: &'static str, active: bool) -> Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .h(px(30.))
        .px(px(13.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(if active {
            colors::BTN_BORDER_ACTIVE
        } else {
            colors::BTN_BORDER
        }))
        .bg(rgb(if active {
            colors::BTN_BG_ACTIVE
        } else {
            colors::BG_SURFACE
        }))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(colors::BTN_BG_HOVER)))
        .active(|s| s.bg(rgb(colors::BTN_BG_PRESSED)))
        .child(bold(
            title,
            12.,
            if active {
                colors::TEXT_PRIMARY
            } else {
                colors::TEXT_SECONDARY
            },
        ))
}

/// Official VALORANT rank emblem with division label and optional RR subtitle.
pub(crate) fn rank_badge(tier: Option<RankTier>, rr: Option<u16>) -> Div {
    let Some(tier) = tier else {
        return label("—", 13., colors::TEXT_MUTED);
    };
    if !tier.is_ranked() {
        let mut r = row().gap(px(7.));
        if let Some(emblem) = assets::rank_icon(tier, 24.) {
            r = r.child(emblem);
        }
        return r.child(label(tier.label(), 12., colors::TEXT_MUTED));
    }
    let color = rank_color(tier.division());
    let mut text = div()
        .flex()
        .flex_col()
        .child(bold(tier.label(), 12., color));
    if let Some(rr) = rr {
        text = text.child(label(format!("{rr} RR"), 11., colors::TEXT_SECONDARY));
    }
    let mut r = row().gap(px(8.));
    if let Some(emblem) = assets::rank_icon(tier, 26.) {
        r = r.child(emblem);
    }
    r.child(text)
}

/// Player name cell that highlights cleanly with a translucent pill on hover and
/// opens the player's Tracker.gg overview in the browser on click.
pub(crate) fn player_link(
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
                .child(
                    label(tag, 11., colors::TEXT_MUTED)
                        .line_height(px(14.))
                        .truncate(),
                ),
        );
    };

    let group: SharedString = format!("{prefix}-{id}").into();
    let hover_name = if color == colors::ACCENT_MINT {
        colors::ACCENT_MINT_BRIGHT
    } else {
        colors::ACCENT_MINT
    };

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
            .hover(|s| s.bg(rgba(colors::LINK_HOVER_TINT)))
            .active(|s| s.bg(rgba(colors::LINK_ACTIVE_TINT)))
            .on_click(move |_, _, cx| cx.open_url(&url))
            .child(
                bold(name, 14., color)
                    .line_height(px(16.))
                    .truncate()
                    .group_hover(group.clone(), move |s| s.text_color(rgb(hover_name))),
            )
            .child(
                label(tag, 11., colors::TEXT_MUTED)
                    .line_height(px(14.))
                    .truncate()
                    .group_hover(group.clone(), |s| s.text_color(rgb(colors::TEXT_SECONDARY))),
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
