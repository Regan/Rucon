//! Background workers that turn Riot match history into career statistics.
//!
//! Work is prioritised in stages so the roster fills quickly without tripping
//! Riot's strict rate limit on `/match-details`:
//! 1. Ranks & RR (`/mmr/v1/players`) for all players.
//! 2. Match ID lists (`/match-history/v1/history`) for all players.
//! 3. Match details (`/match-details/v1/matches`), round-robin one match per
//!    player per pass, cached on disk and shared across players.

use crate::client::{Error, Result, Riot};
use ruvealer_core::{Game, HISTORY_LIMIT, Mode, Stats, normalize_tier, summarize};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env, fs,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

const WORKERS: usize = 2;
/// Re-check a player's career when seen again in a later match after this long.
const FRESH: Duration = Duration::from_secs(5 * 60);
const RETRY: Duration = Duration::from_secs(60);
const LOADING_TIMEOUT: Duration = Duration::from_secs(90);
const MATCH_PACE: Duration = Duration::from_millis(60);
const MAX_CACHED_MATCHES: usize = 500;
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

#[derive(Default, Clone)]
struct CachedMatch {
    games: HashMap<String, Game>,
    parties: HashMap<String, String>,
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

fn match_cache_path() -> PathBuf {
    PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Ruvealer/matches.json")
}

fn load_match_cache() -> HashMap<String, CachedMatch> {
    let Ok(raw) = fs::read(match_cache_path()) else {
        return HashMap::new();
    };
    let Ok(disk) = serde_json::from_slice::<HashMap<String, DiskMatch>>(&raw) else {
        return HashMap::new();
    };
    disk.into_iter()
        .take(MAX_CACHED_MATCHES)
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
                                Game {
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

fn save_match_cache(matches: &HashMap<String, CachedMatch>) {
    let disk: HashMap<&str, DiskMatch> = matches
        .iter()
        .take(MAX_CACHED_MATCHES)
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
        let path = match_cache_path();
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(path, json);
    }
}

struct Store {
    stats: HashMap<(String, Mode), (Stats, Instant, String)>,
    ranks: HashMap<String, (Ranks, Instant, String)>,
    rank_pending: HashSet<String>,
    /// Match IDs ordered newest-first for a player and queue.
    player_matches: HashMap<(String, Mode), Vec<String>>,
    matches: HashMap<String, CachedMatch>,
    seasons: Option<Arc<Seasons>>,
    /// Timestamp until which optional (pass > 0) detail fetches back off after a 429.
    detail_backoff: Option<Instant>,
    unsaved_matches: usize,
}

impl Store {
    fn new() -> Self {
        Self {
            stats: HashMap::new(),
            ranks: HashMap::new(),
            rank_pending: HashSet::new(),
            player_matches: HashMap::new(),
            matches: load_match_cache(),
            seasons: None,
            detail_backoff: None,
            unsaved_matches: 0,
        }
    }

    fn summarize_player(&self, puuid: &str, mode: Mode) -> Option<ruvealer_core::Career> {
        let ids = self.player_matches.get(&(puuid.to_owned(), mode))?;
        let games: Vec<Game> = ids
            .iter()
            .filter_map(|id| self.matches.get(id)?.games.get(puuid).copied())
            .collect();
        summarize(&games)
    }
}

struct DetailJob {
    puuid: String,
    mode: Mode,
    match_id: String,
    detail_id: String,
    pass: usize,
    is_last: bool,
}

enum Job {
    Rank(String, String),
    History(String, Mode, String),
    Detail(DetailJob),
}

struct Queue {
    ranks: VecDeque<(String, String)>,
    history: VecDeque<(String, Mode, String)>,
    details: [VecDeque<DetailJob>; HISTORY_LIMIT],
    closed: bool,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            ranks: VecDeque::new(),
            history: VecDeque::new(),
            details: std::array::from_fn(|_| VecDeque::new()),
            closed: false,
        }
    }
}

struct SharedQueue {
    state: Mutex<Queue>,
    ready: Condvar,
}

impl SharedQueue {
    fn push_rank(&self, puuid: String, match_id: String) {
        let mut q = self.state.lock().unwrap();
        q.ranks.push_back((puuid, match_id));
        self.ready.notify_one();
    }

    fn push_history(&self, puuid: String, mode: Mode, match_id: String) {
        let mut q = self.state.lock().unwrap();
        q.history.push_back((puuid, mode, match_id));
        self.ready.notify_one();
    }

    fn push_detail(&self, job: DetailJob) {
        let pass = job.pass.min(HISTORY_LIMIT - 1);
        let mut q = self.state.lock().unwrap();
        q.details[pass].push_back(job);
        self.ready.notify_one();
    }

