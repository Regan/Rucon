//! Semantic design tokens for colors, rank palettes, and window/table layout metrics.

use ruvealer_core::{Phase, RankDivision, Tab, Tracker};

pub(crate) mod colors {
    pub(crate) const BG_APP: u32 = 0x0e151e;
    pub(crate) const BG_SURFACE: u32 = 0x141f2b;
    pub(crate) const BG_CARD: u32 = 0x121c26;
    pub(crate) const BG_TOOLTIP: u32 = 0x1b2836;
    pub(crate) const WARN_BG: u32 = 0x261f16;
    pub(crate) const WARN_BORDER: u32 = 0x5c4424;
    pub(crate) const OVERLAY_BG: u32 = 0x0c131cef;
    pub(crate) const OVERLAY_HEADER_BG: u32 = 0x141f2bf5;
    pub(crate) const ROW_EVEN: u32 = 0x17232f;
    pub(crate) const ROW_ODD: u32 = 0x141e29;
    pub(crate) const ROW_HOVER: u32 = 0x1f2f3f;
    pub(crate) const ROW_LOCAL: u32 = 0x193436;

    pub(crate) const BORDER_SUBTLE: u32 = 0x263442;
    pub(crate) const BORDER_DIVIDER: u32 = 0x344352;
    pub(crate) const BORDER_ALLY: u32 = 0x256459;
    pub(crate) const BORDER_ENEMY: u32 = 0x753644;

    pub(crate) const ALLY_TILE_BG: u32 = 0x20434a;
    pub(crate) const ENEMY_TILE_BG: u32 = 0x4a283a;

    pub(crate) const BTN_BORDER: u32 = 0x324456;
    pub(crate) const BTN_BORDER_ACTIVE: u32 = 0x486176;
    pub(crate) const BTN_BG_ACTIVE: u32 = 0x2a3c4f;
    pub(crate) const BTN_BG_HOVER: u32 = 0x35485c;
    pub(crate) const BTN_BG_PRESSED: u32 = 0x233344;

    pub(crate) const TEXT_PRIMARY: u32 = 0xeff5fc;
    pub(crate) const TEXT_SECONDARY: u32 = 0xa5b6c8;
    pub(crate) const TEXT_MUTED: u32 = 0x8095aa;

    pub(crate) const ACCENT_RED: u32 = 0xff5367;
    pub(crate) const ACCENT_MINT: u32 = 0x55e6ca;
    pub(crate) const ACCENT_MINT_BRIGHT: u32 = 0x8ef5e0;
    pub(crate) const ACCENT_GOLD: u32 = 0xffc96b;

    pub(crate) const LINK_HOVER_TINT: u32 = 0xffffff12;
    pub(crate) const LINK_ACTIVE_TINT: u32 = 0xffffff1e;

    pub(crate) const PARTY_PALETTE: [u32; 5] =
        [ACCENT_GOLD, 0x70dcea, 0xb59aff, 0xff7ea8, 0xff9b6a];
}

pub(crate) mod layout {
    use super::*;

    pub(crate) const WINDOW_WIDTH: f32 = 1000.;
    pub(crate) const MIN_WINDOW_WIDTH: f32 = 860.;
    pub(crate) const MIN_WINDOW_HEIGHT: f32 = 360.;
    pub(crate) const OVERLAY_WIDTH: f32 = 960.;
    pub(crate) const OVERLAY_HEADER_HEIGHT: f32 = 46.;

    pub(crate) const HEADER_HEIGHT: f32 = 60.;
    pub(crate) const BANNER_HEIGHT: f32 = 38.;
    pub(crate) const HEADING_HEIGHT: f32 = 56.;
    pub(crate) const TABLE_HEADER_HEIGHT: f32 = 31.;
    pub(crate) const SELECT_ROW_HEIGHT: f32 = 54.;
    pub(crate) const LIVE_ROW_HEIGHT: f32 = 44.;

