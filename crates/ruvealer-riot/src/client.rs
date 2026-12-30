//! HTTP access to the Riot Client's local API and the VALORANT remote
//! endpoints it authorises (pd, glz and shared).

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    env, fmt, fs,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

/// Base64 of the platform JSON every VALORANT client sends.
const CLIENT_PLATFORM: &str = "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbmRvd3MiLA0KCSJwbGF0Zm9ybU9TVmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1DaGlwc2V0IjogIlVua25vd24iDQp9";
const TOKEN_LIFETIME: Duration = Duration::from_secs(5 * 60);
const MAX_BODY: u64 = 32 * 1024 * 1024;

#[derive(Debug)]
pub(crate) enum Error {
    /// No lockfile: the Riot Client is not running.
    ClientClosed,
    /// The Riot Client is running without a VALORANT session.
    GameClosed,
    NotFound,
    RateLimited(Duration),
    Status(u16, String),
    Http(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClientClosed => write!(f, "Riot Client is not running"),
            Self::GameClosed => write!(f, "VALORANT is not running"),
            Self::NotFound => write!(f, "Not found"),
            Self::RateLimited(_) => write!(f, "Rate limited by Riot"),
            Self::Status(code, url) => write!(f, "HTTP {code} from {url}"),
            Self::Http(e) => write!(f, "{e}"),
        }
    }
}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Self::Http(e.to_string())
    }
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

fn lockfile_path() -> PathBuf {
    PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join("Riot Games/Riot Client/Config/lockfile")
}

/// `name:pid:port:password:protocol`
fn parse_lockfile(raw: &str) -> Option<(u16, String)> {
    let parts: Vec<_> = raw.trim().split(':').collect();
    match parts.as_slice() {
        [_, _, port, password, _] => Some((port.parse().ok()?, (*password).to_owned())),
        _ => None,
    }
}

fn agent(local: bool) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        // The local API serves a self-signed certificate on 127.0.0.1 only.
        .disable_verification(local)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(if local { 5 } else { 20 })))
        .user_agent("ShooterGame/13 Windows/10.0.19043.1.256.64bit")
        .build()
        .into()
}

struct Tokens {
    access: String,
    entitlement: String,
    fetched: Instant,
}

pub(crate) struct Riot {
    local: Agent,
    remote: Agent,
    port: u16,
    basic: String,
    pub(crate) puuid: String,
    pub(crate) region: String,
    pub(crate) shard: String,
    version: Mutex<String>,
    tokens: Mutex<Tokens>,
}

impl Riot {
    pub(crate) fn connect() -> Result<Self> {
        let raw = fs::read_to_string(lockfile_path()).map_err(|_| Error::ClientClosed)?;
        let (port, password) = parse_lockfile(&raw).ok_or(Error::ClientClosed)?;
        let local = agent(true);
        let mut riot = Self {
            local,
            remote: agent(false),
            port,
            basic: format!("Basic {}", STANDARD.encode(format!("riot:{password}"))),
            puuid: String::new(),
            region: String::new(),
            shard: String::new(),
            version: Mutex::new(String::new()),
            tokens: Mutex::new(Tokens {
                access: String::new(),
                entitlement: String::new(),
                fetched: Instant::now(),
            }),
        };
        let sessions: Value = riot.local("/product-session/v1/external-sessions").map_err(
            |e| match e {
                Error::Http(_) => Error::ClientClosed,
                Error::NotFound => Error::GameClosed,
                e => e,
            },
        )?;
        let region = deployment(&sessions).ok_or(Error::GameClosed)?;
        riot.shard = shard(&region).to_owned();
        riot.region = if region == "pbe" { "na".into() } else { region };
        let tokens = riot.fetch_tokens()?;
        riot.puuid = tokens.1;
        *riot.tokens.lock().unwrap() = tokens.0;
        Ok(riot)
    }

    fn fetch_tokens(&self) -> Result<(Tokens, String)> {
        let v: Value = self.local("/entitlements/v1/token").map_err(|e| match e {
            Error::Http(_) => Error::ClientClosed,
            Error::NotFound => Error::GameClosed,
            e => e,
        })?;
        let field = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        let (access, entitlement, subject) = (field("accessToken"), field("token"), field("subject"));
        if access.is_empty() || entitlement.is_empty() || subject.is_empty() {
            // Signed out or still logging in.
            return Err(Error::GameClosed);
        }
        Ok((
            Tokens {
                access,
                entitlement,
                fetched: Instant::now(),
            },
            subject,
        ))
    }

    /// Tokens rotate; the local endpoint always returns current ones.
    fn auth(&self) -> Result<(String, String)> {
        let mut t = self.tokens.lock().unwrap();
        if t.fetched.elapsed() > TOKEN_LIFETIME {
            *t = self.fetch_tokens()?.0;
        }
        Ok((t.access.clone(), t.entitlement.clone()))
    }

