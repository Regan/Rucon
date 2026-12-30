//! Shared PUUID -> `RankSummary` directory backed by `/mmr/v1/players/{puuid}`
//! and `/content-service/v3/content`.
//!
//! Shared between live career workers and match history scoreboards so ranks
//! fetched in one view are immediately available in the other.

use crate::{
    dto::mmr::{ContentResponse, MmrResponse, RankSummary, SeasonIndex},
    error::Result,
    transport::{RiotClient, with_rate_limit_retry},
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
struct RankStore {
    entries: HashMap<String, (RankSummary, Instant, String)>,
    pending: HashSet<String>,
}

#[derive(Default)]
pub(crate) struct RankDirectory {
    store: Mutex<RankStore>,
    seasons: Mutex<Option<Arc<SeasonIndex>>>,
}

impl RankDirectory {
    pub(crate) fn get(&self, puuid: &str) -> Option<RankSummary> {
        self.store
            .lock()
            .unwrap()
            .entries
            .get(puuid)
            .map(|(summary, _, _)| *summary)
    }

    /// Marks `puuid` as pending and returns `true` if a live refresh is needed.
    pub(crate) fn claim_if_stale(&self, puuid: &str, match_id: &str, fresh: Duration) -> bool {
        let mut guard = self.store.lock().unwrap();
        let needs_fetch = !guard.pending.contains(puuid)
            && guard
                .entries
                .get(puuid)
                .is_none_or(|(_, at, last_match)| last_match != match_id && at.elapsed() > fresh);
        if needs_fetch {
            guard.pending.insert(puuid.to_owned());
        }
        needs_fetch
    }

    /// Fetches `/mmr/v1/players/{puuid}` with retry and stores the result.
    pub(crate) fn fetch_and_store(
        &self,
        client: &RiotClient,
        puuid: &str,
        match_id: &str,
    ) -> Result<RankSummary> {
        let result = with_rate_limit_retry(2, Duration::from_secs(8), || {
            let mmr: MmrResponse = client.pd(&format!("/mmr/v1/players/{puuid}"))?;
            Ok(mmr.summarize(&self.seasons(client)))
        });
        let mut guard = self.store.lock().unwrap();
        guard.pending.remove(puuid);
        if let Ok(summary) = result {
            guard.entries.insert(
                puuid.to_owned(),
                (summary, Instant::now(), match_id.to_owned()),
            );
        }
        result
    }

    /// Returns cached summary if present, otherwise fetches it once on demand.
    pub(crate) fn get_or_fetch(&self, client: &RiotClient, puuid: &str) -> Option<RankSummary> {
        if let Some(cached) = self.get(puuid) {
            return Some(cached);
        }
        self.fetch_and_store(client, puuid, "history").ok()
    }

    /// Pre-warms active season metadata (`/content-service/v3/content`) and the
    /// local player's current rank/RR in parallel at startup.
    pub(crate) fn warm(&self, client: &RiotClient) {
        let _ = self.seasons(client);
        let _ = self.get_or_fetch(client, &client.puuid);
    }

    fn seasons(&self, client: &RiotClient) -> Arc<SeasonIndex> {
        let mut guard = self.seasons.lock().unwrap();
        if let Some(s) = guard.as_ref() {
            return s.clone();
        }
        let Ok(content) = client.shared::<ContentResponse>("/content-service/v3/content") else {
            return Arc::default();
        };
        let index = Arc::new(SeasonIndex::from_content(&content));
        *guard = Some(index.clone());
        index
    }
}
