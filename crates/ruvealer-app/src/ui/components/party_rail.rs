//! Multi-lane party bracket layout and rendering for both live rosters and
//! ACS-sorted match history scoreboards.

use super::tooltip::tooltip_view;
use crate::{
    assets::{self, vectors::PartySegment},
    ui::theme::party_color,
};
use gpui::{prelude::*, *};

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
        .tooltip(move |_, cx| tooltip_view(title.clone(), detail.clone(), cx))
        .child(rail)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::party_rails;

    #[test]
    fn party_rails_handle_adjacent_split_and_interleaved_stacks() {
        let five = party_rails(&[Some(0), Some(0), Some(0), Some(0), Some(0)]);
        assert!(
            five.iter()
                .all(|c| c.segments.len() == 1 && c.segments[0].x == 5.5 && c.segments[0].member)
        );
        assert_eq!(five[0].member_group, Some((0, 5)));
        assert!(!five[0].segments[0].top && five[0].segments[0].bottom_solid);
        assert!(five[2].segments[0].top_solid && five[2].segments[0].bottom_solid);
        assert!(five[4].segments[0].top_solid && !five[4].segments[0].bottom);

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

        let interleaved = party_rails(&[Some(0), Some(1), Some(0), Some(1)]);
        assert_eq!(interleaved[1].segments.len(), 2);
        assert_ne!(interleaved[1].segments[0].x, interleaved[1].segments[1].x);
        assert!(!interleaved[1].segments[0].member);
        assert!(interleaved[1].segments[1].member);
        assert_eq!(interleaved[1].member_group, Some((1, 2)));
    }
}
