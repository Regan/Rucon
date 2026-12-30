use crate::{
    cache::Lru,
    config::RiotConfig,
    dto::match_data::MatchDetailsResponse,
    error::{Result, RiotError},
    transport::{RiotClient, with_rate_limit_retry},
};
use rucon_core::HISTORY_LIMIT;
use std::{
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub(crate) trait MatchProvider: Send + Sync {
    fn fetch(&self, id: &str) -> Result<MatchDetailsResponse>;
}
impl MatchProvider for RiotClient {
    fn fetch(&self, id: &str) -> Result<MatchDetailsResponse> {
        self.pd(&format!("/match-details/v1/matches/{id}"))
    }
}

struct Cached {
    result: Result<Arc<MatchDetailsResponse>>,
    expires: Option<Instant>,
}

#[derive(Default)]
struct Circuit {
    failures: usize,
    until: Option<Instant>,
}

impl Circuit {
    fn remaining(&self) -> Option<Duration> {
        self.until
            .and_then(|deadline| deadline.checked_duration_since(Instant::now()))
    }
    fn record(&mut self, result: &Result<Arc<MatchDetailsResponse>>, cfg: RiotConfig) {
        match result {
            Ok(_) | Err(RiotError::NotFound) => *self = Self::default(),
            Err(RiotError::RateLimited(delay)) => {
                crate::diagnostics::record("match_rate_limited");
                self.until = Instant::now().checked_add((*delay).max(cfg.detail_backoff));
            }
            Err(_) => {
                self.failures += 1;
                if self.failures >= cfg.failure_threshold {
                    crate::diagnostics::record("match_circuit_open");
                    self.until = Some(Instant::now() + cfg.detail_backoff);
                }
            }
        }
    }
}

/// One paced request at a time across both callers. Only misses use the gate.
/// Keep a small window of full responses. Long-term caches retain compact summaries.
pub(crate) struct MatchRepository {
    provider: Arc<dyn MatchProvider>,
    recent: Mutex<Lru<String, Cached>>,
    gate: Mutex<Circuit>,
    cfg: RiotConfig,
}

impl MatchRepository {
    pub(crate) fn new(provider: Arc<dyn MatchProvider>, cfg: RiotConfig) -> Self {
        Self {
            provider,
            recent: Mutex::new(Lru::new(HISTORY_LIMIT)),
            gate: Mutex::default(),
            cfg,
        }
    }
    fn cached(&self, id: &str) -> Option<Result<Arc<MatchDetailsResponse>>> {
        self.recent
            .lock()
            .unwrap()
            .get(id)
            .filter(|v| v.expires.is_none_or(|t| Instant::now() < t))
            .map(|v| v.result.clone())
    }
    pub(crate) fn get(&self, id: &str, retries: usize) -> Result<Arc<MatchDetailsResponse>> {
        if let Some(hit) = self.cached(id) {
            return hit;
        }
        let mut gate = self.gate.lock().unwrap();
        // Another caller may have finished while this worker waited.
        if let Some(hit) = self.cached(id) {
            return hit;
        }
        if let Some(wait) = gate.remaining() {
            return Err(RiotError::RateLimited(wait));
        }
        thread::sleep(self.cfg.detail_pace);
        let result =
            with_rate_limit_retry(retries, self.cfg.retry_max_wait, || self.provider.fetch(id))
                .map(Arc::new);
        gate.record(&result, self.cfg);
        let expires = result
            .is_err()
            .then(|| Instant::now() + self.cfg.detail_backoff);
        self.recent.lock().unwrap().insert(
            id.to_owned(),
            Cached {
                result: result.clone(),
                expires,
            },
        );
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };

    struct Mock {
        calls: AtomicUsize,
        fail: bool,
    }
    impl MatchProvider for Mock {
        fn fetch(&self, _: &str) -> Result<MatchDetailsResponse> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Err(RiotError::Http("offline".into()));
            }
            Ok(serde_json::from_str(r#"{"players":[]}"#).unwrap())
        }
    }
    fn repository(fail: bool) -> (Arc<Mock>, MatchRepository) {
        let mock = Arc::new(Mock {
            calls: AtomicUsize::new(0),
            fail,
        });
        let cfg = RiotConfig {
            detail_pace: Duration::ZERO,
            ..RiotConfig::default()
        };
        (mock.clone(), MatchRepository::new(mock, cfg))
    }

    #[test]
    fn simultaneous_lookups_share_one_result() {
        let (mock, repo) = repository(false);
        let start = Barrier::new(8);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    repo.get("same", 0).unwrap();
                });
            }
        });
        assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failed_requests_are_coalesced_and_circuit_recovers_after_timeout() {
        let (mock, repo) = repository(true);
        for id in ["1", "1", "2", "3", "4"] {
            assert!(repo.get(id, 0).is_err());
        }
        assert_eq!(mock.calls.load(Ordering::SeqCst), 3);
        repo.gate.lock().unwrap().until = Some(Instant::now() - Duration::from_secs(1));
        assert!(repo.get("4", 0).is_err());
        assert_eq!(mock.calls.load(Ordering::SeqCst), 4);
    }
}
