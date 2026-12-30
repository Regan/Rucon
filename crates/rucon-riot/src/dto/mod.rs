//! Anti-Corruption Layer: wire DTOs deserialized from Riot API endpoints.
//!
//! Kept isolated from `rucon-core` so Riot JSON schema quirks never leak into domain models.

pub(crate) mod live;
pub(crate) mod match_data;
pub(crate) mod mmr;
pub(crate) mod presence;

pub(crate) fn visible_account_level(level: Option<u32>, hidden: bool) -> Option<u32> {
    level.filter(|&value| !hidden && value > 0)
}
