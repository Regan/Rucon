//! Persistent disk cache for completed personal Match History scoreboards (`history.json`).
//!
//! Keeps `rucon-core` dependency-free by translating `HistoryEntry` through compact
//! wire-independent serde DTOs and persisting atomically via `write_json_atomic`.

use rucon_core::{HistoryEntry, Mode, Outcome, RankTier, RiotId, ScoreboardPlayer};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, cmp::Reverse, collections::HashMap, path::PathBuf};

#[derive(Serialize, Deserialize)]
struct DiskPlayer<'a> {
    id: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_level: Option<u32>,
    agent: Cow<'a, str>,
    local: bool,
    ally: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    party: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rank: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rr: Option<u16>,
    k: u16,
    d: u16,
    a: u16,
    acs: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hs: Option<u8>,
    adr: u16,
}

impl<'a> From<&'a ScoreboardPlayer> for DiskPlayer<'a> {
    fn from(p: &'a ScoreboardPlayer) -> Self {
        Self {
            id: Cow::Borrowed(&p.puuid),
            name: p.riot_id.as_ref().map(ToString::to_string),
            account_level: p.account_level,
            agent: Cow::Borrowed(&p.agent),
            local: p.local,
            ally: p.teammate,
            party: p.party,
            rank: p.rank.map(RankTier::as_u8),
            rr: p.rr,
            k: p.kills,
            d: p.deaths,
            a: p.assists,
            acs: p.acs,
            hs: p.hs,
            adr: p.adr,
        }
    }
}

impl From<DiskPlayer<'_>> for ScoreboardPlayer {
    fn from(p: DiskPlayer<'_>) -> Self {
        Self {
            puuid: p.id.into_owned(),
            riot_id: p.name.as_deref().and_then(RiotId::parse),
            account_level: p.account_level,
            agent: p.agent.into_owned(),
            local: p.local,
            teammate: p.ally,
            party: p.party,
            rank: p.rank.and_then(RankTier::from_tier),
            rr: p.rr,
            kills: p.k,
            deaths: p.d,
            assists: p.a,
            acs: p.acs,
            hs: p.hs,
            adr: p.adr,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct DiskEntry<'a> {
    id: Cow<'a, str>,
    map: Cow<'a, str>,
    mode: u8,
    started_ms: u64,
    outcome: u8,
    score: [u16; 2],
    local_agent: Cow<'a, str>,
    local_kda: [u16; 3],
    local_acs: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_hs: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_rank: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_rr: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_rr_change: Option<i32>,
    players: Vec<DiskPlayer<'a>>,
}

const fn encode_mode(m: Mode) -> u8 {
    match m {
        Mode::Unknown => 0,
        Mode::Custom => 1,
        Mode::Competitive => 2,
        Mode::Unrated => 3,
        Mode::Swiftplay => 4,
        Mode::SpikeRush => 5,
        Mode::Deathmatch => 6,
        Mode::TeamDeathmatch => 7,
        Mode::Escalation => 8,
        Mode::Replication => 9,
        Mode::Premier => 10,
    }
}

const fn decode_mode(v: u8) -> Mode {
    match v {
        1 => Mode::Custom,
        2 => Mode::Competitive,
        3 => Mode::Unrated,
        4 => Mode::Swiftplay,
        5 => Mode::SpikeRush,
        6 => Mode::Deathmatch,
        7 => Mode::TeamDeathmatch,
        8 => Mode::Escalation,
        9 => Mode::Replication,
        10 => Mode::Premier,
        _ => Mode::Unknown,
    }
}

const fn encode_outcome(o: Outcome) -> u8 {
    match o {
        Outcome::Draw => 0,
        Outcome::Win => 1,
        Outcome::Loss => 2,
    }
}

const fn decode_outcome(v: u8) -> Outcome {
    match v {
        1 => Outcome::Win,
        2 => Outcome::Loss,
        _ => Outcome::Draw,
    }
}

impl<'a> From<&'a HistoryEntry> for DiskEntry<'a> {
    fn from(e: &'a HistoryEntry) -> Self {
        Self {
            id: Cow::Borrowed(&e.match_id),
            map: Cow::Borrowed(&e.map),
            mode: encode_mode(e.mode),
            started_ms: e.started_ms,
            outcome: encode_outcome(e.outcome),
            score: e.score,
            local_agent: Cow::Borrowed(&e.local_agent),
            local_kda: e.local_kda,
            local_acs: e.local_acs,
            local_hs: e.local_hs,
            local_rank: e.local_rank.map(RankTier::as_u8),
            local_rr: e.local_rr,
            local_rr_change: e.local_rr_change,
            players: e.players.iter().map(DiskPlayer::from).collect(),
        }
    }
}

