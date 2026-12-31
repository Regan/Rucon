//! Wire DTOs for `glz` live session endpoints (`pregame`, `core-game`, `parties`).

use super::match_data::deserialize_null_default;
use serde::Deserialize;

#[derive(Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "PascalCase", default)]
pub(crate) struct PlayerIdentity {
    pub(crate) incognito: bool,
    account_level: Option<u32>,
    hide_account_level: bool,
}

impl PlayerIdentity {
    pub(crate) fn visible_level(&self) -> Option<u32> {
        super::visible_account_level(self.account_level, self.hide_account_level)
    }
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
    #[serde(
        default,
        rename = "MapID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) map_id: String,
    #[serde(
        default,
        rename = "QueueID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) queue_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) provisioning_flow: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PregameTeam {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) players: Vec<PregamePlayer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PregamePlayer {
    pub(crate) subject: String,
    #[serde(
        default,
        rename = "CharacterID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) character_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) character_selection_state: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) competitive_tier: u32,
    pub(crate) player_identity: Option<PlayerIdentity>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CoreGameMatch {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) players: Vec<CoreGamePlayer>,
    #[serde(
        default,
        rename = "MapID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) map_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) provisioning_flow: String,
    pub(crate) matchmaking_data: Option<MatchmakingData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MatchmakingData {
    #[serde(
        default,
        rename = "QueueID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CoreGamePlayer {
    pub(crate) subject: String,
    #[serde(
        default,
        rename = "TeamID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) team_id: String,
    #[serde(
        default,
        rename = "CharacterID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) character_id: String,
    pub(crate) player_identity: Option<PlayerIdentity>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) is_coach: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Party {
    #[serde(rename = "ID")]
    pub(crate) id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) members: Vec<PartyMember>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PartyMember {
    pub(crate) subject: String,
}

#[cfg(test)]
mod tests {
    use super::{CoreGameMatch, PlayerIdentity, PregameMatch};

    #[test]
    fn reads_account_levels_in_agent_select_and_live_matches() {
        let select: PregameMatch = serde_json::from_str(
            r#"{"AllyTeam":{"Players":[
            {"Subject":"ally","PlayerIdentity":{"AccountLevel":1234,"HideAccountLevel":false}}
        ]}}"#,
        )
        .unwrap();
        let ally = select.ally_team.unwrap().players.pop().unwrap();
        assert_eq!(ally.player_identity.unwrap().visible_level(), Some(1234));

        let live: CoreGameMatch = serde_json::from_str(
            r#"{"Players":[
            {"Subject":"opponent","PlayerIdentity":{"AccountLevel":92}},
            {"Subject":"hidden","PlayerIdentity":{"AccountLevel":31,"HideAccountLevel":true}},
            {"Subject":"observer","TeamID":"Neutral","CharacterID":null}
        ]}"#,
        )
        .unwrap();
        assert_eq!(live.players[2].character_id, "");
        let levels: Vec<_> = live
            .players
            .into_iter()
            .map(|player| player.player_identity.unwrap_or_default().visible_level())
            .collect();
        assert_eq!(levels, [Some(92), None, None]);
    }

    #[test]
    fn skips_zero_missing_and_null_account_levels() {
        for input in [r#"{"AccountLevel":0}"#, "{}", r#"{"AccountLevel":null}"#] {
            let player: PlayerIdentity = serde_json::from_str(input).unwrap();
            assert_eq!(player.visible_level(), None);
        }
    }
}