    fn expire_tokens(&self) {
        self.tokens.lock().unwrap().fetched = Instant::now() - TOKEN_LIFETIME * 2;
    }

    pub(crate) fn set_version(&self, version: &str) {
        if !version.is_empty() {
            *self.version.lock().unwrap() = version.to_owned();
        }
    }

    pub(crate) fn game_running(&self) -> Result<bool> {
        match self.local::<Value>("/product-session/v1/external-sessions") {
            Ok(sessions) => Ok(deployment(&sessions).is_some()),
            Err(Error::NotFound) => Ok(false),
            Err(Error::Http(_)) => Err(Error::ClientClosed),
            Err(e) => Err(e),
        }
    }

    pub(crate) fn local<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("https://127.0.0.1:{}{path}", self.port);
        let res = self.local.get(&url).header("Authorization", &self.basic).call()?;
        read(res, &url)
    }

    pub(crate) fn pd<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.remote(&format!("https://pd.{}.a.pvp.net{path}", self.shard), None::<&()>)
    }

    pub(crate) fn pd_put<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.remote(&format!("https://pd.{}.a.pvp.net{path}", self.shard), Some(body))
    }

    pub(crate) fn glz<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("https://glz-{}-1.{}.a.pvp.net{path}", self.region, self.shard);
        self.remote(&url, None::<&()>)
    }

    pub(crate) fn shared<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.remote(&format!("https://shared.{}.a.pvp.net{path}", self.shard), None::<&()>)
    }

    pub(crate) fn public<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        read(self.remote.get(url).call()?, url)
    }

    fn remote<T: DeserializeOwned>(&self, url: &str, body: Option<&impl Serialize>) -> Result<T> {
        for attempt in 0..2 {
            let (access, entitlement) = self.auth()?;
            let version = self.version.lock().unwrap().clone();
            macro_rules! headers {
                ($req:expr) => {
                    $req.header("Authorization", &format!("Bearer {access}"))
                        .header("X-Riot-Entitlements-JWT", &entitlement)
                        .header("X-Riot-ClientPlatform", CLIENT_PLATFORM)
                        .header("X-Riot-ClientVersion", &version)
                };
            }
            let res = match body {
                Some(body) => headers!(self.remote.put(url)).send_json(body)?,
                None => headers!(self.remote.get(url)).call()?,
            };
            // An expired token reports 400 BAD_CLAIMS or 401.
            if attempt == 0 && matches!(res.status().as_u16(), 400 | 401) {
                self.expire_tokens();
                continue;
            }
            return read(res, url);
        }
        unreachable!()
    }
}

fn read<T: DeserializeOwned>(mut res: ureq::http::Response<ureq::Body>, url: &str) -> Result<T> {
    let status = res.status().as_u16();
    match status {
        200..=299 => res
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_json()
            .map_err(Error::from),
        404 => Err(Error::NotFound),
        429 => {
            let wait = res
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .unwrap_or(10);
            Err(Error::RateLimited(Duration::from_secs(wait)))
        }
        _ => Err(Error::Status(
            status,
            url.split('?').next().unwrap_or(url).to_owned(),
        )),
    }
}

/// `-ares-deployment=<region>` from the running VALORANT session.
fn deployment(sessions: &Value) -> Option<String> {
    sessions.as_object()?.values().find_map(|s| {
        if s.get("productId")?.as_str()? != "valorant" {
            return None;
        }
        s.pointer("/launchConfiguration/arguments")?
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .find_map(|a| a.strip_prefix("-ares-deployment="))
            .map(|r| r.trim().to_ascii_lowercase())
            .filter(|r| !r.is_empty())
    })
}

fn shard(region: &str) -> &str {
    match region {
        "latam" | "br" | "na" => "na",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lockfile_and_deployment_are_parsed() {
        assert_eq!(
            parse_lockfile("Riot Client:1234:51234:s3cr3t:https\r\n"),
            Some((51234, "s3cr3t".into()))
        );
        assert_eq!(parse_lockfile("broken"), None);
        let sessions: Value = serde_json::from_str(
            r#"{"host_app":{"productId":"riot_client"},
                "abc":{"productId":"valorant","launchConfiguration":{"arguments":
                ["-subject=x","-ares-deployment=latam","-config-endpoint=https://shared.na.a.pvp.net"]}}}"#,
        )
        .unwrap();
        let region = deployment(&sessions).unwrap();
        assert_eq!((region.as_str(), shard(&region)), ("latam", "na"));
        assert_eq!(shard("eu"), "eu");
        assert_eq!(deployment(&serde_json::json!({})), None);
    }
}
