//! HTTP client for the Riot Client local API (`127.0.0.1`) and remote VALORANT
//! shard endpoints (`pd`, `glz`, `shared`).

use super::lockfile::Lockfile;
use crate::{
    config::{AppPaths, RiotConfig},
    error::{Result, RiotError},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

/// Base64 of the platform JSON every VALORANT desktop client sends.
const CLIENT_PLATFORM: &str = "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbmRvd3MiLA0KCSJwbGF0Zm9ybU9TVmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1DaGlwc2V0IjogIlVua25vd24iDQp9";
const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;
const DEFAULT_RETRY_AFTER_SECS: u64 = 2;

struct Tokens {
    access: String,
    entitlement: String,
    fetched: Option<Instant>,
}

impl Tokens {
    fn replace_for_subject(
        &mut self,
        expected: &str,
        (fresh, subject): (Self, String),
    ) -> Result<()> {
        if subject != expected {
            return Err(RiotError::GameClosed);
        }
        *self = fresh;
        Ok(())
    }

    fn expire_if_matching(&mut self, stale_access: &str) {
        if self.access == stale_access {
            self.fetched = None;
        }
    }
}

/// Returns `true` when `id` is safe to interpolate into a single URL path segment.
pub(super) fn is_safe_path_segment(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) struct RiotClient {
    local: Agent,
    remote: Agent,
    public: Agent,
    port: u16,
    basic: String,
    token_lifetime: Duration,
    pub(crate) puuid: String,
    pub(crate) region: String,
    pub(crate) shard: String,
    version: Mutex<(String, bool)>,
    tokens: Mutex<Tokens>,
    account_changed: AtomicBool,
}

impl RiotClient {
    pub(crate) fn connect(paths: &AppPaths, cfg: &RiotConfig) -> Result<Self> {
        let lockfile = Lockfile::read(&paths.lockfile)?;
        let mut client = Self {
            local: build_agent(true, false, cfg.connect_timeout, cfg.local_timeout),
            remote: build_agent(false, false, cfg.connect_timeout, cfg.remote_timeout),
            public: build_agent(false, true, cfg.connect_timeout, cfg.public_timeout),
            port: lockfile.port,
            basic: lockfile.basic_auth_header(),
            token_lifetime: cfg.token_lifetime,
            puuid: String::new(),
            region: String::new(),
            shard: String::new(),
            version: Mutex::new((String::new(), false)),
            account_changed: AtomicBool::new(false),
            tokens: Mutex::new(Tokens {
                access: String::new(),
                entitlement: String::new(),
                fetched: None,
            }),
        };

        let sessions: Value = client
            .local("/product-session/v1/external-sessions")
            .map_err(map_local_session_err)?;
        let (region, expected_subject) =
            extract_session_info(&sessions).ok_or(RiotError::GameClosed)?;
        client.shard = region_to_shard(&region).to_owned();
        client.region = if region == "pbe" { "na".into() } else { region };

        let (tokens, subject) = client.fetch_tokens()?;
        if expected_subject.as_deref().is_some_and(|s| s != subject) {
            return Err(RiotError::GameClosed);
        }
        client.puuid = subject;
        *client.tokens.lock().unwrap() = tokens;
        Ok(client)
    }

    pub(crate) const fn local_port(&self) -> u16 {
        self.port
    }

    pub(crate) fn local_basic_auth(&self) -> &str {
        &self.basic
    }

    pub(crate) fn set_version(&self, version: &str) {
        if !version.is_empty() {
            *self.version.lock().unwrap() = (version.to_owned(), true);
        }
    }

    /// Sets a fallback client version (from catalog cache or VALORANT-API) only
    /// until an authoritative version arrives from local Riot Client presence.
    pub(crate) fn set_fallback_version(&self, version: &str) {
        if !version.is_empty() {
            let mut current = self.version.lock().unwrap();
            if !current.1 {
                current.0 = version.to_owned();
            }
        }
    }

    pub(crate) fn game_running(&self) -> Result<bool> {
        match self
            .local::<Value>("/product-session/v1/external-sessions")
            .map_err(map_local_session_err)
        {
            Ok(sessions) => {
                let Some((_, subject)) = extract_session_info(&sessions) else {
                    return Ok(false);
                };
                if subject.as_deref().is_some_and(|s| s != self.puuid) {
                    self.account_changed.store(true, Ordering::Release);
                    return Ok(false);
                }
                // Confirm the active Riot Client token still belongs to this account
                // even when `-subject=` is omitted from launch arguments.
                if subject.is_none() {
                    match self.fetch_tokens() {
                        Ok((_, token_subject)) if token_subject != self.puuid => {
                            self.account_changed.store(true, Ordering::Release);
                            return Ok(false);
                        }
                        Err(RiotError::GameClosed) => return Ok(false),
                        Err(err @ RiotError::ClientClosed) => return Err(err),
                        Ok(_) | Err(_) => {}
                    }
                }
                Ok(true)
            }
            Err(RiotError::GameClosed) => Ok(false),
            Err(other) => Err(other),
        }
    }

    pub(crate) fn local<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("https://127.0.0.1:{}{path}", self.port);
        let res = self
            .local
            .get(&url)
            .header("Authorization", &self.basic)
            .call()?;
        decode_response(res)
    }

    pub(crate) fn pd<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.remote(
            &format!("https://pd.{}.a.pvp.net{path}", self.shard),
            None::<&()>,
        )
    }

    pub(crate) fn pd_put<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &(impl Serialize + ?Sized),
    ) -> Result<T> {
        self.remote(
            &format!("https://pd.{}.a.pvp.net{path}", self.shard),
            Some(body),
        )
    }

    pub(crate) fn glz<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!(
            "https://glz-{}-1.{}.a.pvp.net{path}",
            self.region, self.shard
        );
        self.remote(&url, None::<&()>)
    }

    pub(crate) fn shared<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.remote(
            &format!("https://shared.{}.a.pvp.net{path}", self.shard),
            None::<&()>,
        )
    }

    pub(crate) fn public<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        decode_response(self.public.get(url).call()?)
    }

    fn fetch_tokens(&self) -> Result<(Tokens, String)> {
        let v: Value = self
            .local("/entitlements/v1/token")
            .map_err(map_local_session_err)?;
        let field = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let (access, entitlement, subject) =
            (field("accessToken"), field("token"), field("subject"));
        if access.is_empty() || entitlement.is_empty() || subject.is_empty() {
            return Err(RiotError::GameClosed);
        }
        Ok((
            Tokens {
                access,
                entitlement,
                fetched: Some(Instant::now()),
            },
            subject,
        ))
    }

    pub(super) fn check_account(&self) -> Result<()> {
        if self.account_changed.load(Ordering::Acquire) {
            return Err(RiotError::GameClosed);
        }
        Ok(())
    }

    fn auth(&self) -> Result<(String, String)> {
        let mut t = self.tokens.lock().unwrap();
        self.check_account()?;
        if t.fetched
            .is_none_or(|at| at.elapsed() > self.token_lifetime)
            && let Err(error) = t.replace_for_subject(&self.puuid, self.fetch_tokens()?)
        {
            self.account_changed.store(true, Ordering::Release);
            return Err(error);
        }
        Ok((t.access.clone(), t.entitlement.clone()))
    }

    fn expire_tokens_if_matching(&self, stale_access: &str) {
        self.tokens.lock().unwrap().expire_if_matching(stale_access);
    }

    fn remote<T: DeserializeOwned>(
        &self,
        url: &str,
        body: Option<&(impl Serialize + ?Sized)>,
    ) -> Result<T> {
        for attempt in 0..2 {
            let (access, entitlement) = self.auth()?;
            let version = self.version.lock().unwrap().0.clone();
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
            // Expired tokens return 400 BAD_CLAIMS or 401; refresh once transparently
            // without wiping a newer token already refreshed by a sibling worker.
            if attempt == 0 && matches!(res.status().as_u16(), 400 | 401) {
                self.expire_tokens_if_matching(&access);
                continue;
            }
            return decode_response(res);
        }
        unreachable!()
    }
}

