//! Compact disk persistence for immutable completed match summaries and party IDs.

use crate::dto::match_data::MatchDetailsResponse;
use rucon_core::CompletedGame;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedMatch {
    pub(crate) games: HashMap<Arc<str>, CompletedGame>,
    pub(crate) parties: HashMap<Arc<str>, Arc<str>>,
}

impl CachedMatch {
    pub(crate) fn from_details(d: &MatchDetailsResponse) -> Self {
        let won: HashSet<_> = d
            .teams
            .iter()
            .flatten()
            .filter(|t| t.won)
            .map(|t| t.team_id.as_str())
            .collect();
        let mut player_ids: HashMap<&str, Arc<str>> = HashMap::with_capacity(d.players.len());
        let mut party_ids: HashMap<&str, Arc<str>> = HashMap::new();
        let empty_party: Arc<str> = Arc::from("");
        let mut raw_parties = HashMap::with_capacity(d.players.len());
        for p in &d.players {
            let pid = player_ids
                .entry(p.subject.as_str())
                .or_insert_with(|| Arc::from(p.subject.as_str()))
                .clone();
            let group = if p.party_id.is_empty() {
                empty_party.clone()
            } else {
                party_ids
                    .entry(p.party_id.as_str())
                    .or_insert_with(|| Arc::from(p.party_id.as_str()))
                    .clone()
            };
            raw_parties.insert(pid, group);
        }
        let parties = shared_parties(raw_parties);
        let games: HashMap<Arc<str>, CompletedGame> = d
            .players
            .iter()
            .filter_map(|p| {
                let s = p.stats.as_ref()?;
                let c = d.combat_totals(&p.subject);
                let pid = player_ids
                    .get(p.subject.as_str())
                    .cloned()
                    .unwrap_or_else(|| Arc::from(p.subject.as_str()));
                Some((
                    pid,
                    CompletedGame {
                        won: won.contains(p.team_id.as_str()),
                        kills: s.kills,
                        deaths: s.deaths,
                        rounds: s.rounds_played,
                        score: s.score,
                        headshots: u32::try_from(c.headshots).unwrap_or(u32::MAX),
                        bodyshots: u32::try_from(c.bodyshots).unwrap_or(u32::MAX),
                        legshots: u32::try_from(c.legshots).unwrap_or(u32::MAX),
                    },
                ))
            })
            .collect();
        Self { games, parties }
    }
}

#[derive(Serialize, Deserialize)]
struct DiskGame {
    w: bool,
    k: u32,
    d: u32,
    r: u32,
    s: u32,
    h: u32,
    b: u32,
    l: u32,
}

impl From<&CompletedGame> for DiskGame {
    fn from(g: &CompletedGame) -> Self {
        Self {
            w: g.won,
            k: g.kills,
            d: g.deaths,
            r: g.rounds,
            s: g.score,
            h: g.headshots,
            b: g.bodyshots,
            l: g.legshots,
        }
    }
}

impl From<DiskGame> for CompletedGame {
    fn from(g: DiskGame) -> Self {
        Self {
            won: g.w,
            kills: g.k,
            deaths: g.d,
            rounds: g.r,
            score: g.s,
            headshots: g.h,
            bodyshots: g.b,
            legshots: g.l,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct DiskMatch {
    g: HashMap<String, DiskGame>,
    p: HashMap<String, String>,
}

/// Serialize borrowed entries in the same format as legacy cache files.
#[derive(Serialize)]
struct MatchRef<'a> {
    #[serde(serialize_with = "write_games")]
    g: &'a HashMap<Arc<str>, CompletedGame>,
    #[serde(serialize_with = "write_parties")]
    p: &'a HashMap<Arc<str>, Arc<str>>,
}

fn write_games<S: serde::Serializer>(
    games: &HashMap<Arc<str>, CompletedGame>,
    writer: S,
) -> Result<S::Ok, S::Error> {
    writer.collect_map(
        games
            .iter()
            .map(|(id, game)| (id.as_ref(), DiskGame::from(game))),
    )
}

fn write_parties<S: serde::Serializer>(
    parties: &HashMap<Arc<str>, Arc<str>>,
    writer: S,
) -> Result<S::Ok, S::Error> {
    writer.collect_map(
        parties
            .iter()
            .map(|(id, group)| (id.as_ref(), group.as_ref())),
    )
}

fn shared_parties(mut parties: HashMap<Arc<str>, Arc<str>>) -> HashMap<Arc<str>, Arc<str>> {
    let shared: HashSet<Arc<str>> = {
        let mut seen = HashSet::new();
        let mut shared = HashSet::new();
        for group in parties.values() {
            if !group.is_empty() && !seen.insert(group.as_ref()) {
                shared.insert(group.clone());
            }
        }
        shared
    };
    parties.retain(|_, group| shared.contains(group));
    parties.shrink_to_fit();
    parties
}

enum StoredMatches {
    Ordered(Vec<(String, DiskMatch)>),
    LegacyMap(HashMap<String, DiskMatch>),
}

// Dispatch on the JSON container without buffering an untagged intermediate tree.
impl<'de> Deserialize<'de> for StoredMatches {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Matches;
        impl<'de> serde::de::Visitor<'de> for Matches {
            type Value = StoredMatches;
            fn expecting(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                fmt.write_str("an ordered list of matches or a legacy match map")
            }
            fn visit_seq<S: serde::de::SeqAccess<'de>>(
                self,
                seq: S,
            ) -> Result<Self::Value, S::Error> {
                Vec::deserialize(serde::de::value::SeqAccessDeserializer::new(seq))
                    .map(StoredMatches::Ordered)
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                map: M,
            ) -> Result<Self::Value, M::Error> {
                HashMap::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    .map(StoredMatches::LegacyMap)
            }
        }
        deserializer.deserialize_any(Matches)
    }
}

