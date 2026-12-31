//! Structured error type for Riot local and remote API operations.

use rucon_core::Connection;
use std::{fmt, time::Duration};

#[derive(Debug, Clone)]
pub(crate) enum RiotError {
    /// Lockfile missing or local Riot Client HTTP server unreachable.
    ClientClosed,
    /// Riot Client is running without an active VALORANT session.
    GameClosed,
    NotFound,
    RateLimited(Duration),
    Status(u16, String),
    Http(String),
}

pub(crate) type Result<T> = std::result::Result<T, RiotError>;

impl RiotError {
    pub(crate) fn retry_at(&self, fallback: Duration) -> std::time::Instant {
        let wait = match self {
            Self::RateLimited(delay) => fallback.max(*delay),
            _ => fallback,
        };
        let now = std::time::Instant::now();
        now.checked_add(wait).unwrap_or(now + fallback)
    }

    pub(crate) fn to_connection(&self) -> Connection {
        match self {
            Self::ClientClosed => Connection::ClientClosed,
            Self::GameClosed => Connection::GameClosed,
            other => Connection::Error(other.to_string()),
        }
    }
}

impl fmt::Display for RiotError {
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

impl std::error::Error for RiotError {}

impl From<ureq::Error> for RiotError {
    fn from(err: ureq::Error) -> Self {
        Self::Http(err.to_string())
    }
}
