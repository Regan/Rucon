//! Low-level HTTP/WebSocket transport, lockfile parsing, authentication, and retry policies.

pub(crate) mod client;
pub(crate) mod lockfile;
pub(crate) mod retry;
pub(crate) mod ws;

pub(crate) use client::{RiotClient, is_safe_path_segment};
pub(crate) use retry::with_rate_limit_retry;
pub(crate) use ws::LocalWsWatcher;
