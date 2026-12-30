//! Low-level HTTP transport, lockfile parsing, authentication, and retry policies.

pub(crate) mod client;
pub(crate) mod lockfile;
pub(crate) mod retry;

pub(crate) use client::RiotClient;
pub(crate) use retry::with_rate_limit_retry;
