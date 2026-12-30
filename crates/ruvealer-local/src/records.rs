//! Wire format for the optional local JSON records. Aliases and defaults stay
//! here so input compatibility does not leak into the match model.

use ruvealer_core::{Career, Game, Mode, Player, Profile, Profiles, Snapshot};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use std::{collections::HashMap, fs::File, io::Read, path::Path};

const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024;
const MAX_PROFILE_BYTES: u64 = 1024 * 1024;

pub(super) fn read_snapshot(path: &Path) -> Option<Snapshot> {
    let raw: SnapshotRecord = read_json(path, MAX_SNAPSHOT_BYTES)?;
    Some(Snapshot {
        mode: raw.mode,
        live: raw.live,
        score: raw.score,
        players: raw.players.into_iter().map(|p| p.0).collect(),
    })
}

pub(super) fn read_profiles(path: &Path) -> Option<Profiles> {
    let raw: HashMap<String, ProfileRecord> = read_json(path, MAX_PROFILE_BYTES)?;
    Some(Profiles::from_records(
        raw.into_iter().map(|(name, record)| (name, record.into())),
    ))
}

fn read_json<T: DeserializeOwned>(path: &Path, limit: u64) -> Option<T> {
    let file = File::open(path).ok()?;
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > limit {
        return None;
    }
    serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data)).ok()
}

fn mode<'de, D: Deserializer<'de>>(d: D) -> Result<Mode, D::Error> {
    let name = Option::<String>::deserialize(d)?.unwrap_or_default();
    Ok(
        match name
            .to_ascii_lowercase()
            .replace([' ', '-', '_'], "")
            .as_str()
        {
            "competitive" | "ranked" | "comp" => Mode::Competitive,
            "swiftplay" | "swift" => Mode::Swiftplay,
            "unrated" => Mode::Unrated,
            "spikerush" => Mode::SpikeRush,
            "teamdeathmatch" | "teamdm" | "tdm" | "hurm" => Mode::TeamDeathmatch,
            "deathmatch" => Mode::Deathmatch,
            "premier" => Mode::Premier,
            _ => Mode::Unknown,
        },
    )
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SnapshotRecord {
    #[serde(alias = "queueId", alias = "queue", deserialize_with = "mode")]
    mode: Mode,
    live: bool,
    score: Option<[u16; 2]>,
    players: Vec<PlayerRecord>,
}

#[derive(Deserialize)]
struct PlayerRecord(#[serde(with = "PlayerFields")] Player);

#[derive(Deserialize, Default)]
#[serde(remote = "Player", default)]
struct PlayerFields {
    name: String,
    agent: String,
    local: bool,
    teammate: bool,
    locked: bool,
    rank: Option<u8>,
    kda: Option<[u16; 3]>,
    // Only the separate, opted-in profile records can supply career statistics.
    #[serde(skip)]
    career: Vec<Career>,
}

#[derive(Deserialize)]
struct GameRecord(#[serde(with = "GameFields")] Game);

#[derive(Deserialize)]
#[serde(remote = "Game")]
struct GameFields {
    #[serde(default, alias = "queueId", alias = "queue", deserialize_with = "mode")]
    mode: Mode,
    #[serde(default, alias = "gameStartMillis", alias = "started_at")]
    timestamp: u64,
    won: bool,
    kills: u16,
    deaths: u16,
    rounds: u16,
    score: u32,
    headshots: u16,
    bodyshots: u16,
    legshots: u16,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ProfileRecord {
    History {
        opted_in: bool,
        rank: Option<u8>,
        peak: Option<u8>,
        matches: Vec<GameRecord>,
    },
    Summary {
        opted_in: bool,
        rank: Option<u8>,
        peak: Option<u8>,
        kd: f32,
        win: u8,
        acs: u16,
        hs: u8,
        games: u16,
    },
}

impl From<ProfileRecord> for Profile {
    fn from(raw: ProfileRecord) -> Self {
        match raw {
            ProfileRecord::History {
                opted_in,
                rank,
                peak,
                matches,
            } => Self::History {
                opted_in,
                rank,
                peak,
                matches: matches.into_iter().map(|m| m.0).collect(),
            },
            ProfileRecord::Summary {
                opted_in,
                rank,
                peak,
                kd,
                win,
                acs,
                hs,
                games,
            } => Self::Summary {
                opted_in,
                career: Career {
                    mode: Mode::Legacy,
                    rank,
                    peak,
                    kd,
                    win,
                    acs,
                    hs,
                    games,
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_existing_queue_and_timestamp_aliases() {
        let entry: GameRecord = serde_json::from_str(
            r#"{
            "queueId":"ranked","gameStartMillis":42,"won":true,
            "kills":1,"deaths":2,"rounds":1,"score":3,
            "headshots":1,"bodyshots":2,"legshots":0
        }"#,
        )
        .unwrap();
        assert_eq!(entry.0.mode, Mode::Competitive);
        assert_eq!(entry.0.timestamp, 42);
        for (input, expected) in [
            (r#"{"queue":"team_dm"}"#, Mode::TeamDeathmatch),
            (r#"{"mode":"swift-play"}"#, Mode::Swiftplay),
            (r#"{"queueId":"new-queue"}"#, Mode::Unknown),
            (r#"{"mode":null}"#, Mode::Unknown),
            ("{}", Mode::Unknown),
        ] {
            let raw: SnapshotRecord = serde_json::from_str(input).unwrap();
            assert_eq!(raw.mode, expected);
        }
    }

    #[test]
    fn snapshots_cannot_inject_career_data() {
        let player: PlayerRecord =
            serde_json::from_str(r##"{"name":"Ace#123","career":[{}]}"##).unwrap();
        assert!(player.0.career.is_empty());
    }
}
