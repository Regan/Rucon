//! Background workers that turn Riot match history into career statistics.
//! Requests are queued in roster order and deduplicated; completed match
//! details are shared between every player who appeared in them.

use crate::client::{Error, Result, Riot};
use ruvealer_core::{Game, HISTORY_LIMIT, Mode, Stats, normalize_tier, summarize};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

const WORKERS: usize = 2;
/// Re-check a player's career when seen again in a later match after this long.
const FRESH: Duration = Duration::from_secs(5 * 60);
const RETRY: Duration = Duration::from_secs(60);
/// Act 1 of Episode 5 introduced Ascendant and shifted the upper tiers.
const ASCENDANT_START: &str = "2022-06-22";

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Ranks {
    pub(crate) rank: Option<u8>,
    pub(crate) rr: Option<u16>,
    pub(crate) peak: Option<u8>,
}

#[derive(Default)]
struct Seasons {
    current: Option<String>,
    legacy: HashSet<String>,
}

#[derive(Default)]
struct CachedMatch {
    games: HashMap<String, Game>,
    parties: HashMap<String, String>,
}

#[derive(Default)]
struct Store {
    stats: HashMap<(String, Mode), (Stats, Instant, String)>,
    ranks: HashMap<String, (Ranks, Instant, String)>,
    matches: HashMap<String, CachedMatch>,
    seasons: Option<Arc<Seasons>>,
}

type Job = (String, Mode, String);

pub(crate) struct Careers {
    jobs: Sender<Job>,
    store: Arc<Mutex<Store>>,
}

impl Careers {
    /// Workers exit when this value and its job queue are dropped.
    pub(crate) fn new(riot: Arc<Riot>, wake: Sender<()>) -> Self {
        let (jobs, rx) = channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        let store = Arc::new(Mutex::new(Store::default()));
        for _ in 0..WORKERS {
            let (riot, store, rx, wake) = (riot.clone(), store.clone(), rx.clone(), wake.clone());
            thread::spawn(move || worker(&riot, &store, &rx, &wake));
        }
        Self { jobs, store }
    }

    /// Returns what is known now and queues a fetch if needed.
    /// Already-loaded stats stay pinned for the rest of the current match.
    pub(crate) fn get(&self, puuid: &str, mode: Mode, match_id: &str) -> (Stats, Ranks) {
        let mode = mode.career_mode();
        let mut store = self.store.lock().unwrap();
        let ranks = store.ranks.get(puuid).map(|r| r.0).unwrap_or_default();
        let key = (puuid.to_owned(), mode);
        let stale = is_stale(store.stats.get(&key), match_id);
        if stale {
            let previous = store.stats.get(&key).map(|s| s.0);
            // Keep showing the previous figures while they refresh.
            let shown = match previous {
                Some(s @ (Stats::Ready(_) | Stats::Empty)) => s,
                _ => Stats::Loading,
            };
            // The new timestamp marks the request as in flight.
            store
                .stats
                .insert(key.clone(), (shown, Instant::now(), match_id.to_owned()));
            let _ = self.jobs.send((puuid.to_owned(), mode, match_id.to_owned()));
        }
        (store.stats[&key].0, ranks)
    }

    /// Returns index pairs within `candidates` that shared a non-empty `partyId`
    /// in any recently fetched match.
    pub(crate) fn shared_party_pairs(&self, candidates: &[&str]) -> Vec<(usize, usize)> {
        let store = self.store.lock().unwrap();
        let mut pairs = Vec::new();
        for i in 0..candidates.len() {
            for j in (i + 1)..candidates.len() {
                let linked = store.matches.values().any(|m| {
                    matches!(
                        (m.parties.get(candidates[i]), m.parties.get(candidates[j])),
                        (Some(a), Some(b)) if a == b
                    )
                });
                if linked {
                    pairs.push((i, j));
                }
            }
        }
        pairs
    }
}

fn is_stale(entry: Option<&(Stats, Instant, String)>, match_id: &str) -> bool {
    match entry {
        None => true,
        Some((Stats::Loading, _, _)) => false,
        Some((Stats::Unavailable, at, _)) => at.elapsed() > RETRY,
        Some((_, at, last_match)) => last_match != match_id && at.elapsed() > FRESH,
    }
}

fn worker(riot: &Riot, store: &Mutex<Store>, rx: &Mutex<Receiver<Job>>, wake: &Sender<()>) {
    loop {
        let Ok((puuid, mode, match_id)) = rx.lock().unwrap().recv() else {
            return;
        };
        let need_ranks = store
            .lock()
            .unwrap()
            .ranks
            .get(&puuid)
            .is_none_or(|r| r.2 != match_id && r.1.elapsed() > FRESH);
        if need_ranks {
            let ranks = retry(|| ranks(riot, store, &puuid)).unwrap_or_default();
            store
                .lock()
                .unwrap()
                .ranks
                .insert(puuid.clone(), (ranks, Instant::now(), match_id.clone()));
            if wake.send(()).is_err() {
                return;
            }
        }
        let stats = match retry(|| history(riot, store, &puuid, mode)) {
            Ok(games) => summarize(&games).map_or(Stats::Empty, Stats::Ready),
            Err(_) => Stats::Unavailable,
        };
        store
            .lock()
            .unwrap()
            .stats
            .insert((puuid, mode), (stats, Instant::now(), match_id));
        if wake.send(()).is_err() {
            return;
        }
    }
}

