//! Read-only detector for VALORANT's Windows display mode from `GameUserSettings.ini`.
//!
//! Checks both the machine-wide `WindowsClient/GameUserSettings.ini` and the
//! active account's `<puuid>-<region>/WindowsClient/GameUserSettings.ini` (plus
//! legacy `Windows/` paths), reading whichever file was most recently saved and
//! caching by `(path, mtime)` so polling performs only lightweight `stat` calls.

use ruvealer_core::DisplayMode;
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(crate) struct DisplayModeWatcher {
    candidates: Vec<PathBuf>,
    cached: Option<(PathBuf, SystemTime, DisplayMode)>,
}

impl DisplayModeWatcher {
    pub(crate) fn new(config_root: &Path, account: Option<(&str, &str)>) -> Self {
        let mut candidates = vec![
            config_root.join("WindowsClient/GameUserSettings.ini"),
            config_root.join("Windows/GameUserSettings.ini"),
        ];
        if let Some((puuid, region)) = account
            && !puuid.is_empty()
            && !region.is_empty()
        {
            let folder = format!("{puuid}-{}", region.to_ascii_lowercase());
            candidates.push(
                config_root
                    .join(&folder)
                    .join("WindowsClient/GameUserSettings.ini"),
            );
            candidates.push(
                config_root
                    .join(folder)
                    .join("Windows/GameUserSettings.ini"),
            );
        }
        Self {
            candidates,
            cached: None,
        }
    }

    /// Returns the display mode from the most recently modified `GameUserSettings.ini`.
    pub(crate) fn poll(&mut self) -> DisplayMode {
        let newest = self
            .candidates
            .iter()
            .filter_map(|path| {
                let mtime = fs::metadata(path).ok()?.modified().ok()?;
                Some((path, mtime))
            })
            .max_by_key(|&(_, mtime)| mtime);

        let Some((path, mtime)) = newest else {
            self.cached = None;
            return DisplayMode::Unknown;
        };

        if let Some((cached_path, cached_mtime, mode)) = &self.cached
            && cached_path == path
            && *cached_mtime == mtime
        {
            return *mode;
        }

        let mode = fs::read_to_string(path)
            .map(|raw| parse_display_mode(&raw))
            .unwrap_or(DisplayMode::Unknown);
        self.cached = Some((path.clone(), mtime, mode));
        mode
    }
}

/// Parses `FullscreenMode` from Unreal Engine's `[/Script/ShooterGame.ShooterGameUserSettings]`.
///
/// Unreal omits `FullscreenMode=0` when Exclusive Fullscreen is selected (default value)
/// while still writing `LastConfirmedFullscreenMode=0` and `PreferredFullscreenMode=0`.
fn parse_display_mode(ini: &str) -> DisplayMode {
    let mut in_section = false;
    let mut explicit = None;
    let mut confirmed = None;
    let mut preferred = None;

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
        let parsed = value.trim().parse::<u8>().ok();
        match key.trim() {
            "FullscreenMode" => explicit = parsed,
            "LastConfirmedFullscreenMode" => confirmed = parsed,
            "PreferredFullscreenMode" => preferred = parsed,
            _ => {}
        }
    }

    match explicit.or(confirmed).or(preferred) {
        Some(0) => DisplayMode::ExclusiveFullscreen,
        Some(1) => DisplayMode::WindowedFullscreen,
        Some(2) => DisplayMode::Windowed,
        _ => DisplayMode::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windowed_fullscreen_exclusive_omitted_default_and_windowed() {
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

        // UE omits FullscreenMode when it is default 0 (Exclusive Fullscreen).
        let exclusive = "\
[/Script/ShooterGame.ShooterGameUserSettings]
LastConfirmedFullscreenMode=0
PreferredFullscreenMode=0
";
        assert_eq!(
            parse_display_mode(exclusive),
            DisplayMode::ExclusiveFullscreen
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
    fn watcher_prefers_most_recently_modified_config_file() {
        let root =
            std::env::temp_dir().join(format!("ruvealer-display-mode-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let acct_dir = root.join("abc-eu/WindowsClient");
        let shared_dir = root.join("WindowsClient");
        fs::create_dir_all(&acct_dir).unwrap();
        fs::create_dir_all(&shared_dir).unwrap();

        fs::write(
            acct_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nLastConfirmedFullscreenMode=0\n",
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(
            shared_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nFullscreenMode=1\n",
        )
        .unwrap();

        let mut watcher = DisplayModeWatcher::new(&root, Some(("abc", "EU")));
        assert_eq!(watcher.poll(), DisplayMode::WindowedFullscreen);

        // Updating the account config to Exclusive Fullscreen flips the detected mode.
        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(
            acct_dir.join("GameUserSettings.ini"),
            "[/Script/ShooterGame.ShooterGameUserSettings]\nLastConfirmedFullscreenMode=0\n",
        )
        .unwrap();
        assert_eq!(watcher.poll(), DisplayMode::ExclusiveFullscreen);

        let _ = fs::remove_dir_all(&root);
    }
}
