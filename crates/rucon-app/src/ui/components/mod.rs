//! Reusable GPUI presentation primitives shared across all views and windows.

mod party_rail;
pub(crate) mod player_table;
pub(crate) mod scrollbar;
mod tooltip;

pub(crate) use party_rail::{PartyCellData, party_cell, party_rails};
pub(crate) use tooltip::{glossary_label, tooltip_view};

use crate::{
    assets::{self, vectors},
    ui::theme::{colors, layout, rank_color},
};
use gpui::{prelude::*, *};
use rucon_core::RankTier;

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

/// Validates that an outbound URL uses `https://` with no control characters
/// or whitespace before passing it to the OS shell handler.
pub(crate) fn open_external_url(url: &str, cx: &mut App) {
    if is_safe_external_url(url) {
        cx.open_url(url);
    }
}

fn is_safe_external_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() > "https://".len()
        && !url.bytes().any(|b| b <= 0x20 || b == 0x7f)
}

/// Clamps `(width, height)` to fit within a display's usable work area.
pub(crate) fn clamp_size_to_work_area(
    width: f32,
    height: f32,
    min_width: f32,
    min_height: f32,
    display: Option<std::rc::Rc<dyn PlatformDisplay>>,
) -> (f32, f32) {
    let Some(display) = display else {
        return (width, height);
    };
    let usable = display.visible_bounds().size;
    let usable_w = f32::from(usable.width);
    let usable_h = f32::from(usable.height);
    let clamped_w = if usable_w > 0. {
        width.min((usable_w - 32.).max(min_width.min(usable_w)))
    } else {
        width
    };
    let clamped_h = if usable_h > 0. {
        height.min((usable_h - 48.).max(min_height.min(usable_h)))
    } else {
        height
    };
    (clamped_w, clamped_h)
}

/// Resizes `window` vertically whenever the display-clamped target height changes,
/// keeping the bottom edge inside the display work area and preserving pending
/// resizes while maximized or fullscreen.
pub(crate) fn resize_height_if_needed(
    window: &mut Window,
    cx: &App,
    sized_height: &mut u32,
    target: f32,
    min_height: f32,
) {
    if window.is_maximized() || window.is_fullscreen() {
        return;
    }
    let display = window.display(cx);
    let (_, mut clamped) = clamp_size_to_work_area(0., target, 0., min_height, display.clone());
    if let Some(display) = display {
        let visible = display.visible_bounds();
        let bottom = f32::from(visible.bottom());
        let top = f32::from(window.bounds().origin.y);
        let available = bottom - top - 12.;
        if available > 0. {
            clamped = clamped.min(available.max(min_height));
        }
    }
    let key = clamped as u32;
    if key != *sized_height {
        *sized_height = key;
        let width = window.viewport_size().width;
        window.resize(size(width, px(clamped)));
    }
}

