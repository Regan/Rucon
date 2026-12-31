//! Centralised configuration and filesystem paths for the Riot adapter.

use std::{env, path::PathBuf, time::Duration};

/// Filesystem paths used by the Riot adapter (injectable for tests).
#[derive(Clone, Debug)]
pub(crate) struct AppPaths {
    pub(crate) lockfile: PathBuf,
    pub(crate) valorant_config: PathBuf,
    pub(crate) catalog_cache: PathBuf,
    pub(crate) match_cache: PathBuf,
    pub(crate) history_cache: PathBuf,
}

impl AppPaths {
    pub(crate) fn from_env() -> Self {
        let local_app_data = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default());
        Self::under(&local_app_data)
    }

    pub(crate) fn under(local_app_data: &std::path::Path) -> Self {
        Self {
            lockfile: local_app_data.join("Riot Games/Riot Client/Config/lockfile"),
            valorant_config: local_app_data.join("VALORANT/Saved/Config"),
            catalog_cache: local_app_data.join("Rucon/catalog.json"),
            match_cache: local_app_data.join("Rucon/matches.json"),
            history_cache: local_app_data.join("Rucon/history.json"),
        }
    }

    /// Returns a per-account history cache path so switching accounts never wipes
    /// another account's cached scoreboards.
    pub(crate) fn history_cache_for(&self, puuid: &str) -> PathBuf {
        let safe = !puuid.is_empty()
            && puuid.len() <= 80
            && puuid
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !safe {
            return self.history_cache.clone();
        }
        self.history_cache
            .with_file_name(format!("history-{puuid}.json"))
    }
}

/// Tuning knobs for polling, caching, and rate-limit backoff.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RiotConfig {
    pub(crate) reconnect_delay: Duration,
    pub(crate) ws_timeout: Duration,
    pub(crate) session_retry_limit: Duration,
    pub(crate) local_timeout: Duration,
    pub(crate) remote_timeout: Duration,
    pub(crate) connect_timeout: Duration,
    pub(crate) public_timeout: Duration,
    pub(crate) token_lifetime: Duration,
    pub(crate) menu_poll: Duration,
    pub(crate) select_poll: Duration,
    pub(crate) live_poll: Duration,
    pub(crate) ws_fallback_poll: Duration,
    pub(crate) display_mode_poll: Duration,
    pub(crate) display_watch_poll: Duration,
    pub(crate) core_fallback_refresh: Duration,
    pub(crate) identity_refresh: Duration,
    pub(crate) party_refresh: Duration,
    pub(crate) catalog_retry: Duration,
    pub(crate) career_fresh: Duration,
    pub(crate) career_retry: Duration,
    pub(crate) career_loading_timeout: Duration,
    pub(crate) detail_pace: Duration,
    pub(crate) detail_backoff: Duration,
    pub(crate) failure_threshold: usize,
    pub(crate) save_batch: usize,
    pub(crate) wake_delay: Duration,
    pub(crate) name_retry_wait: Duration,
    pub(crate) retry_attempts: usize,
    pub(crate) retry_max_wait: Duration,
    pub(crate) career_workers: usize,
    pub(crate) history_list_limit: usize,
    pub(crate) max_cached_players: usize,
    pub(crate) max_cached_matches: usize,
    pub(crate) max_cached_history: usize,
}

impl Default for RiotConfig {
    fn default() -> Self {
        Self {
            reconnect_delay: Duration::from_secs(3),
            ws_timeout: Duration::from_secs(2),
            session_retry_limit: Duration::from_secs(30),
            local_timeout: Duration::from_secs(5),
            remote_timeout: Duration::from_secs(20),
            connect_timeout: Duration::from_secs(5),
            public_timeout: Duration::from_secs(5),
            token_lifetime: Duration::from_secs(5 * 60),
            menu_poll: Duration::from_secs(2),
            select_poll: Duration::from_millis(1500),
            live_poll: Duration::from_secs(3),
            ws_fallback_poll: Duration::from_secs(10),
            display_mode_poll: Duration::from_millis(400),
            display_watch_poll: Duration::from_secs(3),
            core_fallback_refresh: Duration::from_secs(15),
            identity_refresh: Duration::from_secs(60),
            party_refresh: Duration::from_secs(20),
            catalog_retry: Duration::from_secs(120),
            career_fresh: Duration::from_secs(5 * 60),
            career_retry: Duration::from_secs(60),
            career_loading_timeout: Duration::from_secs(90),
            detail_pace: Duration::from_millis(60),
            detail_backoff: Duration::from_secs(15),
            failure_threshold: 3,
            save_batch: 20,
            wake_delay: Duration::from_millis(16),
            name_retry_wait: Duration::from_secs(6),
            retry_attempts: 2,
            retry_max_wait: Duration::from_secs(8),
            career_workers: 4,
            history_list_limit: 12,
            max_cached_players: 1000,
            max_cached_matches: 500,
            max_cached_history: 30,
        }
    }
}
