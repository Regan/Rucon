//! Shared wire DTOs for `pd` match history, match details, and name resolution.

use serde::Deserialize;
use std::collections::HashMap;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CombatTotals {
    pub(crate) damage: u64,
    pub(crate) headshots: u64,
    pub(crate) bodyshots: u64,
    pub(crate) legshots: u64,
}

impl CombatTotals {
    pub(crate) const fn hits(self) -> u64 {
        self.headshots + self.bodyshots + self.legshots
    }
}

/// Reduce each round as it is decoded. Neither consumer needs the raw damage
/// arrays, and both the scoreboard and career cache use the same totals.
#[derive(Default)]
struct RoundTotals(HashMap<String, CombatTotals>);

impl<'de> Deserialize<'de> for RoundTotals {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Rounds;
        impl<'de> serde::de::Visitor<'de> for Rounds {
            type Value = RoundTotals;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of match rounds")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<RoundTotals, A::Error> {
                let mut totals = RoundTotals::default();
                while let Some(round) = seq.next_element::<MatchDetailRound>()? {
                    for player in round.player_stats.into_iter().flatten() {
                        let total = totals.0.entry(player.subject).or_default();
                        for hit in player.damage.into_iter().flatten() {
                            total.damage += u64::from(hit.damage);
                            total.headshots += u64::from(hit.headshots);
                            total.bodyshots += u64::from(hit.bodyshots);
                            total.legshots += u64::from(hit.legshots);
                        }
                    }
                }
                Ok(totals)
            }
        }
        decoder.deserialize_seq(Rounds)
    }
}

impl MatchDetailsResponse {
    pub(crate) fn combat_totals(&self, subject: &str) -> CombatTotals {
        self.round_results
            .as_ref()
            .and_then(|rounds| rounds.0.get(subject))
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct NameEntry {
    pub(crate) subject: String,
    #[serde(default)]
    pub(crate) game_name: String,
    #[serde(default)]
    pub(crate) tag_line: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MatchHistoryResponse {
    #[serde(default)]
    pub(crate) history: Vec<MatchHistoryItem>,
}

#[derive(Deserialize)]
pub(crate) struct MatchHistoryItem {
    #[serde(rename = "MatchID")]
    pub(crate) match_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchDetailsResponse {
    #[serde(default)]
    pub(crate) match_info: MatchInfo,
    #[serde(default)]
    pub(crate) players: Vec<MatchDetailPlayer>,
    pub(crate) teams: Option<Vec<MatchDetailTeam>>,
    round_results: Option<RoundTotals>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MatchInfo {
    pub(crate) match_id: String,
    pub(crate) map_id: String,
    pub(crate) game_start_millis: u64,
    #[serde(alias = "queueID", alias = "queueId")]
    pub(crate) queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchDetailPlayer {
    pub(crate) subject: String,
    pub(crate) account_level: Option<u32>,
    #[serde(default)]
    pub(crate) hide_account_level: bool,
    #[serde(default)]
    pub(crate) game_name: String,
    #[serde(default)]
    pub(crate) tag_line: String,
    #[serde(default)]
    pub(crate) team_id: String,
    #[serde(default)]
    pub(crate) party_id: String,
    #[serde(default)]
    pub(crate) character_id: String,
    #[serde(default)]
    pub(crate) competitive_tier: u32,
    pub(crate) stats: Option<MatchDetailStats>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MatchDetailStats {
    pub(crate) score: u32,
    pub(crate) rounds_played: u32,
    pub(crate) kills: u32,
    pub(crate) deaths: u32,
    pub(crate) assists: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchDetailTeam {
    pub(crate) team_id: String,
    #[serde(default)]
    pub(crate) won: bool,
    #[serde(default)]
    pub(crate) rounds_won: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchDetailRound {
    pub(crate) player_stats: Option<Vec<MatchDetailRoundPlayer>>,
}

#[derive(Deserialize)]
pub(crate) struct MatchDetailRoundPlayer {
    pub(crate) subject: String,
    pub(crate) damage: Option<Vec<MatchDetailDamage>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct MatchDetailDamage {
    pub(crate) damage: u32,
    pub(crate) headshots: u32,
    pub(crate) bodyshots: u32,
    pub(crate) legshots: u32,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combines_rounds_and_accepts_missing_combat_data() {
        let details: MatchDetailsResponse = serde_json::from_str(r#"{"players":[],"roundResults":[
            {"playerStats":[{"subject":"a","damage":[{"headshots":2,"damage":90}]}]},
            {"playerStats":[{"subject":"a","damage":[{"bodyshots":1,"damage":40}]},{"subject":"b","damage":null}]}]}"#).unwrap();
        assert_eq!(
            details.combat_totals("a"),
            CombatTotals {
                damage: 130,
                headshots: 2,
                bodyshots: 1,
                legshots: 0
            }
        );
        assert_eq!(details.combat_totals("b"), CombatTotals::default());
        let missing: MatchDetailsResponse =
            serde_json::from_str(r#"{"players":[],"roundResults":null}"#).unwrap();
        assert_eq!(missing.combat_totals("a"), CombatTotals::default());
    }
}
