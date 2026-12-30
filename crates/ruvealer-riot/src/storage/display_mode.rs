//! Read-only detector for VALORANT's Windows display mode from `GameUserSettings.ini`.
//!
//! Monitors both the machine-wide `WindowsClient/GameUserSettings.ini` and the
//! active account's `<puuid>-<region>/WindowsClient/GameUserSettings.ini` (plus
//! legacy `Windows/` paths and `RiotLocalMachine.ini`'s `LastKnownUser` when offline),
//! reading whichever non-empty file was most recently saved and caching by
//! `(path, mtime, len)` so 400ms polling performs only lightweight `stat` calls.

use ruvealer_core::DisplayMode;
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(crate) struct DisplayModeWatcher {
    candidates: Vec<PathBuf>,
    cached: Option<(PathBuf, SystemTime, u64, DisplayMode)>,
}

impl DisplayModeWatcher {
    pub(crate) fn new(config_root: &Path, account: Option<(&str, &str)>) -> Self {
        let mut candidates = Vec::new();
        push_unique(
            &mut candidates,
            config_root.join("WindowsClient/GameUserSettings.ini"),
        );
        push_unique(
            &mut candidates,
            config_root.join("Windows/GameUserSettings.ini"),
        );

        let puuid = match account {
            Some((puuid, region)) if !puuid.is_empty() => {
                if !region.is_empty() {
                    let folder = format!("{puuid}-{}", region.to_ascii_lowercase());
                    push_unique(
                        &mut candidates,
                        config_root
                            .join(&folder)
                            .join("WindowsClient/GameUserSettings.ini"),
                    );
                    push_unique(
                        &mut candidates,
                        config_root
                            .join(folder)
                            .join("Windows/GameUserSettings.ini"),
                    );
                }
                Some(puuid.to_owned())
            }
            _ => read_last_known_user(config_root),
        };

        // Also discover `<puuid>-*` folders in case the account folder suffix differs from `region`
        // (e.g. `latam`/`br` accounts stored under another shard suffix, or offline `LastKnownUser`).
        if let Some(puuid) = puuid {
            let prefix = format!("{}-", puuid.to_ascii_lowercase());
            if let Ok(entries) = fs::read_dir(config_root) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let Some(name) = name.to_str() else {
                        continue;
                    };
                    if name.to_ascii_lowercase().starts_with(&prefix) {
                        let base = entry.path();
                        push_unique(
                            &mut candidates,
                            base.join("WindowsClient/GameUserSettings.ini"),
                        );
                        push_unique(&mut candidates, base.join("Windows/GameUserSettings.ini"));
                    }
                }
            }
        }

        Self {
            candidates,
            cached: None,
        }
    }

    /// Returns the display mode from the most recently modified non-empty `GameUserSettings.ini`.
    pub(crate) fn poll(&mut self) -> DisplayMode {
        let mut stats: Vec<(&PathBuf, SystemTime, u64)> = self
            .candidates
            .iter()
            .filter_map(|path| {
                let meta = fs::metadata(path).ok()?;
                let len = meta.len();
                if len == 0 {
                    return None;
                }
                let mtime = meta.modified().ok()?;
                Some((path, mtime, len))
            })
            .collect();

        if stats.is_empty() {
            self.cached = None;
            return DisplayMode::Unknown;
        }

        // Check newest non-empty files first so a transient unreadable/mid-write file
        // falls back cleanly instead of flickering to Unknown.
        stats.sort_by_key(|a| std::cmp::Reverse(a.1));

        for (path, mtime, len) in stats {
            if let Some((cached_path, cached_mtime, cached_len, mode)) = &self.cached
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

fn push_unique(list: &mut Vec<PathBuf>, path: PathBuf) {
    if !list.contains(&path) {
        list.push(path);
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

/// Parses `FullscreenMode` from Unreal Engine's `[/Script/ShooterGame.ShooterGameUserSettings]`.
///
/// Unreal Engine omits `FullscreenMode=0` (FullScreen) when saving because `0` is the C++
/// default value, even while `LastConfirmedFullscreenMode` or `PreferredFullscreenMode` may
/// still hold a previous non-zero value. When the section contains video settings keys and
/// `FullscreenMode` is absent, the configured mode is `DisplayMode::Fullscreen`.
fn parse_display_mode(ini: &str) -> DisplayMode {
    let mut in_section = false;
    let mut explicit = None;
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
            "LastConfirmedFullscreenMode"
            | "PreferredFullscreenMode"
            | "ResolutionSizeX"
            | "ResolutionSizeY" => has_video_settings = true,
            _ => {}
        }
    }

    match explicit {
        Some(0) => DisplayMode::Fullscreen,
        Some(1) => DisplayMode::WindowedFullscreen,
        Some(2) => DisplayMode::Windowed,
        Some(_) => DisplayMode::Unknown,
        None if has_video_settings => DisplayMode::Fullscreen,
        None => DisplayMode::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let windowed = "\
[/Script/ShooterGame.ShooterGameUserSettings]
LastConfirmedFullscreenMode=1
FullscreenMode=2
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
            std::env::temp_dir().join(format!("ruvealer-display-mode-test-{}", std::process::id()));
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

        // Updating shared WindowsClient config to Windowed Fullscreen flips immediately.
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(
            shared_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nFullscreenMode=1\n",
        )
        .unwrap();
        let mut watcher = DisplayModeWatcher::new(&root, Some(("abc", "EU")));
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
}