impl From<DiskEntry<'_>> for HistoryEntry {
    fn from(e: DiskEntry<'_>) -> Self {
        Self {
            match_id: e.id.into_owned(),
            map: e.map.into_owned(),
            mode: decode_mode(e.mode),
            started_ms: e.started_ms,
            outcome: decode_outcome(e.outcome),
            score: e.score,
            local_agent: e.local_agent.into_owned(),
            local_kda: e.local_kda,
            local_acs: e.local_acs,
            local_hs: e.local_hs,
            local_rank: e.local_rank.and_then(RankTier::from_tier),
            local_rr: e.local_rr,
            local_rr_change: e.local_rr_change,
            players: e.players.into_iter().map(ScoreboardPlayer::from).collect(),
        }
    }
}

/// Persists personal match history entries keyed by `match_id`, retaining the newest `max_entries`.
#[derive(Clone)]
pub(crate) struct HistoryCacheStorage {
    path: PathBuf,
    legacy_path: Option<PathBuf>,
    max_entries: usize,
}

impl HistoryCacheStorage {
    #[cfg(test)]
    pub(crate) fn new(path: PathBuf, max_entries: usize) -> Self {
        Self {
            path,
            legacy_path: None,
            max_entries,
        }
    }

    pub(crate) fn with_fallback(path: PathBuf, legacy_path: PathBuf, max_entries: usize) -> Self {
        let legacy_path = (legacy_path != path).then_some(legacy_path);
        Self {
            path,
            legacy_path,
            max_entries,
        }
    }

    pub(crate) fn load(&self) -> HashMap<String, HistoryEntry> {
        let entries: Vec<DiskEntry> = super::read_cache(&self.path)
            .or_else(|| {
                self.legacy_path
                    .as_deref()
                    .and_then(super::read_cache::<Vec<DiskEntry>>)
            })
            .unwrap_or_default();
        entries
            .into_iter()
            .take(self.max_entries)
            .map(HistoryEntry::from)
            .map(|e| (e.match_id.clone(), e))
            .collect()
    }

    pub(crate) fn save(&self, entries: &HashMap<String, std::sync::Arc<HistoryEntry>>) {
        let mut sorted: Vec<&HistoryEntry> = entries.values().map(AsRef::as_ref).collect();
        sorted.sort_by_key(|e| Reverse(e.started_ms));
        let disk: Vec<DiskEntry> = sorted
            .into_iter()
            .take(self.max_entries)
            .map(DiskEntry::from)
            .collect();
        super::write_json_atomic(&self.path, &disk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_scoreboards_load_without_an_account_level() {
        let stored: DiskPlayer = serde_json::from_str(
            r#"{
            "id":"player","agent":"Jett","local":true,"ally":true,
            "k":21,"d":12,"a":4,"acs":265,"adr":170
        }"#,
        )
        .unwrap();
        assert_eq!(ScoreboardPlayer::from(stored).account_level, None);
    }

    #[test]
    fn history_from_before_rr_changes_loads_without_inventing_a_delta() {
        let stored: DiskEntry = serde_json::from_str(
            r#"{"id":"m","map":"Bind","mode":2,"started_ms":10,"outcome":1,"score":[13,8],
                "local_agent":"Sage","local_kda":[12,15,8],"local_acs":162,"local_rr":55,"players":[]}"#,
        )
        .unwrap();
        let entry = HistoryEntry::from(stored);
        assert_eq!(entry.local_rr, Some(55));
        assert_eq!(entry.local_rr_change, None);
    }

    #[test]
    fn round_trips_match_history_entries_and_enforces_recency_cap() {
        let path = std::env::temp_dir().join(format!(
            "rucon_history_cache_test_{}.json",
            std::process::id()
        ));
        let storage = HistoryCacheStorage::new(path.clone(), 2);

        let mk = |id: &str, started_ms: u64| HistoryEntry {
            match_id: id.into(),
            map: "Ascent".into(),
            mode: Mode::Competitive,
            started_ms,
            outcome: Outcome::Win,
            score: [13, 8],
            local_agent: "Jett".into(),
            local_kda: [21, 12, 4],
            local_acs: 265,
            local_hs: Some(31),
            local_rank: RankTier::from_tier(19),
            local_rr: Some(55),
            local_rr_change: Some(17),
            players: vec![ScoreboardPlayer {
                puuid: "me".into(),
                riot_id: RiotId::parse("Ace#001"),
                account_level: Some(357),
                agent: "Jett".into(),
                local: true,
                teammate: true,
                party: Some(0),
                rank: RankTier::from_tier(19),
                rr: Some(55),
                kills: 21,
                deaths: 12,
                assists: 4,
                acs: 265,
                hs: Some(31),
                adr: 170,
            }],
        };

        let mut map = HashMap::new();
        map.insert("old".into(), mk("old", 100).into());
        map.insert("mid".into(), mk("mid", 200).into());
        map.insert("new".into(), mk("new", 300).into());
        storage.save(&map);

        let reloaded = storage.load();
        let _ = std::fs::remove_file(&path);
        assert_eq!(reloaded.len(), 2);
        assert!(!reloaded.contains_key("old"));
        assert_eq!(reloaded.get("new"), map.get("new").map(AsRef::as_ref));
        assert_eq!(reloaded.get("mid"), map.get("mid").map(AsRef::as_ref));
    }
}
