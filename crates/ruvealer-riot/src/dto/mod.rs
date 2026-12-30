//! Anti-Corruption Layer: wire DTOs deserialized from Riot API endpoints.
//!
//! Kept isolated from `ruvealer-core` so Riot JSON schema quirks never leak into domain models.

pub(crate) mod live;
pub(crate) mod match_data;
pub(crate) mod mmr;
pub(crate) mod presence;