/// Maps local Riot Client endpoint errors to domain-meaningful closed states.
fn map_local_session_err(err: RiotError) -> RiotError {
    match err {
        RiotError::Http(_) => RiotError::ClientClosed,
        RiotError::NotFound => RiotError::GameClosed,
        other => other,
    }
}

fn build_agent(
    local: bool,
    allow_redirects: bool,
    connect_timeout: Duration,
    timeout: Duration,
) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        // Only the 127.0.0.1 Riot Client server uses a self-signed certificate.
        .disable_verification(local)
        .build();
    let builder = Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(connect_timeout))
        .timeout_global(Some(timeout))
        .user_agent("ShooterGame/13 Windows/10.0.19043.1.256.64bit");
    let builder = if allow_redirects {
        builder
    } else {
        builder.max_redirects(0)
    };
    builder.build().into()
}

fn decode_response<T: DeserializeOwned>(mut res: ureq::http::Response<ureq::Body>) -> Result<T> {
    let status = res.status().as_u16();
    match status {
        200..=299 => res
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_json()
            .map_err(RiotError::from),
        404 => Err(RiotError::NotFound),
        429 => Err(RiotError::RateLimited(parse_retry_after(
            res.headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok()),
        ))),
        _ => Err(RiotError::Status(status)),
    }
}