    /// Priority order: all ranks -> all match lists -> pass 0 details -> pass 1..N details.
    fn pop(&self) -> Option<Job> {
        let mut q = self.state.lock().unwrap();
        loop {
            if let Some((puuid, match_id)) = q.ranks.pop_front() {
                return Some(Job::Rank(puuid, match_id));
            }
            if let Some((puuid, mode, match_id)) = q.history.pop_front() {
                return Some(Job::History(puuid, mode, match_id));
            }
            for bucket in &mut q.details {
                if let Some(job) = bucket.pop_front() {
                    return Some(Job::Detail(job));
                }
            }
            if q.closed {
                return None;
            }
            q = self.ready.wait(q).unwrap();
        }
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.ready.notify_all();
    }
}

pub(crate) struct Careers {
    queue: Arc<SharedQueue>,
    store: Arc<Mutex<Store>>,
}

impl Drop for Careers {
    fn drop(&mut self) {
        self.queue.close();
        let store = self.store.lock().unwrap();
        if store.unsaved_matches > 0 {
            save_match_cache(&store.matches);
        }
    }
}

impl Careers {
    /// Workers exit when this value is dropped.
    pub(crate) fn new(riot: Arc<Riot>, wake: Sender<()>) -> Self {
        let queue = Arc::new(SharedQueue {
            state: Mutex::new(Queue::default()),
            ready: Condvar::new(),
        });
        let store = Arc::new(Mutex::new(Store::new()));
        let detail_lock = Arc::new(Mutex::new(()));
        for _ in 0..WORKERS {
            let (riot, store, queue, detail_lock, wake) = (
                riot.clone(),
                store.clone(),
                queue.clone(),
                detail_lock.clone(),
                wake.clone(),
            );
            thread::spawn(move || worker(&riot, &store, &queue, &detail_lock, &wake));
        }
        Self { queue, store }
    }

