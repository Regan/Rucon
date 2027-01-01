use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn newer(tag: &str) -> Option<Version> {
    let version = Version::parse(tag.strip_prefix('v')?).ok()?;
    (version.pre.is_empty()
        && version
            .cmp_precedence(&Version::parse(env!("CARGO_PKG_VERSION")).ok()?)
            .is_gt())
    .then_some(version)
}

fn agent() -> Agent {
    Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent(concat!("Rucon/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub(crate) fn check() -> Result<Option<Version>> {
    let release: Release = agent()
        .get("https://api.github.com/repos/Regan/Rucon/releases/latest")
        .call()?
        .body_mut()
        .read_json()?;
    if !["rucon.exe", "rucon.exe.sha256"]
        .iter()
        .all(|name| release.assets.iter().any(|a| a.name == *name))
    {
        return Ok(None);
    }
    Ok(newer(&release.tag_name))
}

fn verify(data: &[u8], checksum: &str) -> Result<()> {
    let hash = hex::encode(Sha256::digest(data));
    if !data.starts_with(b"MZ")
        || !checksum
            .split_whitespace()
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(&hash))
    {
        return Err("Invalid Rucon download or checksum".into());
    }
    Ok(())
}

pub(crate) struct Download(tempfile::TempPath);

pub(crate) fn download(version: &Version) -> Result<Download> {
    let agent = agent();
    let url = format!("https://github.com/Regan/Rucon/releases/download/v{version}/rucon.exe");
    let checksum = agent
        .get(format!("{url}.sha256"))
        .call()?
        .body_mut()
        .with_config()
        .limit(1024)
        .read_to_string()?;
    let data = agent
        .get(url)
        .call()?
        .body_mut()
        .with_config()
        .limit(128 * 1024 * 1024)
        .read_to_vec()?;
    verify(&data, &checksum)?;
    let exe = std::env::current_exe()?;
    let mut file = tempfile::NamedTempFile::new_in(exe.parent().ok_or("Missing app folder")?)?;
    file.write_all(&data)?;
    file.as_file().sync_all()?;
    Ok(Download(file.into_temp_path()))
}

// Windows allows renaming the running image. Keep the previous build for recovery.
fn replace(exe: &Path, staged: &Path) -> Result<PathBuf> {
    let backup = exe.with_extension("exe.rucon-backup");
    fs::rename(exe, &backup)?;
    if let Err(error) = fs::rename(staged, exe) {
        fs::rename(&backup, exe)?;
        return Err(error.into());
    }
    Ok(backup)
}

static RESTART: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();

impl Download {
    pub(crate) fn install(self) -> Result<()> {
        let exe = std::env::current_exe()?;
        let backup = replace(&exe, &self.0)?;
        let _ = RESTART.set((exe, backup));
        Ok(())
    }
}

pub(crate) fn restart_if_updated() {
    if let Some((exe, backup)) = RESTART.get()
        && std::process::Command::new(exe).spawn().is_err()
        && fs::rename(backup, exe).is_ok()
    {
        let _ = std::process::Command::new(exe).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_upgrades_only() {
        assert!(newer("v999.1.0").is_some());
        for tag in [
            "v999.1.0-beta.1",
            "v0.0.1",
            "v../bad",
            concat!("v", env!("CARGO_PKG_VERSION")),
        ] {
            assert!(newer(tag).is_none());
        }
    }
    #[test]
    fn verifies_and_recovers() {
        let checksum = format!("{}  rucon.exe\n", hex::encode(Sha256::digest(b"MZnew")));
        assert!(verify(b"MZnew", &checksum).is_ok());
        assert!(verify(b"MZchanged", &checksum).is_err());
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("rucon.exe");
        let staged = dir.path().join("new");
        fs::write(&exe, b"old").unwrap();
        assert!(replace(&exe, &staged).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        fs::write(&staged, b"MZnew").unwrap();
        let backup = replace(&exe, &staged).unwrap();
        assert_eq!(fs::read(backup).unwrap(), b"old");
        assert_eq!(fs::read(exe).unwrap(), b"MZnew");
    }
}