/// Shared column header bar aligned with `table_row` + `party_cell` + portrait + `player_link`.
pub(crate) fn table_header_bar(
    ffa: bool,
    fixed_prefix: &'static str,
    stat_prefix: &'static str,
    id_offset: usize,
    fixed_cols: &[(&'static str, f32)],
    stat_cols: &[&'static str],
) -> Div {
    let mut bar = row()
        .h(px(layout::TABLE_HEADER_HEIGHT))
        .pl(px(if ffa {
            layout::FFA_HEADER_PAD_LEFT
        } else {
            layout::TEAM_HEADER_PAD_LEFT
        }))
        .pr(px(8.))
        .bg(rgb(colors::BG_SURFACE));

    for (idx, &(title, width)) in fixed_cols.iter().enumerate() {
        bar = bar.child(row().w(px(width)).child(glossary_label(
            (fixed_prefix, id_offset + idx),
            title,
            11.,
            colors::TEXT_SECONDARY,
            true,
        )));
    }
    for (idx, &title) in stat_cols.iter().enumerate() {
        bar = bar.child(stat_cell().child(glossary_label(
            (stat_prefix, id_offset + idx),
            title,
            11.,
            colors::TEXT_SECONDARY,
            true,
        )));
    }
    bar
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

pub(crate) fn button(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let title = title.into();
    let has_title = !title.is_empty();
    let el = row()
        .id(id)
        .role(Role::Button)
        .focusable()
        .tab_index(0)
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
        .focus_visible(|s| {
            s.border_color(rgb(colors::ACCENT_MINT))
                .bg(rgb(colors::BTN_BG_HOVER))
        })
        .active(|s| s.bg(rgb(colors::BTN_BG_PRESSED)));
    if has_title {
        el.child(bold(
            title,
            12.,
            if active {
                colors::TEXT_PRIMARY
            } else {
                colors::TEXT_SECONDARY
            },
        ))
    } else {
        el
    }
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

/// Player name cell that highlights cleanly with a translucent pill on hover,
/// displays a Tracker.gg tooltip, and opens the player's profile in the browser.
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
    let has_tag = !tag.is_empty();
    let Some(url) = url else {
        let mut inner = row()
            .h(px(26.))
            .px(px(6.))
            .max_w_full()
            .overflow_hidden()
            .gap(px(4.))
            .child(bold(name, 14., color).line_height(px(16.)).truncate());
        if has_tag {
            inner = inner.child(
                label(tag, 11., colors::TEXT_MUTED)
                    .line_height(px(14.))
                    .flex_shrink_0(),
            );
        }
        return container.child(inner);
    };

    let group: SharedString = format!("{prefix}-{id}").into();
    let tip_name = name.clone();
    let tip_tag = tag.clone();
    let hover_name = if color == colors::ACCENT_MINT {
        colors::ACCENT_MINT_BRIGHT
    } else {
        colors::ACCENT_MINT
    };

    let mut link = row()
        .id((prefix, id))
        .role(Role::Link)
        .focusable()
        .tab_index(0)
        .group(group.clone())
        .h(px(26.))
        .px(px(6.))
        .max_w_full()
        .overflow_hidden()
        .gap(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgba(0x0000_0000))
        .cursor_pointer()
        .hover(|s| s.bg(rgba(colors::LINK_HOVER_TINT)))
        .focus_visible(|s| {
            s.border_color(rgb(colors::ACCENT_MINT))
                .bg(rgba(colors::LINK_HOVER_TINT))
        })
        .active(|s| s.bg(rgba(colors::LINK_ACTIVE_TINT)))
        .tooltip(move |_, cx| {
            tooltip_view(
                "View on Tracker.gg",
                format!("Open {tip_name}{tip_tag}'s profile in your browser"),
                cx,
            )
        })
        .on_click(move |_, _, cx| open_external_url(&url, cx))
        .child(
            bold(name, 14., color)
                .line_height(px(16.))
                .truncate()
                .group_hover(group.clone(), move |s| s.text_color(rgb(hover_name))),
        );
    if has_tag {
        link = link.child(
            label(tag, 11., colors::TEXT_MUTED)
                .line_height(px(14.))
                .flex_shrink_0()
                .group_hover(group.clone(), |s| s.text_color(rgb(colors::TEXT_SECONDARY))),
        );
    }
    container.child(
        link.child(
            div()
                .flex_shrink_0()
                .ml(px(2.))
                .opacity(0.)
                .group_hover(group, |s| s.opacity(0.9))
                .child(vectors::external_link(11., hover_name)),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::{format_hs, is_safe_external_url};

    #[test]
    fn external_url_validation_and_hs_formatting() {
        assert!(is_safe_external_url(
            "https://tracker.gg/valorant/match/abc-123"
        ));
        assert!(!is_safe_external_url("http://tracker.gg/"));
        assert!(!is_safe_external_url("file:///C:/Windows/System32/cmd.exe"));
        assert!(!is_safe_external_url("https://tracker.gg/bad url"));
        assert!(!is_safe_external_url("https://"));
        assert_eq!(format_hs(Some(27)), "27%");
        assert_eq!(format_hs(None), "—");
    }
}
