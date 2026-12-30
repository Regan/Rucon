//! Reusable GPUI presentation primitives shared across all views.

use crate::{
    assets::{self, vectors::PartySegment},
    ui::theme::{colors, party_color, rank_color},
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

/// Computes per-row party bracket segments for a team table.
///
/// Uncontested parties render centered at `x = 6.0` (identical to live match brackets).
/// When scoreboard ordering interleaves two parties, they automatically split onto
/// parallel lanes so brackets never overlap.
pub(crate) fn party_rails(parties: &[Option<u8>]) -> Vec<Vec<PartySegment>> {
    struct Span {
        id: u8,
        first: usize,
        last: usize,
        lane: usize,
    }

    let mut spans: Vec<Span> = Vec::new();
    for (row_idx, party) in parties.iter().enumerate() {
        let Some(id) = *party else { continue };
        if let Some(span) = spans.iter_mut().find(|s| s.id == id) {
            span.last = row_idx;
        } else {
            spans.push(Span {
                id,
                first: row_idx,
                last: row_idx,
                lane: 0,
            });
        }
    }

    let mut lane_ends: Vec<usize> = Vec::new();
    for span in &mut spans {
        if let Some(idx) = lane_ends.iter().position(|&end| end < span.first) {
            span.lane = idx;
            lane_ends[idx] = span.last;
        } else {
            span.lane = lane_ends.len();
            lane_ends.push(span.last);
        }
    }

    let mut rows = vec![Vec::new(); parties.len()];
    for (idx, span) in spans.iter().enumerate() {
        let overlaps = spans
            .iter()
            .enumerate()
            .any(|(j, other)| j != idx && span.first <= other.last && other.first <= span.last);
        let (x, stroke) = if !overlaps {
            (6.0, 2.5)
        } else if span.lane == 0 {
            (3.5, 2.0)
        } else {
            (9.0, 2.0)
        };
        let color = party_color(span.id);
        for (row_idx, row_segments) in rows.iter_mut().enumerate().take(span.last + 1).skip(span.first) {
            row_segments.push(PartySegment {
                color,
                x,
                stroke,
                top: row_idx > span.first,
                bottom: row_idx < span.last,
                member: parties[row_idx] == Some(span.id),
            });
        }
    }

    // Paint pass-through connectors underneath the row's own party bracket.
    for row_segments in &mut rows {
        row_segments.sort_by_key(|seg| seg.member);
    }
    rows
}

/// Renders the 16px party bracket cell for a single team table row.
pub(crate) fn party_cell(segments: Vec<PartySegment>, height: f32) -> AnyElement {
    if segments.is_empty() {
        div().w(px(16.)).flex_shrink_0().into_any_element()
    } else {
        assets::vectors::party_rail(segments, height).into_any_element()
    }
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
    title: &'static str,
    active: bool,
) -> Stateful<Div> {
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

#[cfg(test)]
mod tests {
    use super::party_rails;

    #[test]
    fn party_rails_handle_adjacent_split_and_interleaved_stacks() {
        // Adjacent 5-stack uses the single centered lane.
        let five = party_rails(&[Some(0), Some(0), Some(0), Some(0), Some(0)]);
        assert!(five.iter().all(|r| r.len() == 1 && r[0].x == 6.0 && r[0].member));
        assert!(!five[0][0].top && five[0][0].bottom);
        assert!(five[2][0].top && five[2][0].bottom);
        assert!(five[4][0].top && !five[4][0].bottom);

        // Non-adjacent duo passes cleanly through solo rows without a tick.
        let split = party_rails(&[Some(0), None, Some(0), None]);
        assert_eq!(split[0].len(), 1);
        assert!(split[0][0].member && !split[0][0].top && split[0][0].bottom);
        assert_eq!(split[1].len(), 1);
        assert!(!split[1][0].member && split[1][0].top && split[1][0].bottom);
        assert_eq!(split[2].len(), 1);
        assert!(split[2][0].member && split[2][0].top && !split[2][0].bottom);
        assert!(split[3].is_empty());

        // Interleaved parties split onto distinct lanes with the row's own member drawn on top.
        let interleaved = party_rails(&[Some(0), Some(1), Some(0), Some(1)]);
        assert_eq!(interleaved[1].len(), 2);
        assert_ne!(interleaved[1][0].x, interleaved[1][1].x);
        assert!(!interleaved[1][0].member);
        assert!(interleaved[1][1].member);
    }
}
