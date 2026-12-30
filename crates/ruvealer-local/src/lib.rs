//! Incremental file-based implementation of the match source.

mod cache;
mod game_log;
mod records;

use cache::Cache;
use game_log::GameLog;
use ruvealer_core::{MatchSource, MatchState, Phase, Profiles, Snapshot, SourceStatus, Update};
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

const SNAPSHOT_TTL: Duration = Duration::from_secs(16);

pub struct LocalMatchSource {
    log_path: PathBuf,
    log: GameLog,
    snapshot: Cache<Snapshot>,
    profiles: Cache<Profiles>,
    initialized: bool,
}

impl LocalMatchSource {
    pub fn local() -> Self {
        Self::at(env::var_os("LOCALAPPDATA").unwrap_or_default())
    }

    /// The root is injectable so tests never read the user's live files.
    pub fn at(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            log_path: root.join("VALORANT/Saved/Logs/ShooterGame.log"),
            log: GameLog::default(),
            snapshot: Cache::new(root.join("Ruvealer-match.json")),
            profiles: Cache::new(root.join("Ruvealer-profiles.json")),
            initialized: false,
        }
    }
}

impl MatchSource for LocalMatchSource {
    fn poll(&mut self) -> Option<Update> {
        let log_changed = self.log.refresh(&self.log_path);
        let snapshot_changed = self
            .snapshot
            .refresh(Some(SNAPSHOT_TTL), records::read_snapshot);
        let log = self.log.state();
        let snapshot = self.snapshot.value();
        let state = MatchState::resolve(log, snapshot);
        let profiles_changed =
            state.phase != Phase::Waiting && self.profiles.refresh(None, records::read_profiles);
        if self.initialized && !log_changed && !snapshot_changed && !profiles_changed {
            return None;
        }
        self.initialized = true;
        let empty = Profiles::default();
        Some(Update {
            game: state.into_match(snapshot, self.profiles.value().unwrap_or(&empty)),
            status: SourceStatus {
                log_found: log.is_some(),
                has_snapshot: snapshot.is_some(),
                bad_profiles: self.profiles.invalid(),
            },
        })
    }
}
