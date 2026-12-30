//! Cohesive application services built on top of transport, DTOs, and storage.

pub(crate) mod careers;
pub(crate) mod history;
pub(crate) mod names;
pub(crate) mod ranks;
pub(crate) mod session;

pub(crate) use session::LiveSession;
