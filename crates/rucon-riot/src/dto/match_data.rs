//! Shared wire DTOs for `pd` match history, match details, and name resolution.

use serde::{
    Deserialize,
    de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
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

/// Reduce each round directly as it is decoded without allocating intermediate
/// `Vec<Round>`, `Vec<PlayerStats>`, or `Vec<Damage>` buffers.
#[derive(Default)]
struct RoundTotals(HashMap<String, CombatTotals>);

struct NullableSeq<S>(S);

impl<'de, S: DeserializeSeed<'de, Value = ()>> DeserializeSeed<'de> for NullableSeq<S> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct OptVisitor<S>(S);
        impl<'de, S: DeserializeSeed<'de, Value = ()>> Visitor<'de> for OptVisitor<S> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an optional sequence")
            }
            fn visit_none<E>(self) -> Result<(), E> {
                Ok(())
            }
            fn visit_unit<E>(self) -> Result<(), E> {
                Ok(())
            }
            fn visit_some<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                self.0.deserialize(d)
            }
        }
        deserializer.deserialize_option(OptVisitor(self.0))
    }
}

struct DamageListSeed<'a>(&'a mut CombatTotals);

impl<'de> DeserializeSeed<'de> for DamageListSeed<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct DamageSeq<'a>(&'a mut CombatTotals);
        impl<'de> Visitor<'de> for DamageSeq<'_> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of damage entries")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while let Some(hit) = seq.next_element::<MatchDetailDamage>()? {
                    self.0.damage += u64::from(hit.damage);
                    self.0.headshots += u64::from(hit.headshots);
                    self.0.bodyshots += u64::from(hit.bodyshots);
                    self.0.legshots += u64::from(hit.legshots);
                }
                Ok(())
            }
        }
        deserializer.deserialize_seq(DamageSeq(self.0))
    }
}

enum PlayerField {
    Subject,
    Damage,
    Ignore,
}

impl<'de> Deserialize<'de> for PlayerField {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldVisitor;
        impl Visitor<'_> for FieldVisitor {
            type Value = PlayerField;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a player stats field")
            }
            fn visit_str<E>(self, value: &str) -> Result<PlayerField, E> {
                Ok(match value {
                    "subject" => PlayerField::Subject,
                    "damage" => PlayerField::Damage,
                    _ => PlayerField::Ignore,
                })
            }
        }
        deserializer.deserialize_identifier(FieldVisitor)
    }
}

struct RoundPlayerSeed<'a>(&'a mut HashMap<String, CombatTotals>);

impl<'de> DeserializeSeed<'de> for RoundPlayerSeed<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct PlayerMap<'a>(&'a mut HashMap<String, CombatTotals>);
        impl<'de> Visitor<'de> for PlayerMap<'_> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a round player stats object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                let mut subject: Option<String> = None;
                let mut delta = CombatTotals::default();
                while let Some(field) = map.next_key::<PlayerField>()? {
                    match field {
                        PlayerField::Subject => subject = map.next_value()?,
                        PlayerField::Damage => {
                            map.next_value_seed(NullableSeq(DamageListSeed(&mut delta)))?;
                        }
                        PlayerField::Ignore => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                if let Some(subject) = subject
                    && delta != CombatTotals::default()
                {
                    if let Some(total) = self.0.get_mut(&subject) {
                        total.damage += delta.damage;
                        total.headshots += delta.headshots;
                        total.bodyshots += delta.bodyshots;
                        total.legshots += delta.legshots;
                    } else {
                        self.0.insert(subject, delta);
                    }
                }
                Ok(())
            }
        }
        deserializer.deserialize_map(PlayerMap(self.0))
    }
}

struct PlayerStatsSeed<'a>(&'a mut HashMap<String, CombatTotals>);

impl<'de> DeserializeSeed<'de> for PlayerStatsSeed<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct PlayersSeq<'a>(&'a mut HashMap<String, CombatTotals>);
        impl<'de> Visitor<'de> for PlayersSeq<'_> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of round player stats")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while seq.next_element_seed(RoundPlayerSeed(self.0))?.is_some() {}
                Ok(())
            }
        }
        deserializer.deserialize_seq(PlayersSeq(self.0))
    }
}

enum RoundField {
    PlayerStats,
    Ignore,
}

