//! Shared access to immutable match data.
mod matches;
pub(crate) use matches::MatchRepository;

#[cfg(test)]
pub(crate) use matches::MatchProvider;
