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

struct StatTooltip {
    title: SharedString,
    detail: SharedString,
}

impl Render for StatTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().pl(px(10.)).pt(px(16.)).child(
            div()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(6.))
                .bg(rgb(colors::BG_TOOLTIP))
                .border_1()
                .border_color(rgb(colors::BTN_BORDER_ACTIVE))
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(bold(self.title.clone(), 12., colors::TEXT_PRIMARY))
                .child(label(self.detail.clone(), 11., colors::TEXT_SECONDARY)),
        )
    }
}

pub(crate) fn tooltip_view(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &mut App,
) -> AnyView {
    let title = title.into();
    let detail = detail.into();
    cx.new(|_| StatTooltip { title, detail }).into()
}

/// Human-readable title and description for stat table and card acronyms.
pub(crate) fn stat_glossary(term: &str) -> Option<(&'static str, &'static str)> {
    match term {
        "RANK" => Some(("Competitive Rank", "Current act rank and Rank Rating (RR)")),
        "K/D" => Some(("Kill / Death Ratio", "Total kills divided by deaths")),
        "WIN %" => Some(("Win Rate", "Percentage of recent matches won")),
        "ACS" => Some((
            "Average Combat Score",
            "Combat score per round (total score in Deathmatch)",
        )),
        "HS %" => Some((
            "Headshot Percentage",
            "Percentage of landed shots that hit the head",
        )),
        "ADR" => Some((
            "Average Damage per Round",
            "Total damage dealt divided by rounds played",
        )),
        "K / D / A" => Some((
            "Kills / Deaths / Assists",
            "Combat scoreline for this match",
        )),
        "K" => Some(("Kills", "Total enemies eliminated")),
        "D" => Some(("Deaths", "Total times eliminated")),
        "A" => Some(("Assists", "Total damaging or utility assists")),
        "GAMES" => Some((
            "Matches Sampled",
            "Recent matches averaged for these career stats",
        )),
        "PEAK" => Some(("Peak Rank", "Highest competitive rank achieved")),
        _ => None,
    }
}

/// Label that highlights on hover and reveals a glossary tooltip for stat acronyms.
pub(crate) fn glossary_label(
    id: impl Into<ElementId>,
    text: &'static str,
    size: f32,
    color: u32,
    is_bold: bool,
) -> AnyElement {
    let base = if is_bold {
        bold(text, size, color)
    } else {
        label(text, size, color)
    };
    let Some((title, detail)) = stat_glossary(text) else {
        return base.into_any_element();
    };
    base.id(id)
        .border_b_1()
        .border_color(rgba(0x00000000))
        .hover(|s| {
            s.text_color(rgb(colors::TEXT_PRIMARY))
                .border_color(rgb(colors::TEXT_MUTED))
        })
        .tooltip(move |_, cx| {
            cx.new(|_| StatTooltip {
                title: title.into(),
                detail: detail.into(),
            })
            .into()
        })
        .into_any_element()
}

/// Per-row party bracket geometry and optional group metadata for tooltips.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PartyCellData {
    pub(crate) segments: Vec<PartySegment>,
    /// `(party_id, party_size)` when this row belongs to a party.
    pub(crate) member_group: Option<(u8, usize)>,
}