    /// Computes a snug window height tailored to the current view and item count.
    pub(crate) fn window_height(tracker: &Tracker) -> f32 {
        let banner = if tracker.display_mode().supports_overlay() {
            0.
        } else {
            BANNER_HEIGHT
        };
        let base = match tracker.tab() {
            Tab::Live => match tracker.game().phase {
                Phase::Waiting => 500.,
                Phase::Select => 564.,
                Phase::Live => {
                    if tracker.game().mode.is_ffa() {
                        let rows = tracker.game().players.len().max(1) as f32;
                        (HEADER_HEIGHT
                            + HEADING_HEIGHT
                            + 35.
                            + TABLE_HEADER_HEIGHT
                            + rows * LIVE_ROW_HEIGHT
                            + 24.)
                            .clamp(460., 760.)
                    } else {
                        724.
                    }
                }
            },
            Tab::History => {
                if let Some(id) = tracker.selected_match()
                    && let Some(entry) = tracker.history().find(id)
                {
                    if entry.mode.is_ffa() {
                        let rows = entry.players.len().max(1) as f32;
                        (HEADER_HEIGHT
                            + HEADING_HEIGHT
                            + 34.
                            + TABLE_HEADER_HEIGHT
                            + rows * LIVE_ROW_HEIGHT
                            + 24.)
                            .clamp(460., 760.)
                    } else {
                        724.
                    }
                } else {
                    let count = tracker.history().entries().len();
                    if count == 0 {
                        380.
                    } else {
                        let loading_extra = if tracker.history().is_loading() {
                            40.
                        } else {
                            0.
                        };
                        (HEADER_HEIGHT
                            + HEADING_HEIGHT
                            + count as f32 * 64.
                            + count.saturating_sub(1) as f32 * 6.
                            + loading_extra
                            + 28.)
                            .clamp(380., 760.)
                    }
                }
            }
        };
        (base + banner).min(780.)
    }

    /// Computes a snug centered overlay size for the current live/select/waiting phase.
    pub(crate) fn overlay_size(tracker: &Tracker) -> (f32, f32) {
        let height = match tracker.game().phase {
            Phase::Waiting => 190.,
            Phase::Select => {
                OVERLAY_HEADER_HEIGHT
                    + 35.
                    + TABLE_HEADER_HEIGHT
                    + 5. * SELECT_ROW_HEIGHT
                    + 12.
                    + 32.
                    + 46.
                    + 28.
            }
            Phase::Live => {
                if tracker.game().mode.is_ffa() {
                    let rows = tracker.game().players.len().max(1) as f32;
                    (OVERLAY_HEADER_HEIGHT
                        + 35.
                        + TABLE_HEADER_HEIGHT
                        + rows * LIVE_ROW_HEIGHT
                        + 28.)
                        .clamp(360., 720.)
                } else {
                    OVERLAY_HEADER_HEIGHT
                        + (35. + TABLE_HEADER_HEIGHT + 5. * LIVE_ROW_HEIGHT) * 2.
                        + 10.
                        + 28.
                }
            }
        };
        (OVERLAY_WIDTH, height)
    }
}

pub(crate) const fn party_color(id: u8) -> u32 {
    colors::PARTY_PALETTE[(id as usize) % colors::PARTY_PALETTE.len()]
}

pub(crate) const fn rank_color(division: RankDivision) -> u32 {
    match division {
        RankDivision::Unrated => colors::TEXT_MUTED,
        RankDivision::Iron => 0xababaf,
        RankDivision::Bronze => 0xd7986d,
        RankDivision::Silver => 0xc2d3e5,
        RankDivision::Gold => colors::ACCENT_GOLD,
        RankDivision::Platinum => 0x70dcea,
        RankDivision::Diamond => 0xb59aff,
        RankDivision::Ascendant => 0x5ee2a2,
        RankDivision::Immortal => 0xff708c,
        RankDivision::Radiant => 0xffedab,
    }
}
