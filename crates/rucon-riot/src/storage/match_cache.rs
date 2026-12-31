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
    pub(crate) games: HashMap<String, CompletedGame>,
    pub(crate) parties: HashMap<String, String>,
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
        let raw_parties = d
            .players
            .iter()
            .map(|p| (p.subject.clone(), p.party_id.clone()))
            .collect();
        let parties = shared_parties(raw_parties);
        let games: HashMap<String, CompletedGame> = d
            .players
            .iter()
            .filter_map(|p| {
                let s = p.stats.as_ref()?;
                let c = d.combat_totals(&p.subject);
                Some((
                    p.subject.clone(),
                    CompletedGame {
                        won: won.contains(p.team_id.as_str()),
                        kills: s.kills,
                        deaths: s.deaths,
                        rounds: s.rounds_played,
                        score: s.score,
                        headshots: c.headshots as u32,
                        bodyshots: c.bodyshots as u32,
                        legshots: c.legshots as u32,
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
    g: &'a HashMap<String, CompletedGame>,
    p: &'a HashMap<String, String>,
}

fn write_games<S: serde::Serializer>(
    games: &HashMap<String, CompletedGame>,
    writer: S,
) -> Result<S::Ok, S::Error> {
    writer.collect_map(games.iter().map(|(id, game)| (id, DiskGame::from(game))))
}

fn shared_parties(mut parties: HashMap<String, String>) -> HashMap<String, String> {
    let shared: HashSet<String> = {
        let mut seen = HashSet::new();
        let mut shared = HashSet::new();
        for group in parties.values() {
            if !group.is_empty() && !seen.insert(group.as_str()) {
                shared.insert(group.clone());
            }
        }
        shared
    };
    parties.retain(|_, group| shared.contains(group));
    parties.shrink_to_fit();
    parties
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredMatches {
    Ordered(Vec<(String, DiskMatch)>),
    LegacyMap(HashMap<String, DiskMatch>),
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
                let games = m.g.into_iter().map(|(p, g)| (p, g.into())).collect();
                (
                    id,
                    CachedMatch {
                        games,
                        parties: shared_parties(m.p),
                    },
                )
            })
            .collect()
    }

    pub(crate) fn save(&self, matches: &[(String, Arc<CachedMatch>)]) {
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
        super::write_json_atomic(&self.path, &disk);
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
            old.insert(id.to_owned(), party.to_owned());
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
        assert_eq!(parsed.parties.get("a").map(String::as_str), Some("p1"));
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
