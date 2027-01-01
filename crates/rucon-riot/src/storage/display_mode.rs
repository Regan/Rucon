//! Read-only detector for VALORANT's Windows display mode from `GameUserSettings.ini`.
//!
//! Monitors both the machine-wide `WindowsClient/GameUserSettings.ini` and the
//! active account's `<puuid>-<region>/WindowsClient/GameUserSettings.ini` (plus
//! legacy `Windows/` paths and `RiotLocalMachine.ini`'s `LastKnownUser` when offline),
//! preferring the connected account over shared defaults. The selected file is
//! cached by `(path, mtime, len)` to keep 400ms polling inexpensive.

use notify::{RecursiveMode, Watcher};
use rucon_core::DisplayMode;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    ActiveRegion,
    ActiveAccount,
    Fallback,
}

pub(crate) struct DisplayModeWatcher {
    config_root: PathBuf,
    account_puuid: Option<String>,
    account_source: Source,
    initial_shared: Vec<(PathBuf, SystemTime, u64)>,
    candidates: Vec<(Source, PathBuf)>,
    watcher: Option<notify::RecommendedWatcher>,
    watch_poll: Duration,
    dirty: Arc<AtomicBool>,
    rescan: Arc<AtomicBool>,
    next_check: Instant,
    next_scan: Instant,
    cached: Option<(PathBuf, SystemTime, u64, DisplayMode)>,
}

impl DisplayModeWatcher {
    pub(crate) fn new(config_root: &Path, account: Option<(&str, &str)>) -> Self {
        let mut candidates = Vec::new();
        let mut add_folder = |source, base: &Path| {
            for platform in ["WindowsClient", "Windows"] {
                let path = base.join(platform).join("GameUserSettings.ini");
                if !candidates.iter().any(|(_, existing)| *existing == path) {
                    candidates.push((source, path));
                }
            }
        };
        add_folder(Source::Fallback, config_root);

        let (account_puuid, account_source) = match account {
            Some((puuid, region)) if !puuid.is_empty() => {
                if !region.is_empty() {
                    let folder = format!("{puuid}-{}", region.to_ascii_lowercase());
                    add_folder(Source::ActiveRegion, &config_root.join(folder));
                }
                (Some(puuid.to_owned()), Source::ActiveAccount)
            }
            _ => (read_last_known_user(config_root), Source::Fallback),
        };

        // Shared files may still describe the previous login. Only give them
        // timestamp priority after a live write in this session.
        let initial_shared = candidates
            .iter()
            .filter_map(|(source, path)| {
                if account_source == Source::Fallback || *source != Source::Fallback {
                    return None;
                }
                let meta = fs::metadata(path).ok()?;
                Some((path.clone(), meta.modified().ok()?, meta.len()))
            })
            .collect();
        let mut watcher = Self {
            initial_shared,
            config_root: config_root.to_path_buf(),
            account_puuid,
            account_source,
            candidates,
            cached: None,
            watcher: None,
            watch_poll: Duration::from_secs(3),
            dirty: Arc::new(AtomicBool::new(true)),
            rescan: Arc::new(AtomicBool::new(false)),
            next_check: Instant::now(),
            next_scan: Instant::now(),
        };
        watcher.scan_account_dirs();
        watcher
    }