fn retry<T>(mut f: impl FnMut() -> Result<T>) -> Result<T> {
    for _ in 0..2 {
        match f() {
            Err(Error::RateLimited(wait)) => thread::sleep(wait.min(Duration::from_secs(30))),
            other => return other,
        }
    }
    f()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct History {
    #[serde(default)]
    history: Vec<HistoryEntry>,
}

#[derive(Deserialize)]
struct HistoryEntry {
    #[serde(rename = "MatchID")]
    match_id: String,
}

fn history(riot: &Riot, store: &Mutex<Store>, puuid: &str, mode: Mode) -> Result<Vec<Game>> {
    let list: History = riot.pd(&format!(
        "/match-history/v1/history/{puuid}?startIndex=0&endIndex={HISTORY_LIMIT}&queue={}",
        mode.queue()
    ))?;
    let mut games = Vec::new();
    for entry in list.history.iter().take(HISTORY_LIMIT) {
        let cached = store
            .lock()
            .unwrap()
            .matches
            .get(&entry.match_id)
            .map(|m| m.games.get(puuid).copied());
        let game = match cached {
            Some(game) => game,
            None => {
                let parsed = match riot.pd(&format!("/match-details/v1/matches/{}", entry.match_id)) {
                    Ok(details) => parse_details(details),
                    // Removed or unavailable matches are skipped.
                    Err(Error::NotFound) => CachedMatch::default(),
                    Err(e) => return Err(e),
                };
                let game = parsed.games.get(puuid).copied();
                let mut store = store.lock().unwrap();
                if store.matches.len() > 2000 {
                    store.matches.clear();
                }
                store.matches.insert(entry.match_id.clone(), parsed);
                game
            }
        };
        games.extend(game);
    }
    Ok(games)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    #[serde(default)]
    players: Vec<DetailPlayer>,
    teams: Option<Vec<DetailTeam>>,
    round_results: Option<Vec<DetailRound>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetailPlayer {
    subject: String,
    #[serde(default)]
    team_id: String,
    #[serde(default)]
    party_id: String,
    stats: Option<DetailStats>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct DetailStats {
    score: u32,
    rounds_played: u32,
    kills: u32,
    deaths: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetailTeam {
    team_id: String,
    #[serde(default)]
    won: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetailRound {
    player_stats: Option<Vec<DetailRoundPlayer>>,
}

#[derive(Deserialize)]
struct DetailRoundPlayer {
    subject: String,
    damage: Option<Vec<DetailDamage>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DetailDamage {
    legshots: u32,
    bodyshots: u32,
    headshots: u32,
}

fn parse_details(d: Details) -> CachedMatch {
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
    let mut games: HashMap<String, Game> = d
        .players
        .iter()
        .filter_map(|p| {
            let s = p.stats.as_ref()?;
            Some((
                p.subject.clone(),
                Game {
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
    CachedMatch { games, parties }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Content {
    #[serde(default)]
    seasons: Vec<Season>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Season {
    #[serde(rename = "ID")]
    id: String,
    #[serde(default, rename = "Type")]
    kind: String,
    #[serde(default)]
    start_time: String,
    #[serde(default)]
    is_active: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Mmr {
    queue_skills: Option<HashMap<String, QueueSkill>>,
    latest_competitive_update: Option<LatestUpdate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QueueSkill {
    #[serde(rename = "SeasonalInfoBySeasonID")]
    seasonal_info_by_season_id: Option<HashMap<String, SeasonInfo>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SeasonInfo {
    #[serde(default)]
    competitive_tier: u32,
    #[serde(default)]
    ranked_rating: u32,
    #[serde(default)]
    number_of_games: u32,
    wins_by_tier: Option<HashMap<String, u32>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LatestUpdate {
    #[serde(default, rename = "SeasonID")]
    season_id: String,
    #[serde(default)]
    tier_after_update: u32,
    #[serde(default)]
    ranked_rating_after_update: u32,
}

fn seasons(riot: &Riot, store: &Mutex<Store>) -> Arc<Seasons> {
    if let Some(s) = store.lock().unwrap().seasons.clone() {
        return s;
    }
    let Ok(content) = riot.shared::<Content>("/content-service/v3/content") else {
        return Arc::default();
    };
    let seasons = Arc::new(Seasons {
        current: content
            .seasons
            .iter()
            .find(|s| s.is_active && s.kind.eq_ignore_ascii_case("act"))
            .map(|s| s.id.to_ascii_lowercase()),
        legacy: content
            .seasons
            .iter()
            .filter(|s| !s.start_time.is_empty() && s.start_time.as_str() < ASCENDANT_START)
            .map(|s| s.id.to_ascii_lowercase())
            .collect(),
    });
    store.lock().unwrap().seasons = Some(seasons.clone());
    seasons
}

fn ranks(riot: &Riot, store: &Mutex<Store>, puuid: &str) -> Result<Ranks> {
    let mmr: Mmr = riot.pd(&format!("/mmr/v1/players/{puuid}"))?;
    Ok(rank_summary(&mmr, &seasons(riot, store)))
}

fn tier(t: u32) -> u8 {
    u8::try_from(t).unwrap_or(0)
}

fn rank_summary(mmr: &Mmr, seasons: &Seasons) -> Ranks {
    let comp = mmr
        .queue_skills
        .as_ref()
        .and_then(|q| q.get("competitive"))
        .and_then(|q| q.seasonal_info_by_season_id.as_ref());
    let mut peak = None;
    let mut rank = None;
    let mut rr = None;
    for (id, info) in comp.into_iter().flatten() {
        let id = id.to_ascii_lowercase();
        let legacy = seasons.legacy.contains(&id);
        let best = info
            .wins_by_tier
            .iter()
            .flatten()
            .filter_map(|(t, _)| t.parse::<u32>().ok())
            .chain([info.competitive_tier])
            .filter_map(|t| normalize_tier(tier(t), legacy))
            .max();
        peak = peak.max(best);
        if seasons.current.as_deref() == Some(id.as_str()) {
            let current = if info.number_of_games == 0 {
                None
            } else {
                normalize_tier(tier(info.competitive_tier), false)
            };
            rank = Some(current.unwrap_or(0));
            rr = current.map(|_| info.ranked_rating.min(u32::from(u16::MAX)) as u16);
        }
    }
    if rank.is_none()
        && let Some(latest) = &mmr.latest_competitive_update
    {
        let current = seasons.current.as_deref();
        if current.is_none() || current == Some(latest.season_id.to_ascii_lowercase().as_str()) {
            let t = normalize_tier(tier(latest.tier_after_update), false);
            rank = t;
            rr = t.map(|_| latest.ranked_rating_after_update.min(u32::from(u16::MAX)) as u16);
        } else {
            rank = Some(0);
        }
    }
    Ranks { rank, rr, peak }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_details_produce_per_player_lines_and_parties() {
        let d: Details = serde_json::from_str(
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
        let parsed = parse_details(d);
        assert_eq!(parsed.games.len(), 2);
        assert_eq!(parsed.parties.get("a").map(String::as_str), Some("p1"));
        assert_eq!(parsed.parties.get("b").map(String::as_str), Some("p2"));
        assert!(!parsed.parties.contains_key("coach"));
        let a = parsed.games["a"];
        assert!(a.won && !parsed.games["b"].won);
        assert_eq!((a.kills, a.rounds, a.headshots, a.bodyshots), (18, 20, 2, 1));
    }

    #[test]
    fn current_rank_and_normalised_peak() {
        let mmr: Mmr = serde_json::from_str(
            r#"{"QueueSkills":{"competitive":{"SeasonalInfoBySeasonID":{
                "OLD":{"CompetitiveTier":20,"RankedRating":50,"NumberOfGames":30,"WinsByTier":{"21":3,"24":1}},
                "now":{"CompetitiveTier":19,"RankedRating":64,"NumberOfGames":12,"WinsByTier":{"18":4,"19":2}},
                "mid":{"CompetitiveTier":0,"RankedRating":0,"NumberOfGames":0,"WinsByTier":null}}}},
               "LatestCompetitiveUpdate":{"SeasonID":"now","TierAfterUpdate":19,"RankedRatingAfterUpdate":64}}"#,
        )
        .unwrap();
        let seasons = Seasons {
            current: Some("now".into()),
            legacy: ["old".to_owned()].into(),
        };
        assert_eq!(
            rank_summary(&mmr, &seasons),
            Ranks {
                rank: Some(19),
                rr: Some(64),
                peak: Some(27)
            }
        );
        let fresh = Seasons {
            current: Some("next".into()),
            ..Default::default()
        };
        assert_eq!(
            rank_summary(&mmr, &fresh),
            Ranks {
                rank: Some(0),
                rr: None,
                peak: Some(24)
            }
        );
        assert_eq!(
            rank_summary(&mmr, &Seasons::default()),
            Ranks {
                rank: Some(19),
                rr: Some(64),
                peak: Some(24)
            }
        );
    }

    #[test]
    fn loaded_stats_stay_pinned_mid_match_and_refresh_in_next_match() {
        let old = Instant::now() - FRESH - Duration::from_secs(60);
        let ready = (Stats::Empty, old, "match-1".into());
        assert!(!is_stale(Some(&ready), "match-1"));
        assert!(is_stale(Some(&ready), "match-2"));

        let fresh = (Stats::Empty, Instant::now(), "match-1".into());
        assert!(!is_stale(Some(&fresh), "match-2"));

        let failed = (Stats::Unavailable, old, "match-1".into());
        assert!(is_stale(Some(&failed), "match-1"));

        let loading = (Stats::Loading, old, "match-1".into());
        assert!(!is_stale(Some(&loading), "match-2"));
    }
}