/// Computes per-row party bracket segments for a team table.
///
/// Uncontested parties render centered at `x = 5.5` (solid between consecutive
/// members, faded dashed bridge across non-member solo rows). When scoreboard
/// ordering interleaves two parties, they split onto parallel lanes.
pub(crate) fn party_rails(parties: &[Option<u8>]) -> Vec<PartyCellData> {
    struct Span {
        id: u8,
        first: usize,
        last: usize,
        size: usize,
        lane: usize,
    }

    let mut spans: Vec<Span> = Vec::new();
    for (row_idx, party) in parties.iter().enumerate() {
        let Some(id) = *party else { continue };
        if let Some(span) = spans.iter_mut().find(|s| s.id == id) {
            span.last = row_idx;
            span.size += 1;
        } else {
            spans.push(Span {
                id,
                first: row_idx,
                last: row_idx,
                size: 1,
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

    let mut rows = vec![PartyCellData::default(); parties.len()];
    for (idx, span) in spans.iter().enumerate() {
        let overlaps = spans
            .iter()
            .enumerate()
            .any(|(j, other)| j != idx && span.first <= other.last && other.first <= span.last);
        let (x, stroke) = if !overlaps {
            (5.5, 2.5)
        } else if span.lane == 0 {
            (3.0, 2.0)
        } else {
            (7.5, 2.0)
        };
        let color = party_color(span.id);
        for (row_idx, cell) in rows
            .iter_mut()
            .enumerate()
            .take(span.last + 1)
            .skip(span.first)
        {
            let member = parties[row_idx] == Some(span.id);
            let top = row_idx > span.first;
            let bottom = row_idx < span.last;
            let top_solid = member && row_idx > 0 && parties[row_idx - 1] == Some(span.id);
            let bottom_solid =
                member && row_idx + 1 < parties.len() && parties[row_idx + 1] == Some(span.id);
            if member {
                cell.member_group = Some((span.id, span.size));
            }
            cell.segments.push(PartySegment {
                color,
                x,
                stroke,
                top,
                top_solid,
                bottom,
                bottom_solid,
                member,
            });
        }
    }

    // Paint pass-through bridges underneath the row's own party bracket.
    for cell in &mut rows {
        cell.segments.sort_by_key(|seg| seg.member);
    }
    rows
}

/// Renders the 16px party bracket cell for a single team table row, with a
/// tooltip describing the party size on member rows.
pub(crate) fn party_cell(id: impl Into<ElementId>, data: PartyCellData, height: f32) -> AnyElement {
    if data.segments.is_empty() {
        return div().w(px(16.)).flex_shrink_0().into_any_element();
    }
    let rail = assets::vectors::party_rail(data.segments, height);
    let Some((party_id, size)) = data.member_group else {
        return rail.into_any_element();
    };
    let title: SharedString = format!("Party {}", usize::from(party_id) + 1).into();
    let detail: SharedString = format!("{size} players queued together").into();
    div()
        .id(id)
        .w(px(16.))
        .h(px(height))
        .flex_shrink_0()
        .tooltip(move |_, cx| {
            cx.new(|_| StatTooltip {
                title: title.clone(),
                detail: detail.clone(),
            })
            .into()
        })
        .child(rail)
        .into_any_element()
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
    use super::{party_rails, stat_glossary};

    #[test]
    fn stat_glossary_covers_all_table_and_card_acronyms() {
        for term in [
            "RANK",
            "K/D",
            "WIN %",
            "ACS",
            "HS %",
            "ADR",
            "K / D / A",
            "K",
            "D",
            "A",
            "GAMES",
            "PEAK",
        ] {
            let (title, detail) = stat_glossary(term).unwrap_or_else(|| panic!("missing {term}"));
            assert!(!title.is_empty() && !detail.is_empty());
        }
        assert!(stat_glossary("PLAYER").is_none());
    }

    #[test]
    fn party_rails_handle_adjacent_split_and_interleaved_stacks() {
        // Adjacent 5-stack uses a solid single centered lane with party metadata.
        let five = party_rails(&[Some(0), Some(0), Some(0), Some(0), Some(0)]);
        assert!(
            five.iter()
                .all(|c| c.segments.len() == 1 && c.segments[0].x == 5.5 && c.segments[0].member)
        );
        assert_eq!(five[0].member_group, Some((0, 5)));
        assert!(!five[0].segments[0].top && five[0].segments[0].bottom_solid);
        assert!(five[2].segments[0].top_solid && five[2].segments[0].bottom_solid);
        assert!(five[4].segments[0].top_solid && !five[4].segments[0].bottom);

        // Non-adjacent 3-stack bridges across solo rows with dashed lines, solid between adjacent members.
        let split = party_rails(&[Some(0), None, None, Some(0), Some(0)]);
        assert_eq!(split[0].member_group, Some((0, 3)));
        assert!(split[0].segments[0].bottom && !split[0].segments[0].bottom_solid);
        assert_eq!(split[1].member_group, None);
        assert!(!split[1].segments[0].member && !split[1].segments[0].top_solid);
        assert_eq!(split[2].member_group, None);
        assert!(!split[2].segments[0].member && !split[2].segments[0].bottom_solid);
        assert!(split[3].segments[0].top && !split[3].segments[0].top_solid);
        assert!(split[3].segments[0].bottom_solid);
        assert!(split[4].segments[0].top_solid && !split[4].segments[0].bottom);

        // Interleaved parties split onto distinct lanes with the row's own member drawn on top.
        let interleaved = party_rails(&[Some(0), Some(1), Some(0), Some(1)]);
        assert_eq!(interleaved[1].segments.len(), 2);
        assert_ne!(interleaved[1].segments[0].x, interleaved[1].segments[1].x);
        assert!(!interleaved[1].segments[0].member);
        assert!(interleaved[1].segments[1].member);
        assert_eq!(interleaved[1].member_group, Some((1, 2)));
    }
}
