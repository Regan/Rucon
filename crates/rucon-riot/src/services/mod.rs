//! Cohesive application services built on top of transport, DTOs, and storage.

pub(crate) mod careers;
pub(crate) mod history;
pub(crate) mod names;
pub(crate) mod ranks;
pub(crate) mod session;

pub(crate) use session::LiveSession;

use rucon_core::{Mode, RankTier};

/// Translates Riot's `competitiveTier` field into a displayable rank tier.
/// Non-Competitive queues send `0` for every player, so leave `0` as `None`
/// instead of flashing `Unrated` before MMR hydration finishes.
pub(crate) fn queue_rank_tier(mode: Mode, raw: u32) -> Option<RankTier> {
    let tier = u8::try_from(raw).ok()?;
    if mode == Mode::Competitive {
        RankTier::from_tier(tier)
    } else {
        RankTier::from_ranked(tier, false)
    }
}
