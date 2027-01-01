//! Wire DTOs and parsing for `shared/content-service` seasons and `pd/mmr` ranks.

use rucon_core::RankTier;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// Act 1 of Episode 5 introduced Ascendant and shifted Immortal/Radiant tiers by +3.
// Compare against the content service's act StartTime (2022-06-21T04:15:00Z).
const ASCENDANT_START_ISO: &str = "2022-06-21";

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct RankSummary {
    pub(crate) rank: Option<RankTier>,
    pub(crate) rr: Option<u16>,
    pub(crate) peak: Option<RankTier>,
}

#[derive(Default, Debug)]
pub(crate) struct SeasonIndex {
    pub(crate) current_act: Option<String>,
    pub(crate) pre_ascendant: HashSet<String>,
}

impl SeasonIndex {
    pub(crate) fn from_content(content: &ContentResponse) -> Self {
        Self {
            current_act: content
                .seasons
                .iter()
                .filter(|s| s.is_active && s.kind.eq_ignore_ascii_case("act"))
                .max_by(|a, b| a.start_time.cmp(&b.start_time))
                .map(|s| s.id.to_ascii_lowercase()),
            pre_ascendant: content
                .seasons
                .iter()
                .filter(|s| !s.start_time.is_empty() && s.start_time.as_str() < ASCENDANT_START_ISO)
                .map(|s| s.id.to_ascii_lowercase())
                .collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ContentResponse {
    #[serde(default)]
    pub(crate) seasons: Vec<SeasonEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct SeasonEntry {
    #[serde(rename = "ID")]
    pub(crate) id: String,
    #[serde(default, rename = "Type")]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) start_time: String,
    #[serde(default)]
    pub(crate) is_active: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MmrResponse {
    pub(crate) queue_skills: Option<HashMap<String, QueueSkill>>,
    pub(crate) latest_competitive_update: Option<LatestCompetitiveUpdate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct QueueSkill {
    #[serde(rename = "SeasonalInfoBySeasonID")]
    pub(crate) seasonal_info_by_season_id: Option<HashMap<String, SeasonInfo>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct SeasonInfo {
    #[serde(default)]
    pub(crate) competitive_tier: u32,
    #[serde(default)]
    pub(crate) ranked_rating: u32,
    #[serde(default)]
    pub(crate) number_of_games: u32,
    pub(crate) wins_by_tier: Option<HashMap<String, u32>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct LatestCompetitiveUpdate {
    #[serde(default, rename = "SeasonID")]
    pub(crate) season_id: String,
    #[serde(default)]
    pub(crate) tier_after_update: u32,
    #[serde(default)]
    pub(crate) ranked_rating_after_update: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CompetitiveUpdates {
    pub(crate) subject: String,
    #[serde(default)]
    pub(crate) matches: Vec<CompetitiveUpdate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CompetitiveUpdate {
    #[serde(rename = "MatchID")]
    pub(crate) match_id: String,
    pub(crate) ranked_rating_earned: Option<i32>,
}

impl MmrResponse {
    /// Summarizes current rank, RR, and lifetime normalized peak rank.
    /// Players with no ranked placements in the current act explicitly resolve to `RankTier::UNRATED`.
    pub(crate) fn summarize(&self, seasons: &SeasonIndex) -> RankSummary {
        let comp = self
            .queue_skills
            .as_ref()
            .and_then(|q| q.get("competitive"))
            .and_then(|q| q.seasonal_info_by_season_id.as_ref());

        let mut peak = None;
        let mut rank = None;
        let mut rr = None;

        for (id, info) in comp.into_iter().flatten() {
            let id = id.to_ascii_lowercase();
            let legacy = seasons.pre_ascendant.contains(&id);
            let best = info
                .wins_by_tier
                .iter()
                .flatten()
                .filter(|(_, wins)| **wins > 0)
                .filter_map(|(t, _)| t.parse::<u32>().ok())
                .chain((info.number_of_games > 0).then_some(info.competitive_tier))
                .filter_map(|t| RankTier::from_ranked(u8::try_from(t).unwrap_or(0), legacy))
                .max();
            peak = peak.max(best);

            if seasons.current_act.as_deref() == Some(id.as_str()) {
                let current = if info.number_of_games == 0 {
                    None
                } else {
                    RankTier::from_ranked(u8::try_from(info.competitive_tier).unwrap_or(0), false)
                };
                rank = Some(current.unwrap_or(RankTier::UNRATED));
                rr = current.map(|_| info.ranked_rating.min(u32::from(u16::MAX)) as u16);
            }
        }

        if rank.is_none()
            && let Some(latest) = &self.latest_competitive_update
        {
            let current = seasons.current_act.as_deref();
            if current.is_none() || current == Some(latest.season_id.to_ascii_lowercase().as_str())
            {
                let t = RankTier::from_ranked(
                    u8::try_from(latest.tier_after_update).unwrap_or(0),
                    false,
                );
                peak = peak.max(t);
                rank = Some(t.unwrap_or(RankTier::UNRATED));
                rr = t.map(|_| latest.ranked_rating_after_update.min(u32::from(u16::MAX)) as u16);
            }
        }

        RankSummary {
            rank: rank.or(Some(RankTier::UNRATED)),
            rr,
            peak,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_ascendant_act_uses_modern_tiers() {
        let content: ContentResponse = serde_json::from_str(
            r#"{"Seasons":[
                {"ID":"previous","Type":"act","StartTime":"2022-04-26T04:15:00Z"},
                {"ID":"first","Type":"act","StartTime":"2022-06-21T04:15:00Z"},
                {"ID":"later","Type":"act","StartTime":"2023-10-31T04:15:00Z"}
            ]}"#,
        )
        .unwrap();
        let seasons = SeasonIndex::from_content(&content);
        assert!(seasons.pre_ascendant.contains("previous"));
        assert!(!seasons.pre_ascendant.contains("first"));
        let mmr: MmrResponse = serde_json::from_str(
            r#"{"QueueSkills":{"competitive":{"SeasonalInfoBySeasonID":{
                "first":{"NumberOfGames":416,"CompetitiveTier":21,"WinsByTier":{"24":48}},
                "later":{"NumberOfGames":207,"CompetitiveTier":25,"WinsByTier":{"26":8}}
            }}}}"#,
        )
        .unwrap();
        assert_eq!(mmr.summarize(&seasons).peak, RankTier::from_tier(26));
    }

    #[test]
    fn summarizes_current_rank_rr_unrated_and_legacy_peak() {
        let mmr: MmrResponse = serde_json::from_str(
            r#"{"QueueSkills":{"competitive":{"SeasonalInfoBySeasonID":{
                "OLD":{"CompetitiveTier":20,"RankedRating":50,"NumberOfGames":30,"WinsByTier":{"21":3,"24":1}},
                "now":{"CompetitiveTier":19,"RankedRating":64,"NumberOfGames":12,"WinsByTier":{"18":4,"19":2,"24":0}},
                "mid":{"CompetitiveTier":0,"RankedRating":0,"NumberOfGames":0,"WinsByTier":null}}}},
               "LatestCompetitiveUpdate":{"SeasonID":"now","TierAfterUpdate":19,"RankedRatingAfterUpdate":64}}"#,
        )
        .unwrap();

        let seasons = SeasonIndex {
            current_act: Some("now".into()),
            pre_ascendant: ["old".to_owned()].into(),
        };
        assert_eq!(
            mmr.summarize(&seasons),
            RankSummary {
                rank: RankTier::from_tier(19),
                rr: Some(64),
                peak: RankTier::from_tier(27),
            }
        );

        let next_act = SeasonIndex {
            current_act: Some("next".into()),
            ..Default::default()
        };
        assert_eq!(
            mmr.summarize(&next_act),
            RankSummary {
                rank: Some(RankTier::UNRATED),
                rr: None,
                peak: RankTier::from_tier(24),
            }
        );

        let zero_win_only: MmrResponse = serde_json::from_str(
            r#"{"QueueSkills":{"competitive":{"SeasonalInfoBySeasonID":{
                "now":{"CompetitiveTier":19,"RankedRating":10,"NumberOfGames":5,"WinsByTier":{"24":0}}}}}}"#,
        )
        .unwrap();
        assert_eq!(
            zero_win_only.summarize(&seasons).peak,
            RankTier::from_tier(19)
        );

        let zero_game_carryover: MmrResponse = serde_json::from_str(
            r#"{"QueueSkills":{"competitive":{"SeasonalInfoBySeasonID":{
                "now":{"CompetitiveTier":22,"RankedRating":0,"NumberOfGames":0,"WinsByTier":{}}}}}}"#,
        )
        .unwrap();
        assert_eq!(zero_game_carryover.summarize(&seasons).peak, None);

        let overlapping: ContentResponse = serde_json::from_str(
            r#"{"Seasons":[
                {"ID":"older","Type":"act","StartTime":"2026-01-01","IsActive":true},
                {"ID":"newer","Type":"act","StartTime":"2026-03-01","IsActive":true}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            SeasonIndex::from_content(&overlapping)
                .current_act
                .as_deref(),
            Some("newer")
        );

        let fallback_only: MmrResponse = serde_json::from_str(
            r#"{"LatestCompetitiveUpdate":{"SeasonID":"now","TierAfterUpdate":22,"RankedRatingAfterUpdate":33}}"#,
        )
        .unwrap();
        assert_eq!(
            fallback_only.summarize(&seasons),
            RankSummary {
                rank: RankTier::from_tier(22),
                rr: Some(33),
                peak: RankTier::from_tier(22),
            }
        );

        let empty_updates: CompetitiveUpdates =
            serde_json::from_str(r#"{"Subject":"me"}"#).unwrap();
        assert!(empty_updates.matches.is_empty());
    }
}