/// Persists `CachedMatch` entries to a JSON file with a configurable capacity cap,
/// preserving LRU order (oldest-first) across restarts while reading legacy maps.
#[derive(Clone)]
pub(crate) struct MatchCacheStorage {
    path: PathBuf,
    max_entries: usize,
}

impl MatchCacheStorage {
    pub(crate) fn new(path: PathBuf, max_entries: usize) -> Self {
        Self { path, max_entries }
    }

    pub(crate) fn load(&self) -> Vec<(String, CachedMatch)> {
        let entries: Vec<(String, DiskMatch)> = match super::read_cache::<StoredMatches>(&self.path)
        {
            Some(StoredMatches::Ordered(list)) => list,
            Some(StoredMatches::LegacyMap(map)) => map.into_iter().collect(),
            None => return Vec::new(),
        };
        let skip = entries.len().saturating_sub(self.max_entries);
        entries
            .into_iter()
            .skip(skip)
            .map(|(id, m)| {
                let mut player_ids: HashMap<String, Arc<str>> = HashMap::with_capacity(m.g.len());
                let games =
                    m.g.into_iter()
                        .map(|(p, g)| {
                            let pid = player_ids
                                .entry(p)
                                .or_insert_with_key(|k| Arc::from(k.as_str()))
                                .clone();
                            (pid, g.into())
                        })
                        .collect();
                let mut party_ids: HashMap<String, Arc<str>> = HashMap::new();
                let raw_parties =
                    m.p.into_iter()
                        .map(|(p, group)| {
                            let pid = player_ids
                                .get(&p)
                                .cloned()
                                .unwrap_or_else(|| Arc::from(p.as_str()));
                            let gid = party_ids
                                .entry(group)
                                .or_insert_with_key(|k| Arc::from(k.as_str()))
                                .clone();
                            (pid, gid)
                        })
                        .collect();
                (
                    id,
                    CachedMatch {
                        games,
                        parties: shared_parties(raw_parties),
                    },
                )
            })
            .collect()
    }

    pub(crate) fn save(&self, matches: &[(String, Arc<CachedMatch>)]) -> bool {
        let skip = matches.len().saturating_sub(self.max_entries);
        let disk: Vec<(&str, MatchRef<'_>)> = matches
            .iter()
            .skip(skip)
            .map(|(id, m)| {
                (
                    id.as_str(),
                    MatchRef {
                        g: &m.games,
                        p: &m.parties,
                    },
                )
            })
            .collect();
        super::write_json_atomic(&self.path, &disk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_solo_and_missing_party_ids_do_not_create_links() {
        let mut old = HashMap::new();
        for (id, party) in [
            ("a", "shared"),
            ("b", "shared"),
            ("c", "solo"),
            ("d", ""),
            ("e", ""),
        ] {
            old.insert(Arc::from(id), Arc::from(party));
        }
        let compact = shared_parties(old);
        assert_eq!(compact.len(), 2);
        assert_eq!(compact["a"], compact["b"]);
    }

    #[test]
    fn parses_match_details_and_round_trips_disk_cache() {
        let details: MatchDetailsResponse = serde_json::from_str(
            r#"{"players":[
                {"subject":"a","teamId":"Blue","partyId":"p1","stats":{"score":4200,"roundsPlayed":20,"kills":18,"deaths":12,"assists":3}},
                {"subject":"b","teamId":"Red","partyId":"p2","stats":{"score":3000,"roundsPlayed":20,"kills":10,"deaths":15}},
                {"subject":"ally","teamId":"Blue","partyId":"p1","stats":null},
                {"subject":"coach","teamId":"Red","stats":null}],
               "teams":[{"teamId":"Blue","won":true,"roundsWon":13},{"teamId":"Red","won":false}],
               "roundResults":[{"playerStats":[{"subject":"a","damage":[{"receiver":"b","damage":150,"legshots":0,"bodyshots":1,"headshots":2}]},
                                               {"subject":"b","damage":null}]},
                               {"playerStats":null}]}"#,
        )
        .unwrap();

        let parsed = CachedMatch::from_details(&details);
        assert_eq!(parsed.games.len(), 2);
        assert_eq!(parsed.parties.get("a").map(AsRef::as_ref), Some("p1"));
        assert!(!parsed.parties.contains_key("coach"));
        assert!(!parsed.parties.contains_key("b"));
        assert_eq!(parsed.parties.len(), 2);
        let a = parsed.games["a"];
        assert!(a.won && !parsed.games["b"].won);
        assert_eq!(
            (a.kills, a.rounds, a.headshots, a.bodyshots),
            (18, 20, 2, 1)
        );

        let path = std::env::temp_dir().join(format!(
            "rucon_match_cache_test_{}.json",
            std::process::id()
        ));
        let storage = MatchCacheStorage::new(path.clone(), 10);
        let list = vec![
            ("m-old".to_owned(), Arc::new(CachedMatch::default())),
            ("m-1".to_owned(), Arc::new(parsed.clone())),
        ];
        storage.save(&list);
        let reloaded = storage.load();
        let _ = std::fs::remove_file(&path);
        assert_eq!(reloaded.len(), 2);
        assert_eq!(reloaded[0].0, "m-old");
        assert_eq!(reloaded[1].0, "m-1");
        assert_eq!(&reloaded[1].1, &parsed);
    }
}
