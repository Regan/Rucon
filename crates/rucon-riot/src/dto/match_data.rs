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

impl MatchDetailsResponse {
    /// Aggregates per-player damage and shot-hitbox totals across all rounds.
    pub(crate) fn combat_totals(&self) -> HashMap<&str, CombatTotals> {
        let mut totals: HashMap<&str, CombatTotals> = HashMap::new();
        for round in self.round_results.iter().flatten() {
            for ps in round.player_stats.iter().flatten() {
                let entry = totals.entry(ps.subject.as_str()).or_default();
                for dmg in ps.damage.iter().flatten() {
                    entry.damage += u64::from(dmg.damage);
                    entry.headshots += u64::from(dmg.headshots);
                    entry.bodyshots += u64::from(dmg.bodyshots);
                    entry.legshots += u64::from(dmg.legshots);
                }
            }
        }
        totals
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
    pub(crate) round_results: Option<Vec<MatchDetailRound>>,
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