fn parse_retry_after(header: Option<&str>) -> Duration {
    let secs = header
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_RETRY_AFTER_SECS, |secs| secs.max(1));
    Duration::from_secs(secs)
}

/// Extracts `-ares-deployment=<region>` and optional `-subject=<puuid>` from the
/// running VALORANT external session.
fn extract_session_info(sessions: &Value) -> Option<(String, Option<String>)> {
    sessions.as_object()?.values().find_map(|s| {
        if s.get("productId")?.as_str()? != "valorant" {
            return None;
        }
        let args = s.pointer("/launchConfiguration/arguments")?.as_array()?;
        let region = args
            .iter()
            .filter_map(Value::as_str)
            .find_map(|a| a.strip_prefix("-ares-deployment="))
            .map(|r| r.trim().to_ascii_lowercase())
            .filter(|r| {
                !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })?;
        let subject = args
            .iter()
            .filter_map(Value::as_str)
            .find_map(|a| a.strip_prefix("-subject="))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Some((region, subject))
    })
}

fn region_to_shard(region: &str) -> &str {
    match region {
        "latam" | "br" | "na" => "na",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_deployment_and_maps_shards() {
        let sessions: Value = serde_json::from_str(
            r#"{"host_app":{"productId":"riot_client"},
                "abc":{"productId":"valorant","launchConfiguration":{"arguments":
                ["-subject=x","-ares-deployment=latam","-config-endpoint=https://shared.na.a.pvp.net"]}}}"#,
        )
        .unwrap();
        let (region, subject) = extract_session_info(&sessions).unwrap();
        assert_eq!((region.as_str(), region_to_shard(&region)), ("latam", "na"));
        assert_eq!(subject.as_deref(), Some("x"));
        assert_eq!(region_to_shard("eu"), "eu");
        assert_eq!(extract_session_info(&serde_json::json!({})), None);

        let bad_host: Value = serde_json::from_str(
            r#"{"abc":{"productId":"valorant","launchConfiguration":{"arguments":
                ["-ares-deployment=eu.evil.com"]}}}"#,
        )
        .unwrap();
        assert_eq!(extract_session_info(&bad_host), None);
    }

    #[test]
    fn expire_tokens_only_invalidates_matching_stale_token() {
        let mut tokens = Tokens {
            access: "fresh".into(),
            entitlement: "b".into(),
            fetched: Some(Instant::now()),
        };
        tokens.expire_if_matching("stale");
        assert!(tokens.fetched.is_some());
        tokens.expire_if_matching("fresh");
        assert!(tokens.fetched.is_none());
    }

    #[test]
    fn account_switch_rejects_new_credentials_for_an_old_session() {
        let fake = |value: &str| Tokens {
            access: value.into(),
            entitlement: String::new(),
            fetched: None,
        };
        let mut tokens = fake("first");
        assert!(matches!(
            tokens.replace_for_subject("me", (fake("other"), "different".into())),
            Err(RiotError::GameClosed)
        ));
        assert_eq!(tokens.access, "first");
        tokens
            .replace_for_subject("me", (fake("second"), "me".into()))
            .unwrap();
        assert_eq!(tokens.access, "second");
    }

    #[test]
    fn validates_url_path_segments() {
        assert!(is_safe_path_segment("ddbad91f-b924-4059-8260-1fd841445d9d"));
        assert!(is_safe_path_segment("abc_123-XYZ"));
        assert!(!is_safe_path_segment(""));
        assert!(!is_safe_path_segment("../admin"));
        assert!(!is_safe_path_segment("id?foo=bar"));
        assert!(!is_safe_path_segment("id/sub"));
    }

    #[test]
    fn parse_retry_after_clamps_zero_and_falls_back_on_invalid() {
        assert_eq!(parse_retry_after(Some("0")), Duration::from_secs(1));
        assert_eq!(parse_retry_after(Some(" 5 ")), Duration::from_secs(5));
        assert_eq!(
            parse_retry_after(Some("invalid")),
            Duration::from_secs(DEFAULT_RETRY_AFTER_SECS)
        );
        assert_eq!(
            parse_retry_after(None),
            Duration::from_secs(DEFAULT_RETRY_AFTER_SECS)
        );
    }
}