    /// Returns what is known now and queues rank + career fetches if needed.
    /// Already-loaded stats stay pinned for the rest of the current match.
    pub(crate) fn get(&self, puuid: &str, mode: Mode, match_id: &str) -> (Stats, Ranks) {
        let mode = mode.career_mode();
        let mut store = self.store.lock().unwrap();
        let need_rank = !store.rank_pending.contains(puuid)
            && store
                .ranks
                .get(puuid)
                .is_none_or(|r| r.2 != match_id && r.1.elapsed() > FRESH);
        if need_rank {
            store.rank_pending.insert(puuid.to_owned());
            self.queue.push_rank(puuid.to_owned(), match_id.to_owned());
        }
        let ranks = store.ranks.get(puuid).map(|r| r.0).unwrap_or_default();
        let key = (puuid.to_owned(), mode);
        let stale = is_stale(store.stats.get(&key), match_id);
        if stale {
            let previous = store.stats.get(&key).map(|s| s.0);
            let shown = match previous {
                Some(s @ (Stats::Ready(_) | Stats::Empty)) => s,
                _ => Stats::Loading,
            };
            store
                .stats
                .insert(key.clone(), (shown, Instant::now(), match_id.to_owned()));
            self.queue
                .push_history(puuid.to_owned(), mode, match_id.to_owned());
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
        Some((Stats::Loading, at, _)) => at.elapsed() > LOADING_TIMEOUT,
        Some((Stats::Unavailable, at, _)) => at.elapsed() > RETRY,
        Some((_, at, last_match)) => last_match != match_id && at.elapsed() > FRESH,
    }
}

fn worker(
    riot: &Riot,
    store: &Mutex<Store>,
    queue: &SharedQueue,
    detail_lock: &Mutex<()>,
    wake: &Sender<()>,
) {
    while let Some(job) = queue.pop() {
        match job {
            Job::Rank(puuid, match_id) => {
                let result = retry(2, || ranks(riot, store, &puuid));
                let mut guard = store.lock().unwrap();
                guard.rank_pending.remove(&puuid);
                if let Ok(ranks) = result {
                    guard
                        .ranks
                        .insert(puuid, (ranks, Instant::now(), match_id));
                }
            }
            Job::History(puuid, mode, match_id) => {
                handle_history(riot, store, queue, puuid, mode, match_id);
            }
            Job::Detail(job) => {
                handle_detail(riot, store, detail_lock, job);
            }
        }
        if wake.send(()).is_err() {
            return;
        }
    }
}

fn handle_history(
    riot: &Riot,
    store: &Mutex<Store>,
    queue: &SharedQueue,
    puuid: String,
    mode: Mode,
    match_id: String,
) {
    let list = retry(2, || {
        riot.pd::<History>(&format!(
            "/match-history/v1/history/{puuid}?startIndex=0&endIndex={HISTORY_LIMIT}&queue={}",
            mode.queue()
        ))
    });
    let ids: Vec<String> = match list {
        Ok(list) => list
            .history
            .into_iter()
            .take(HISTORY_LIMIT)
            .map(|e| e.match_id)
            .collect(),
        Err(_) => {
            store.lock().unwrap().stats.insert(
                (puuid, mode),
                (Stats::Unavailable, Instant::now(), match_id),
            );
            return;
        }
    };
    if ids.is_empty() {
        store
            .lock()
            .unwrap()
            .stats
            .insert((puuid, mode), (Stats::Empty, Instant::now(), match_id));
        return;
    }

    let missing: Vec<(usize, String)> = {
        let mut guard = store.lock().unwrap();
        guard
            .player_matches
            .insert((puuid.clone(), mode), ids.clone());
        let missing: Vec<_> = ids
            .iter()
            .enumerate()
            .filter(|(_, id)| !guard.matches.contains_key(*id))
            .map(|(pass, id)| (pass, id.clone()))
            .collect();
        if let Some(career) = guard.summarize_player(&puuid, mode) {
            guard.stats.insert(
                (puuid.clone(), mode),
                (Stats::Ready(career), Instant::now(), match_id.clone()),
            );
        } else if missing.is_empty() {
            guard.stats.insert(
                (puuid.clone(), mode),
                (Stats::Empty, Instant::now(), match_id.clone()),
            );
        }
        missing
    };

    let last_idx = missing.len().saturating_sub(1);
    for (idx, (pass, detail_id)) in missing.into_iter().enumerate() {
        queue.push_detail(DetailJob {
            puuid: puuid.clone(),
            mode,
            match_id: match_id.clone(),
            detail_id,
            pass,
            is_last: idx == last_idx,
        });
    }
}

fn handle_detail(riot: &Riot, store: &Mutex<Store>, detail_lock: &Mutex<()>, job: DetailJob) {
    // Serialize match-details downloads so duplicate match IDs are only fetched once
    // and we don't burst Riot's strict per-minute match-details rate limit.
    let _serial = detail_lock.lock().unwrap();

    let already_cached = store.lock().unwrap().matches.contains_key(&job.detail_id);
    if !already_cached {
        // If Riot recently rate-limited us and this player already has stats, skip extra passes.
        let (has_stats, in_backoff) = {
            let guard = store.lock().unwrap();
            let has_stats = matches!(
                guard.stats.get(&(job.puuid.clone(), job.mode)),
                Some((Stats::Ready(_), _, _))
            );
            let in_backoff = guard
                .detail_backoff
                .is_some_and(|until| Instant::now() < until);
            (has_stats, in_backoff)
        };
        if in_backoff {
            if !has_stats && job.is_last {
                store.lock().unwrap().stats.insert(
                    (job.puuid, job.mode),
                    (Stats::Unavailable, Instant::now(), job.match_id),
                );
            }
            return;
        }

        thread::sleep(MATCH_PACE);
        let retries = if has_stats { 0 } else { 1 };
        match retry(retries, || {
            riot.pd::<Details>(&format!("/match-details/v1/matches/{}", job.detail_id))
        }) {
            Ok(details) => {
                let parsed = parse_details(details);
                let mut guard = store.lock().unwrap();
                if guard.matches.len() >= MAX_CACHED_MATCHES {
                    guard.matches.clear();
                }
                guard.matches.insert(job.detail_id.clone(), parsed);
                guard.unsaved_matches += 1;
                if guard.unsaved_matches >= 5 {
                    save_match_cache(&guard.matches);
                    guard.unsaved_matches = 0;
                }
            }
            Err(Error::NotFound) => {
                store
                    .lock()
                    .unwrap()
                    .matches
                    .insert(job.detail_id.clone(), CachedMatch::default());
            }
            Err(Error::RateLimited(wait)) => {
                let mut guard = store.lock().unwrap();
                guard.detail_backoff =
                    Some(Instant::now() + wait.max(Duration::from_secs(15)));
                if !has_stats && job.is_last {
                    guard.stats.insert(
                        (job.puuid, job.mode),
                        (Stats::Unavailable, Instant::now(), job.match_id),
                    );
                }
                return;
            }
            Err(_) => {
                if !has_stats && job.is_last {
                    store.lock().unwrap().stats.insert(
                        (job.puuid, job.mode),
                        (Stats::Unavailable, Instant::now(), job.match_id),
                    );
                }
                return;
            }
        }
    }

    let mut guard = store.lock().unwrap();
    if let Some(career) = guard.summarize_player(&job.puuid, job.mode) {
        guard.stats.insert(
            (job.puuid, job.mode),
            (Stats::Ready(career), Instant::now(), job.match_id),
        );
    } else if job.is_last {
        guard.stats.insert(
            (job.puuid, job.mode),
            (Stats::Empty, Instant::now(), job.match_id),
        );
    }
}

fn retry<T>(max_retries: usize, mut f: impl FnMut() -> Result<T>) -> Result<T> {
    for attempt in 0..max_retries {
        match f() {
            Err(Error::RateLimited(wait)) => {
                let backoff = wait
                    .max(Duration::from_secs(2u64 << attempt))
                    .min(Duration::from_secs(8));
                thread::sleep(backoff);
            }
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

        let loading_fresh = (Stats::Loading, Instant::now(), "match-1".into());
        assert!(!is_stale(Some(&loading_fresh), "match-2"));

        let loading_stuck = (Stats::Loading, old, "match-1".into());
        assert!(is_stale(Some(&loading_stuck), "match-1"));
    }
}
