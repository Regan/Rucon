//! Persisted user preferences (`%LOCALAPPDATA%\Rucon\settings.json`).

use crate::fs_atomic::write_atomic;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
};

const SCHEMA: u32 = 1;
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct UserSettings {
    pub(crate) auto_show_overlay: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            auto_show_overlay: true,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    schema: u32,
    data: T,
}

#[derive(Clone, Debug)]
pub(crate) struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub(crate) fn from_env() -> Option<Self> {
        let local_app_data = PathBuf::from(env::var_os("LOCALAPPDATA")?);
        Some(Self {
            path: local_app_data.join("Rucon/settings.json"),
        })
    }

    pub(crate) fn load(&self) -> UserSettings {
        read_settings(&self.path)
    }

    pub(crate) fn save(&self, settings: &UserSettings) {
        let _ = write_atomic(&self.path, |writer| {
            serde_json::to_writer(
                writer,
                &Envelope {
                    schema: SCHEMA,
                    data: settings,
                },
            )?;
            Ok(())
        });
    }
}

fn decode(raw: &[u8]) -> Option<UserSettings> {
    let envelope: Envelope<UserSettings> = serde_json::from_slice(raw).ok()?;
    (envelope.schema == SCHEMA).then_some(envelope.data)
}

fn read_settings(path: &Path) -> UserSettings {
    let Ok(file) = fs::File::open(path) else {
        return UserSettings::default();
    };
    let mut bytes = Vec::new();
    if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_BYTES {
        return UserSettings::default();
    }
    decode(&bytes).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_fall_back_on_missing_corrupt_or_future_schema() {
        let path = std::env::temp_dir().join(format!("rucon-settings-{}.json", std::process::id()));
        let _ = fs::remove_file(&path);
        let store = SettingsStore { path: path.clone() };
        assert_eq!(store.load(), UserSettings::default());

        let custom = UserSettings {
            auto_show_overlay: false,
        };
        store.save(&custom);
        assert_eq!(store.load(), custom);

        fs::write(&path, b"not json").unwrap();
        assert_eq!(store.load(), UserSettings::default());

        fs::write(
            &path,
            br#"{"schema":99,"data":{"auto_show_overlay":false}}"#,
        )
        .unwrap();
        assert_eq!(store.load(), UserSettings::default());

        let _ = fs::remove_file(&path);
    }
}
