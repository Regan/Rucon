//! Wire DTOs for `glz` live session endpoints (`pregame`, `core-game`, `parties`).

use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct PlayerIdentity {
    pub(crate) incognito: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MatchRef {
    #[serde(rename = "MatchID")]
    pub(crate) match_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PregameMatch {
    pub(crate) ally_team: Option<PregameTeam>,
    #[serde(default, rename = "MapID")]
    pub(crate) map_id: String,
    #[serde(default, rename = "QueueID")]
    pub(crate) queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PregameTeam {
    #[serde(default)]
    pub(crate) players: Vec<PregamePlayer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PregamePlayer {
    pub(crate) subject: String,
    #[serde(default, rename = "CharacterID")]
    pub(crate) character_id: String,
    #[serde(default)]
    pub(crate) character_selection_state: String,
    #[serde(default)]
    pub(crate) competitive_tier: u32,
    pub(crate) player_identity: Option<PlayerIdentity>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CoreGameMatch {
    #[serde(default)]
    pub(crate) players: Vec<CoreGamePlayer>,
    #[serde(default, rename = "MapID")]
    pub(crate) map_id: String,
    pub(crate) matchmaking_data: Option<MatchmakingData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MatchmakingData {
    #[serde(default, rename = "QueueID")]
    pub(crate) queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CoreGamePlayer {
    pub(crate) subject: String,
    #[serde(default, rename = "TeamID")]
    pub(crate) team_id: String,
    #[serde(default, rename = "CharacterID")]
    pub(crate) character_id: String,
    pub(crate) player_identity: Option<PlayerIdentity>,
    #[serde(default)]
    pub(crate) is_coach: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Party {
    #[serde(default)]
    pub(crate) members: Vec<PartyMember>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PartyMember {
    pub(crate) subject: String,
}