impl<'de> Deserialize<'de> for RoundField {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldVisitor;
        impl Visitor<'_> for FieldVisitor {
            type Value = RoundField;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a round field")
            }
            fn visit_str<E>(self, value: &str) -> Result<RoundField, E> {
                Ok(if value == "playerStats" {
                    RoundField::PlayerStats
                } else {
                    RoundField::Ignore
                })
            }
        }
        deserializer.deserialize_identifier(FieldVisitor)
    }
}

struct RoundSeed<'a>(&'a mut HashMap<String, CombatTotals>);

impl<'de> DeserializeSeed<'de> for RoundSeed<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct RoundMap<'a>(&'a mut HashMap<String, CombatTotals>);
        impl<'de> Visitor<'de> for RoundMap<'_> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a match round object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                while let Some(field) = map.next_key::<RoundField>()? {
                    match field {
                        RoundField::PlayerStats => {
                            map.next_value_seed(NullableSeq(PlayerStatsSeed(self.0)))?;
                        }
                        RoundField::Ignore => {
                            let _ = map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(())
            }
        }
        deserializer.deserialize_map(RoundMap(self.0))
    }
}

impl<'de> Deserialize<'de> for RoundTotals {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Rounds;
        impl<'de> Visitor<'de> for Rounds {
            type Value = RoundTotals;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of match rounds")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<RoundTotals, A::Error> {
                let mut totals = HashMap::with_capacity(12);
                while seq.next_element_seed(RoundSeed(&mut totals))?.is_some() {}
                Ok(RoundTotals(totals))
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

/// Deserializes an explicit JSON `null` as `T::default()` (unlike `#[serde(default)]`,
/// which only handles missing fields).
pub(crate) fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    Ok(<Option<T> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct NameEntry {
    pub(crate) subject: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) game_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) tag_line: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MatchHistoryResponse {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) history: Vec<MatchHistoryItem>,
}

#[derive(Deserialize)]
pub(crate) struct MatchHistoryItem {
    #[serde(
        default,
        rename = "QueueID",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) queue_id: String,
    #[serde(rename = "MatchID")]
    pub(crate) match_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchDetailsResponse {
    #[serde(default)]
    pub(crate) match_info: MatchInfo,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) players: Vec<MatchDetailPlayer>,
    pub(crate) teams: Option<Vec<MatchDetailTeam>>,
    round_results: Option<RoundTotals>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct MatchInfo {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub(crate) match_id: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub(crate) map_id: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub(crate) game_start_millis: u64,
    #[serde(
        alias = "queueID",
        alias = "queueId",
        deserialize_with = "deserialize_null_default"
    )]
    pub(crate) queue_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchDetailPlayer {
    pub(crate) subject: String,
    pub(crate) account_level: Option<u32>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) hide_account_level: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) game_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) tag_line: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) team_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) party_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) character_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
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
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) won: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub(crate) rounds_won: u32,
    #[serde(default)]
    pub(crate) num_points: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct MatchDetailDamage {
    damage: u32,
    headshots: u32,
    bodyshots: u32,
    legshots: u32,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combines_rounds_and_accepts_missing_combat_data() {
        let json = r#"{"players":[],"roundResults":[
            {"roundNum":0,"playerStats":[{"damage":[{"headshots":2,"damage":90}],"subject":"a","extra":[1,2]}]},
            {"playerStats":null},
            {"playerStats":[{"subject":"a","damage":[{"bodyshots":1,"damage":40}]},{"subject":"b","damage":null}]}]}"#;
        let details: MatchDetailsResponse = serde_json::from_str(json).unwrap();
        let streamed: MatchDetailsResponse =
            serde_json::from_reader(std::io::Cursor::new(json.as_bytes())).unwrap();
        for parsed in [details, streamed] {
            assert_eq!(
                parsed.combat_totals("a"),
                CombatTotals {
                    damage: 130,
                    headshots: 2,
                    bodyshots: 1,
                    legshots: 0
                }
            );
            assert_eq!(parsed.combat_totals("b"), CombatTotals::default());
        }
        let missing: MatchDetailsResponse =
            serde_json::from_str(r#"{"players":[],"roundResults":null}"#).unwrap();
        assert_eq!(missing.combat_totals("a"), CombatTotals::default());
    }
}
