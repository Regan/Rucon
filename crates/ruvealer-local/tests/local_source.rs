use ruvealer_core::{MatchSource, Mode, Phase, Tracker};
use ruvealer_local::LocalMatchSource;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tempfile::TempDir;

const SELECT: &str = "LogPlatformSessionManager: Loopstate changed from MENUS to PREGAME\n";
const LIVE: &str = "LogPlatformSessionManager: Loopstate changed from PREGAME to INGAME\n";
const SNAPSHOT: &str = r##"{"queueId":"comp","live":true,"score":[2,1],"players":[
    {"name":"A#123","teammate":true,"rank":18,"kda":[4,2,1]}, {"name":"B#789"}
]}"##;
const HISTORY: &str = r##"{"A#123":{"opted_in":true,"matches":[
    {"queue":"comp","won":true,"kills":10,"deaths":5,"rounds":10,"score":2000,"headshots":10,"bodyshots":40,"legshots":0}
]}}"##;

struct Fixture {
    _dir: TempDir,
    log: PathBuf,
    snapshot: PathBuf,
    history: PathBuf,
    source: LocalMatchSource,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("VALORANT/Saved/Logs/ShooterGame.log");
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        Self {
            log,
            source: LocalMatchSource::at(dir.path()),
            snapshot: dir.path().join("Ruvealer-match.json"),
            history: dir.path().join("Ruvealer-profiles.json"),
            _dir: dir,
        }
    }

    fn append(&self, content: &str) {
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(&self.log)
            .unwrap();
        file.write_all(content.as_bytes()).unwrap();
    }
}

fn age_file(path: &Path, seconds: u64) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(seconds))
        .unwrap();
}

#[test]
fn incremental_log_snapshot_and_tracker_lifecycle() {
    let mut f = Fixture::new();
    let mut tracker = Tracker::default();
    f.append(SELECT.trim_end_matches("GAME\n"));
    let initial = f.source.poll().unwrap();
    assert_eq!(initial.game.phase, Phase::Waiting);
    assert!(initial.status.log_found);
    f.append("GAME\n");
    fs::write(&f.snapshot, format!("\u{feff}{SNAPSHOT}")).unwrap();
    fs::write(&f.history, HISTORY).unwrap();
    tracker.receive(f.source.poll().unwrap());
    assert_eq!(tracker.game().phase, Phase::Select);
    assert_eq!(tracker.game().players.len(), 1);
    assert_eq!(
        tracker.game().players[0]
            .career_for(Mode::Competitive)
            .unwrap()
            .kd,
        2.0
    );
    assert!(tracker.game().score.is_none());
    assert!(f.source.poll().is_none());
    f.append("unrelated log line\n");
    assert!(f.source.poll().is_none());
    f.append(LIVE);
    tracker.receive(f.source.poll().unwrap());
    assert_eq!(tracker.game().phase, Phase::Live);
    assert_eq!(tracker.game().players.len(), 2);
    assert_eq!(tracker.game().score, Some([2, 1]));
    fs::write(&f.log, "new session\n").unwrap();
    tracker.receive(f.source.poll().unwrap());
    assert_eq!(tracker.game().phase, Phase::Waiting);
    assert!(tracker.game().players.is_empty());
}

#[test]
fn malformed_or_expired_replacements_clear_the_old_roster() {
    let mut f = Fixture::new();
    fs::write(&f.snapshot, SNAPSHOT).unwrap();
    assert_eq!(f.source.poll().unwrap().game.phase, Phase::Live);
    fs::write(&f.snapshot, "{").unwrap();
    let invalid = f.source.poll().unwrap();
    assert!(!invalid.status.has_snapshot);
    assert_eq!(invalid.game.phase, Phase::Waiting);
    assert!(invalid.game.players.is_empty());
    fs::write(&f.snapshot, SNAPSHOT).unwrap();
    assert!(f.source.poll().unwrap().status.has_snapshot);
    age_file(&f.snapshot, 17);
    let expired = f.source.poll().unwrap();
    assert!(!expired.status.has_snapshot);
    assert!(expired.game.players.is_empty());
    assert!(f.source.poll().is_none());
}

#[test]
fn stale_game_log_does_not_restore_an_old_match() {
    let mut f = Fixture::new();
    f.append(LIVE);
    assert_eq!(f.source.poll().unwrap().game.phase, Phase::Live);
    age_file(&f.log, 901);
    assert_eq!(f.source.poll().unwrap().game.phase, Phase::Waiting);
    f.append("unrelated\n");
    assert!(f.source.poll().is_none());
    f.append(SELECT);
    assert_eq!(f.source.poll().unwrap().game.phase, Phase::Select);
    fs::remove_file(&f.log).unwrap();
    let missing = f.source.poll().unwrap();
    assert!(!missing.status.log_found);
    assert_eq!(missing.game.phase, Phase::Waiting);
}

#[test]
fn a_broken_profile_can_recover_and_legacy_totals_stay_separate() {
    let mut f = Fixture::new();
    fs::write(&f.snapshot, SNAPSHOT).unwrap();
    fs::write(&f.history, HISTORY).unwrap();
    assert!(!f.source.poll().unwrap().status.bad_profiles);
    fs::write(&f.history, "invalid").unwrap();
    let invalid = f.source.poll().unwrap();
    assert!(invalid.status.bad_profiles);
    assert!(invalid.game.players[0].career.is_empty());
    fs::write(
        &f.history,
        r##"{"A#123":{"opted_in":true,"kd":1.12,"win":55,"acs":201,"hs":20,"games":25}}"##,
    )
    .unwrap();
    let fixed = f.source.poll().unwrap();
    assert!(!fixed.status.bad_profiles);
    let player = &fixed.game.players[0];
    assert!(player.career_for(Mode::Competitive).is_none());
    assert_eq!(player.career_for(Mode::Legacy).unwrap().games, 25);
    fs::remove_file(&f.history).unwrap();
    assert!(f.source.poll().unwrap().game.players[0].career.is_empty());
}

#[test]
fn valid_json_larger_than_the_input_limits_is_rejected() {
    let mut f = Fixture::new();
    fs::write(&f.snapshot, format!("{SNAPSHOT}{}", " ".repeat(65536))).unwrap();
    assert!(!f.source.poll().unwrap().status.has_snapshot);
    fs::write(&f.snapshot, SNAPSHOT).unwrap();
    fs::write(&f.history, format!("{HISTORY}{}", " ".repeat(1024 * 1024))).unwrap();
    let update = f.source.poll().unwrap();
    assert!(update.status.bad_profiles);
    assert!(update.game.players[0].career.is_empty());
}
