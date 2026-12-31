//! Shared identity columns for live and historical roster rows.
use super::{
    PartyCellData, label, party_cell, party_rails, player_link, rank_badge, row, table_row,
};
use crate::{assets, ui::theme::colors};
use gpui::{prelude::*, *};
use rucon_core::RankTier;

#[derive(Clone, Copy)]
pub(crate) struct Columns {
    pub(crate) agent: f32,
    pub(crate) rank: f32,
    pub(crate) name_id: &'static str,
    pub(crate) party_id: &'static str,
}
const PLAYER_WIDTH: f32 = 186.;
pub(crate) const LIVE: Columns = Columns {
    agent: 82.,
    rank: 144.,
    name_id: "player-name",
    party_id: "roster-party",
};
pub(crate) const HISTORY: Columns = Columns {
    agent: 76.,
    rank: 128.,
    name_id: "sb-player",
    party_id: "sb-party",
};

impl Columns {
    pub(crate) const fn headings(self) -> [(&'static str, f32); 3] {
        [
            // Table headers start 6px past the row's player cell to align with `player_link`'s inner `px(6)`.
            ("PLAYER", PLAYER_WIDTH - 6.),
            ("AGENT", self.agent),
            ("RANK", self.rank),
        ]
    }
}

pub(crate) struct Identity<'a> {
    pub(crate) local: bool,
    pub(crate) teammate: bool,
    pub(crate) name: String,
    pub(crate) tag: String,
    pub(crate) name_color: u32,
    pub(crate) url: Option<String>,
    pub(crate) account_level: Option<u32>,
    pub(crate) agent: &'a str,
    pub(crate) agent_text: String,
    pub(crate) agent_color: u32,
    pub(crate) portrait_size: f32,
    pub(crate) tier: Option<RankTier>,
    pub(crate) rr: Option<u16>,
}

pub(crate) struct RowLayout {
    pub(crate) index: usize,
    pub(crate) click_id: usize,
    pub(crate) height: f32,
    pub(crate) ffa: bool,
    pub(crate) party: PartyCellData,
}

pub(crate) fn rails(
    ffa: bool,
    ids: impl ExactSizeIterator<Item = Option<u8>>,
) -> Vec<PartyCellData> {
    if ffa {
        vec![PartyCellData::default(); ids.len()]
    } else {
        party_rails(&ids.collect::<Vec<_>>())
    }
}

pub(crate) fn identity(columns: Columns, layout: RowLayout, p: Identity<'_>) -> Div {
    let mut line = table_row(layout.height, layout.index, p.local, p.teammate, layout.ffa);
    if !layout.ffa {
        line = line.child(party_cell(
            (columns.party_id, layout.click_id),
            layout.party,
            layout.height,
        ));
    }
    let name = player_link(
        columns.name_id,
        layout.click_id,
        PLAYER_WIDTH,
        p.name,
        p.tag,
        p.name_color,
        p.url,
    );
    let player = match p.account_level {
        Some(level) => div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(PLAYER_WIDTH))
            .child(name)
            .child(
                label(format!("Level {level}"), 11., colors::TEXT_SECONDARY)
                    .line_height(px(14.))
                    .mt(px(-3.))
                    .ml(px(6.)),
            ),
        None => name,
    };
    line.child(
        row()
            .w(px(52.))
            .flex_shrink_0()
            .child(assets::agent_portrait(
                p.agent,
                p.portrait_size,
                p.local || (!layout.ffa && p.teammate),
            )),
    )
    .child(player)
    .child(
        label(p.agent_text, 13., p.agent_color)
            .flex_shrink_0()
            .w(px(columns.agent))
            .truncate(),
    )
    .child(
        div()
            .flex_shrink_0()
            .w(px(columns.rank))
            .child(rank_badge(p.tier, p.rr)),
    )
}

#[cfg(test)]
mod tests {
    use super::{HISTORY, LIVE, rails};
    #[test]
    fn keeps_independent_widths_and_skips_ffa_party_brackets() {
        assert_eq!(LIVE.headings().map(|(_, w)| w), [180., 82., 144.]);
        assert_eq!(HISTORY.headings().map(|(_, w)| w), [180., 76., 128.]);
        let ids = [Some(0), Some(0)];
        assert!(
            rails(true, ids.into_iter())
                .iter()
                .all(|p| p.segments.is_empty())
        );
        assert!(
            rails(false, ids.into_iter())
                .iter()
                .all(|p| p.member_group.is_some())
        );
    }
}