    /// Discovers `<puuid>-*` folders in case the account folder suffix differs from `region`
    /// (e.g. `latam`/`br` accounts stored under another shard suffix, offline `LastKnownUser`,
    /// or folders created mid-session).
    fn scan_account_dirs(&mut self) {
        self.next_scan = Instant::now() + Duration::from_secs(15);
        let Some(puuid) = self.account_puuid.as_deref() else {
            return;
        };
        let prefix = format!("{}-", puuid.to_ascii_lowercase());
        if let Ok(entries) = fs::read_dir(&self.config_root) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if name.to_ascii_lowercase().starts_with(&prefix) {
                    for platform in ["WindowsClient", "Windows"] {
                        let path = entry.path().join(platform).join("GameUserSettings.ini");
                        if !self
                            .candidates
                            .iter()
                            .any(|(_, existing)| *existing == path)
                        {
                            self.candidates.push((self.account_source, path));
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn poll_interval(&self, fallback: Duration) -> Duration {
        if self.watcher.is_some() {
            self.watch_poll
        } else {
            fallback
        }
    }

    /// The directory watch also sees settings replaced by an atomic rename.
    /// If startup fails, continue using the normal short polling interval.
    pub(crate) fn subscribe(
        &mut self,
        root: &Path,
        watch_poll: Duration,
        wake: Sender<crate::Wake>,
    ) {
        self.watch_poll = watch_poll;
        let dirty = self.dirty.clone();
        let rescan = self.rescan.clone();
        let Ok(mut watcher) =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let (relevant, needs_rescan) = match event {
                    Ok(event) => {
                        let rescan = event.need_rescan() || event.kind.is_create();
                        let relevant = !event.kind.is_access()
                            && (rescan
                                || event.paths.iter().any(|p| {
                                    p.file_name().is_some_and(|f| {
                                        f.eq_ignore_ascii_case("GameUserSettings.ini")
                                    })
                                }));
                        (relevant, rescan)
                    }
                    Err(_) => (true, true),
                };
                if needs_rescan {
                    rescan.store(true, Ordering::Release);
                }
                if relevant && !dirty.swap(true, Ordering::AcqRel) {
                    let _ = wake.send(crate::Wake::Control);
                }
            })
        else {
            crate::diagnostics::record("display_watch_fallback");
            return;
        };
        if watcher.watch(root, RecursiveMode::Recursive).is_ok() {
            self.watcher = Some(watcher);
        } else {
            crate::diagnostics::record("display_watch_fallback");
        }
    }

    /// Picks the newest readable account or live settings file, falling back to the
    /// machine-wide `WindowsClient/GameUserSettings.ini` (breaking equal-mtime ties
    /// in favor of the active account). VALORANT writes live Video Settings changes
    /// directly to `WindowsClient/GameUserSettings.ini` before syncing `<puuid>-*`.
    pub(crate) fn poll(&mut self) -> DisplayMode {
        let notified = self.dirty.swap(false, Ordering::AcqRel);
        if self.watcher.is_some() {
            if !notified && Instant::now() < self.next_check {
                return self.cached.as_ref().map_or(DisplayMode::Unknown, |v| v.3);
            }
            self.next_check = Instant::now() + self.watch_poll;
        }
        if self.rescan.swap(false, Ordering::AcqRel) || Instant::now() >= self.next_scan {
            self.scan_account_dirs();
        }
        let mut stats: Vec<_> = self
            .candidates
            .iter()
            .filter_map(|(source, path)| {
                let meta = fs::metadata(path).ok()?;
                let len = meta.len();
                if len == 0 {
                    return None;
                }
                let mtime = meta.modified().ok()?;
                Some((*source, path, mtime, len))
            })
            .collect();

        if stats.is_empty() {
            self.cached = None;
            return DisplayMode::Unknown;
        }

        stats.sort_by_key(|&(source, path, mtime, len)| {
            let inherited = self
                .initial_shared
                .iter()
                .any(|(p, t, n)| p == path && *t == mtime && *n == len);
            (inherited, std::cmp::Reverse(mtime), source)
        });

        for (_, path, mtime, len) in stats {
            if !notified
                && let Some((cached_path, cached_mtime, cached_len, mode)) = &self.cached
                && cached_path == path
                && *cached_mtime == mtime
                && *cached_len == len
            {
                return *mode;
            }
            if let Ok(raw) = fs::read_to_string(path) {
                let mode = parse_display_mode(&raw);
                if mode != DisplayMode::Unknown {
                    self.cached = Some((path.clone(), mtime, len, mode));
                    return mode;
                }
            }
        }

        self.cached.as_ref().map_or(DisplayMode::Unknown, |c| c.3)
    }
}

/// Reads `LastKnownUser` from VALORANT's `WindowsClient/RiotLocalMachine.ini`.
fn read_last_known_user(config_root: &Path) -> Option<String> {
    let path = config_root.join("WindowsClient/RiotLocalMachine.ini");
    let raw = fs::read_to_string(path).ok()?;
    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("LastKnownUser")
        {
            let user = value.trim();
            if !user.is_empty() {
                return Some(user.to_owned());
            }
        }
    }
    None
}

/// Parses `FullscreenMode` and `LastConfirmedFullscreenMode` from Unreal Engine's
/// `[/Script/ShooterGame.ShooterGameUserSettings]`.
///
/// Unreal Engine omits `FullscreenMode=0` (FullScreen) when saving because `0` is the C++
/// default value — and in VALORANT's per-account INI it can also leave a stale earlier
/// `FullscreenMode=1` line in place while updating `LastConfirmedFullscreenMode=0`.
fn parse_display_mode(ini: &str) -> DisplayMode {
    let mut in_section = false;
    let mut explicit = None;
    let mut last_confirmed = None;
    let mut has_video_settings = false;

    for raw_line in ini.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line.eq_ignore_ascii_case("[/Script/ShooterGame.ShooterGameUserSettings]");
            continue;
        }
        if !in_section {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "FullscreenMode" => explicit = value.trim().parse::<u8>().ok(),
            "LastConfirmedFullscreenMode" => {
                has_video_settings = true;
                last_confirmed = value.trim().parse::<u8>().ok();
            }
            "PreferredFullscreenMode" | "ResolutionSizeX" | "ResolutionSizeY" => {
                has_video_settings = true;
            }
            _ => {}
        }
    }

    let mode = match (explicit, last_confirmed) {
        (Some(0), _) => Some(0),
        (Some(2), _) => Some(2),
        // Exclusive fullscreen can omit its default 0. Windowed writes an explicit
        // 2, so a confirmed 2 alone can refer to the previous windowed session.
        (Some(1), Some(0)) => Some(0),
        (Some(1), _) => Some(1),
        (Some(_), _) => None,
        (None, _) if has_video_settings => Some(0),
        (None, _) => None,
    };

    match mode {
        Some(0) => DisplayMode::Fullscreen,
        Some(1) => DisplayMode::WindowedFullscreen,
        Some(2) => DisplayMode::Windowed,
        _ => DisplayMode::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_notification_and_missed_event_fallback() {
        let root = std::env::temp_dir().join(format!("rucon-watch-{}", std::process::id()));
        let path = root.join("WindowsClient/GameUserSettings.ini");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let save = |mode| {
            fs::write(
                &path,
                format!(
                    "[/Script/ShooterGame.ShooterGameUserSettings]\nFullscreenMode={mode}\n{}",
                    "\n".repeat(mode)
                ),
            )
            .unwrap();
        };
        save(1);
        let mut w = DisplayModeWatcher::new(&root, None);
        let (tx, rx) = std::sync::mpsc::channel();
        w.subscribe(&root, Duration::from_secs(3), tx);
        assert_eq!(w.poll(), DisplayMode::WindowedFullscreen);
        save(2);
        if w.watcher.is_some() {
            assert!(rx.recv_timeout(Duration::from_secs(3)).is_ok());
        }
        assert_eq!(w.poll(), DisplayMode::Windowed);
        save(0);
        w.dirty.store(false, Ordering::Release);
        w.next_check = Instant::now();
        assert_eq!(w.poll(), DisplayMode::Fullscreen);
        drop(w);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn active_account_controls_the_overlay_through_loading_and_live_rounds() {
        use rucon_core::{OverlayEffect, OverlayState, Phase};
        let root = std::env::temp_dir().join(format!("rucon-live-mode-{}", std::process::id()));
        let save = |folder: &str, settings: &str, tick: u64| {
            let folder = root.join(folder);
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join("GameUserSettings.ini");
            let ini = format!("[/Script/ShooterGame.ShooterGameUserSettings]\n{settings}\n");
            fs::write(&path, ini).unwrap();
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(
                    SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + tick),
                )
                .unwrap();
        };
        let account = "abc-eu/WindowsClient";
        let borderless = "LastConfirmedFullscreenMode=1\nFullscreenMode=1";
        // Previous account exited in exclusive fullscreen after this account last played.
        save("WindowsClient", "FullscreenMode=0", 2);
        save(account, borderless, 1);
        let mut watcher = DisplayModeWatcher::new(&root, Some(("abc", "EU")));
        let mut overlay = OverlayState::new();
        overlay.on_connection(true);
        overlay.on_game_focus(true);
        assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);
        overlay.on_display_mode(watcher.poll());
        assert_eq!(
            overlay.on_game_update(Phase::Select, None),
            OverlayEffect::Show
        );
        overlay.on_game_update(Phase::Live, Some([0, 0]));

        // A newer live write to shared `WindowsClient/GameUserSettings.ini` (such as
        // applying Display Mode in VALORANT settings before `<puuid>-<region>` syncs)
        // takes effect immediately, while an equal-timestamp tie prefers ActiveRegion.
        save("WindowsClient", borderless, 3);
        save(account, borderless, 3);
        assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);
        overlay.on_display_mode(watcher.poll());
        overlay.on_game_update(Phase::Live, Some([1, 0]));
        assert!(overlay.supported() && overlay.visible());

        // A live shared write can retain the previous confirmed windowed mode.
        save(
            "WindowsClient",
            "LastConfirmedFullscreenMode=2\nPreferredFullscreenMode=1\nFullscreenMode=1",
            4,
        );
        assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);

        for (tick, settings, mode) in [
            (4, "FullscreenMode=0", DisplayMode::Fullscreen),
            (
                6,
                "FullscreenMode=1\nLastConfirmedFullscreenMode=0\nPreferredFullscreenMode=0",
                DisplayMode::Fullscreen,
            ),
            (
                8,
                "ResolutionSizeX=2368\nLastConfirmedFullscreenMode=1",
                DisplayMode::Fullscreen,
            ),
            (
                10,
                "FullscreenMode=1\nFullscreenMode=2\nLastConfirmedFullscreenMode=2",
                DisplayMode::Windowed,
            ),
        ] {
            save(account, settings, tick);
            assert_eq!(watcher.poll(), mode);
            assert_eq!(overlay.on_display_mode(watcher.poll()), OverlayEffect::Hide);
            assert!(!overlay.supported());
            assert_eq!(overlay.toggle_manual(), OverlayEffect::None);
            // Switching back to Windowed Fullscreen in VALORANT writes shared WindowsClient first.
            save("WindowsClient", borderless, tick + 1);
            assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);
            overlay.on_display_mode(watcher.poll());
            assert!(overlay.supported());
            assert_eq!(overlay.toggle_manual(), OverlayEffect::Show);
        }

        // Reconnecting creates a new watcher for each account. A later shared
        // write can still contain the previous account's confirmed mode.
        save("other-eu/WindowsClient", "FullscreenMode=2", 12);
        let mut other = DisplayModeWatcher::new(&root, Some(("other", "eu")));
        assert_eq!(other.poll(), DisplayMode::Windowed);
        save(account, borderless, 13);
        save("WindowsClient", "FullscreenMode=2", 14);
        let mut returning = DisplayModeWatcher::new(&root, Some(("abc", "eu")));
        assert_eq!(returning.poll(), DisplayMode::WindowedFullscreen);
        save(
            "WindowsClient",
            "LastConfirmedFullscreenMode=2\nPreferredFullscreenMode=1\nFullscreenMode=1",
            15,
        );
        assert_eq!(returning.poll(), DisplayMode::WindowedFullscreen);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_windowed_fullscreen_omitted_fullscreen_and_windowed() {
        let windowed_fs = "\
[/Script/ShooterGame.ShooterGameUserSettings]
LastConfirmedFullscreenMode=1
PreferredFullscreenMode=1
FullscreenMode=1
";
        assert_eq!(
            parse_display_mode(windowed_fs),
            DisplayMode::WindowedFullscreen
        );

        // UE omits FullscreenMode when it is default 0 (FullScreen).
        let fullscreen_default = "\
[/Script/ShooterGame.ShooterGameUserSettings]
LastConfirmedFullscreenMode=0
PreferredFullscreenMode=0
";
        assert_eq!(
            parse_display_mode(fullscreen_default),
            DisplayMode::Fullscreen
        );

        // Switching Windowed Fullscreen -> FullScreen omits FullscreenMode even when
        // LastConfirmedFullscreenMode / PreferredFullscreenMode still hold 1.
        let fullscreen_with_stale_confirmed = "\
[/Script/ShooterGame.ShooterGameUserSettings]
ResolutionSizeX=2368
ResolutionSizeY=1332
LastConfirmedFullscreenMode=1
PreferredFullscreenMode=1
";
        assert_eq!(
            parse_display_mode(fullscreen_with_stale_confirmed),
            DisplayMode::Fullscreen
        );

        // Stale FullscreenMode=1 left in the INI while LastConfirmedFullscreenMode=0.
        let fullscreen_with_stale_mode1 = "\
[/Script/ShooterGame.ShooterGameUserSettings]
FullscreenMode=1
ResolutionSizeX=2368
ResolutionSizeY=1332
LastConfirmedFullscreenMode=0
PreferredFullscreenMode=0
";
        assert_eq!(
            parse_display_mode(fullscreen_with_stale_mode1),
            DisplayMode::Fullscreen
        );

        let windowed = "\
[/Script/ShooterGame.ShooterGameUserSettings]
FullscreenMode=1
FullscreenMode=2
LastConfirmedFullscreenMode=2
";
        assert_eq!(parse_display_mode(windowed), DisplayMode::Windowed);

        assert_eq!(
            parse_display_mode("[Other]\nFullscreenMode=0\n"),
            DisplayMode::Unknown
        );
    }

    #[test]
    fn watcher_tracks_live_updates_and_offline_last_known_user() {
        let root =
            std::env::temp_dir().join(format!("rucon-display-mode-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let acct_dir = root.join("abc-eu/WindowsClient");
        let shared_dir = root.join("WindowsClient");
        fs::create_dir_all(&acct_dir).unwrap();
        fs::create_dir_all(&shared_dir).unwrap();

        fs::write(
            shared_dir.join("RiotLocalMachine.ini"),
            "[UserInfo]\nLastKnownUser=abc\n",
        )
        .unwrap();
        fs::write(
            acct_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nLastConfirmedFullscreenMode=0\n",
        )
        .unwrap();

        // Offline watcher discovers `<LastKnownUser>-*` automatically.
        let mut offline = DisplayModeWatcher::new(&root, None);
        assert_eq!(offline.poll(), DisplayMode::Fullscreen);

        // Without a settings file for the connected player, shared changes apply.
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(
            shared_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nFullscreenMode=1\n",
        )
        .unwrap();
        assert_eq!(offline.poll(), DisplayMode::WindowedFullscreen);
        let mut watcher = DisplayModeWatcher::new(&root, Some(("other", "EU")));
        assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);

        // Updating to Windowed flips immediately.
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(
            shared_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nFullscreenMode=2\n",
        )
        .unwrap();
        assert_eq!(watcher.poll(), DisplayMode::Windowed);

        // Updating back to FullScreen (omitted FullscreenMode) flips immediately.
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(
            shared_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nLastConfirmedFullscreenMode=1\n",
        )
        .unwrap();
        assert_eq!(watcher.poll(), DisplayMode::Fullscreen);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discovers_account_folder_created_after_watcher_start() {
        let root = std::env::temp_dir().join(format!("rucon-late-dir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let shared = root.join("WindowsClient");
        fs::create_dir_all(&shared).unwrap();
        fs::write(
            shared.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nFullscreenMode=2\n",
        )
        .unwrap();

        let mut watcher = DisplayModeWatcher::new(&root, Some(("abc", "latam")));
        assert_eq!(watcher.poll(), DisplayMode::Windowed);

        let shard_dir = root.join("abc-na/WindowsClient");
        fs::create_dir_all(&shard_dir).unwrap();
        fs::write(
            shard_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nFullscreenMode=1\n",
        )
        .unwrap();
        watcher.next_scan = Instant::now(); // Simulate a missed directory notification.
        assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);
        watcher.rescan.store(true, Ordering::Release);
        assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);

        let _ = fs::remove_dir_all(&root);
    }
}
