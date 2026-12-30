//! Compact disk persistence for immutable completed match summaries and party IDs.

use crate::dto::match_data::MatchDetailsResponse;
use ruvealer_core::CompletedGame;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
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
        let parties: HashMap<String, String> = d
            .players
            .iter()
            .filter(|p| !p.party_id.is_empty())
            .map(|p| (p.subject.clone(), p.party_id.clone()))
            .collect();
        let mut games: HashMap<String, CompletedGame> = d
            .players
            .iter()
            .filter_map(|p| {
                let s = p.stats.as_ref()?;
                Some((
                    p.subject.clone(),
                    CompletedGame {
                        won: won.contains(p.team_id.as_str()),
                        kills: s.kills,
                        deaths: s.deaths,
                        rounds: s.rounds_played,
                        score: s.score,
                        ..Default::default()
                    },
                ))
            })
            .collect();
        for round in d.round_results.iter().flatten() {
            for p in round.player_stats.iter().flatten() {
                let Some(game) = games.get_mut(&p.subject) else {
                    continue;
                };
                for hit in p.damage.iter().flatten() {
                    game.headshots += hit.headshots;
                    game.bodyshots += hit.bodyshots;
                    game.legshots += hit.legshots;
                }
            }
        }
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

#[derive(Serialize, Deserialize)]
struct DiskMatch {
    g: HashMap<String, DiskGame>,
    p: HashMap<String, String>,
}

/// Persists `CachedMatch` entries to a JSON file with a configurable capacity cap.
pub(crate) struct MatchCacheStorage {
    path: PathBuf,
    max_entries: usize,
}

impl MatchCacheStorage {
    pub(crate) fn new(path: PathBuf, max_entries: usize) -> Self {
        Self { path, max_entries }
    }

    pub(crate) fn load(&self) -> HashMap<String, CachedMatch> {
        let Ok(raw) = fs::read(&self.path) else {
            return HashMap::new();
        };
        let Ok(disk) = serde_json::from_slice::<HashMap<String, DiskMatch>>(&raw) else {
            return HashMap::new();
        };
        disk.into_iter()
            .take(self.max_entries)
            .map(|(id, m)| {
                (
                    id,
                    CachedMatch {
                        games: m
                            .g
                            .into_iter()
                            .map(|(p, g)| {
                                (
                                    p,
                                    CompletedGame {
                                        won: g.w,
                                        kills: g.k,
                                        deaths: g.d,
                                        rounds: g.r,
                                        score: g.s,
                                        headshots: g.h,
                                        bodyshots: g.b,
                                        legshots: g.l,
                                    },
                                )
                            })
                            .collect(),
                        parties: m.p,
                    },
                )
            })
            .collect()
    }

    pub(crate) fn save(&self, matches: &HashMap<String, CachedMatch>) {
        let disk: HashMap<&str, DiskMatch> = matches
            .iter()
            .take(self.max_entries)
            .map(|(id, m)| {
                (
                    id.as_str(),
                    DiskMatch {
                        g: m.games
                            .iter()
                            .map(|(p, g)| {
                                (
                                    p.clone(),
                                    DiskGame {
                                        w: g.won,
                                        k: g.kills,
                                        d: g.deaths,
                                        r: g.rounds,
                                        s: g.score,
                                        h: g.headshots,
                                        b: g.bodyshots,
                                        l: g.legshots,
                                    },
                                )
                            })
                            .collect(),
                        p: m.parties.clone(),
                    },
                )
            })
            .collect();
        if let Ok(json) = serde_json::to_vec(&disk) {
            if let Some(dir) = self.path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(&self.path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_match_details_and_round_trips_disk_cache() {
        let details: MatchDetailsResponse = serde_json::from_str(
            r#"{"players":[
                {"subject":"a","teamId":"Blue","partyId":"p1","stats":{"score":4200,"roundsPlayed":20,"kills":18,"deaths":12,"assists":3}},
                {"subject":"b","teamId":"Red","partyId":"p2","stats":{"score":3000,"roundsPlayed":20,"kills":10,"deaths":15}},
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
        let a = parsed.games["a"];
        assert!(a.won && !parsed.games["b"].won);
        assert_eq!(
            (a.kills, a.rounds, a.headshots, a.bodyshots),
            (18, 20, 2, 1)
        );

        let path = std::env::temp_dir().join(format!(
            "ruvealer_match_cache_test_{}.json",
            std::process::id()
        ));
        let storage = MatchCacheStorage::new(path.clone(), 10);
        let mut map = HashMap::new();
        map.insert("m-1".to_owned(), parsed.clone());
        storage.save(&map);
        let reloaded = storage.load();
        let _ = fs::remove_file(&path);
        assert_eq!(reloaded.get("m-1"), Some(&parsed));
    }
}
