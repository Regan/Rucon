//! Decoded base64 private payload from local `/chat/v4/presences`.

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default, serde::Deserialize)]
pub(crate) struct PresenceList {
    presences: Option<Vec<Entry>>,
}

#[derive(serde::Deserialize)]
struct Entry {
    product: Option<String>,
    puuid: Option<String>,
    private: Option<String>,
}

impl PresenceList {
    fn valorant(&self) -> impl Iterator<Item = (&str, &str)> {
        self.presences
            .iter()
            .flatten()
            .filter(|p| p.product.as_deref() == Some("valorant"))
            .filter_map(|p| Some((p.puuid.as_deref()?, p.private.as_deref()?)))
    }

    pub(crate) fn local(&self, local: &str) -> Option<Presence> {
        self.valorant()
            .filter(|(id, _)| *id == local)
            .filter_map(|(_, data)| Presence::parse_base64(data))
            .last()
    }

    /// Decode only the active roster, reusing the local presence read for phase detection.
    pub(crate) fn parties(
        &self,
        local: &str,
        own: Option<&Presence>,
        active: impl Fn(&str) -> bool,
    ) -> HashMap<String, String> {
        self.valorant()
            .filter(|(id, _)| active(id))
            .filter_map(|(id, data)| {
                let party = if id == local {
                    own?.party.clone()
                } else {
                    Presence::parse_base64(data)?.party
                };
                (!party.is_empty()).then(|| (id.to_owned(), party))
            })
            .collect()
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Presence {
    pub(crate) state: String,
    pub(crate) queue: String,
    pub(crate) map: String,
    pub(crate) score: Option<[u16; 2]>,
    pub(crate) party: String,
    pub(crate) version: String,
}

impl Presence {
    /// Decodes either the legacy flat presence JSON or newer nested presence JSON.
    pub(crate) fn parse_base64(private: &str) -> Option<Self> {
        let data: Value = serde_json::from_slice(&STANDARD.decode(private.trim()).ok()?).ok()?;
        let score = number(&data, "partyOwnerMatchScoreAllyTeam")
            .zip(number(&data, "partyOwnerMatchScoreEnemyTeam"))
            .map(|(a, b)| [a, b]);
        let map = {
            let m = text(&data, "matchMap");
            if m.is_empty() {
                text(&data, "partyOwnerMatchMap")
            } else {
                m
            }
        };
        Some(Self {
            state: text(&data, "sessionLoopState").to_ascii_uppercase(),
            queue: text(&data, "queueId"),
            map,
            score,
            party: text(&data, "partyId"),
            version: text(&data, "partyClientVersion"),
        })
    }
}

fn find_non_empty_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    match v {
        Value::Object(map) => {
            if let Some(s) = map
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                return Some(s);
            }
            map.values()
                .find_map(|child| find_non_empty_str(child, key))
        }
        Value::Array(items) => items
            .iter()
            .find_map(|child| find_non_empty_str(child, key)),
        _ => None,
    }
}

fn text(v: &Value, key: &str) -> String {
    for section in ["matchPresenceData", "partyPresenceData"] {
        if let Some(s) = v
            .get(section)
            .and_then(|sub| sub.get(key))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return s.to_owned();
        }
    }
    find_non_empty_str(v, key).unwrap_or_default().to_owned()
}

fn parse_u16(v: &Value) -> Option<u16> {
    v.as_u64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .and_then(|n| u16::try_from(n).ok())
}

fn find_u16(v: &Value, key: &str) -> Option<u16> {
    match v {
        Value::Object(map) => {
            if let Some(n) = map.get(key).and_then(parse_u16) {
                return Some(n);
            }
            map.values().find_map(|child| find_u16(child, key))
        }
        Value::Array(items) => items.iter().find_map(|child| find_u16(child, key)),
        _ => None,
    }
}

fn number(v: &Value, key: &str) -> Option<u16> {
    for section in ["partyPresenceData", "matchPresenceData"] {
        if let Some(n) = v
            .get(section)
            .and_then(|sub| sub.get(key))
            .and_then(parse_u16)
        {
            return Some(n);
        }
    }
    find_u16(v, key)
}

#[cfg(test)]
mod tests {
    #[test]
    fn presence_list_skips_contacts_outside_the_roster() {
        let data = STANDARD.encode(r#"{"sessionLoopState":"menus","partyId":"group"}"#);
        let list: PresenceList = serde_json::from_value(serde_json::json!({"presences":[
            {"product":"valorant","puuid":"me","private":data},
            {"product":"valorant","puuid":"ally","private":data},
            {"product":"valorant","puuid":"contact","private":data},
            {"product":"other","puuid":"elsewhere","private":data},
            {"product":"valorant","puuid":"unknown","private":null}
        ]}))
        .unwrap();
        let local = list.local("me").unwrap();
        assert_eq!(local.state, "MENUS");
        let parties = list.parties("me", Some(&local), |id| id != "contact");
        assert_eq!(parties.len(), 2);
        assert_eq!(parties["ally"], "group");
        assert_eq!(parties["me"], "group");
    }
    use super::*;

    #[test]
    fn decodes_flat_and_nested_presence_formats() {
        let flat = STANDARD.encode(
            r#"{"isValid":true,"sessionLoopState":"INGAME","queueId":"competitive",
                "matchMap":"/Game/Maps/Ascent/Ascent","partyOwnerMatchScoreAllyTeam":5,
                "partyOwnerMatchScoreEnemyTeam":3,"partyId":"p1","partyClientVersion":"release-1"}"#,
        );
        assert_eq!(
            Presence::parse_base64(&flat).unwrap(),
            Presence {
                state: "INGAME".into(),
                queue: "competitive".into(),
                map: "/Game/Maps/Ascent/Ascent".into(),
                score: Some([5, 3]),
                party: "p1".into(),
                version: "release-1".into(),
            }
        );

        let nested = STANDARD.encode(
            r#"{"isValid":true,"matchPresenceData":{"sessionLoopState":"pregame"},
                "partyPresenceData":{"partyId":"p2","partyOwnerMatchScoreAllyTeam":"0"}}"#,
        );
        let p = Presence::parse_base64(&nested).unwrap();
        assert_eq!(
            (p.state.as_str(), p.party.as_str(), p.score),
            ("PREGAME", "p2", None)
        );
        assert!(Presence::parse_base64("not base64!").is_none());

        let shadowed = STANDARD.encode(
            r#"{"sessionLoopState":"INGAME","queueId":"","matchMap":"",
                "matchPresenceData":{"queueId":"competitive","matchMap":"/Game/Maps/Bind/Bind"}}"#,
        );
        let s = Presence::parse_base64(&shadowed).unwrap();
        assert_eq!(s.queue, "competitive");
        assert_eq!(s.map, "/Game/Maps/Bind/Bind");

        let shadowed_scores = STANDARD.encode(
            r#"{"sessionLoopState":"INGAME",
                "partyOwnerMatchScoreAllyTeam":null,
                "partyOwnerMatchScoreEnemyTeam":"",
                "partyPresenceData":{"partyOwnerMatchScoreAllyTeam":7,"partyOwnerMatchScoreEnemyTeam":"4"}}"#,
        );
        assert_eq!(
            Presence::parse_base64(&shadowed_scores).unwrap().score,
            Some([7, 4])
        );
    }
}
