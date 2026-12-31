use crate::{
    cache::Lru,
    config::RiotConfig,
    dto::match_data::MatchDetailsResponse,
    error::{Result, RiotError},
    transport::{RiotClient, is_safe_path_segment, with_rate_limit_retry},
};
use rucon_core::HISTORY_LIMIT;
use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

pub(crate) trait MatchProvider: Send + Sync {
    fn fetch(&self, id: &str) -> Result<MatchDetailsResponse>;
}
impl MatchProvider for RiotClient {
    fn fetch(&self, id: &str) -> Result<MatchDetailsResponse> {
        if !is_safe_path_segment(id) {
            return Err(RiotError::NotFound);
        }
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

#[derive(Default)]
struct Gate {
    busy: bool,
    live_waiters: usize,
    last_start: Option<Instant>,
    circuit: Circuit,
}

impl Gate {
    fn can_start(&self, live: bool) -> bool {
        !self.busy && (live || self.live_waiters == 0)
    }

    fn delay(&self, pace: Duration) -> Duration {
        self.last_start
            .map_or(Duration::ZERO, |last| pace.saturating_sub(last.elapsed()))
    }
}

/// One paced request at a time across both callers. Only misses use the gate.
/// Keep a small window of full responses. Long-term caches retain compact summaries.
pub(crate) struct MatchRepository {
    provider: Arc<dyn MatchProvider>,
    recent: Mutex<Lru<String, Cached>>,
    gate: Mutex<Gate>,
    ready: Condvar,
    cfg: RiotConfig,
}

impl MatchRepository {
    pub(crate) fn new(provider: Arc<dyn MatchProvider>, cfg: RiotConfig) -> Self {
        Self {
            provider,
            recent: Mutex::new(Lru::new(cfg.history_list_limit.max(HISTORY_LIMIT))),
            gate: Mutex::default(),
            ready: Condvar::new(),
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
        self.request(id, retries, false)
    }

    pub(crate) fn get_live(&self, id: &str, retries: usize) -> Result<Arc<MatchDetailsResponse>> {
        self.request(id, retries, true)
    }

    fn request(&self, id: &str, retries: usize, live: bool) -> Result<Arc<MatchDetailsResponse>> {
        if let Some(hit) = self.cached(id) {
            return hit;
        }
        struct WaiterGuard<'a> {
            repo: &'a MatchRepository,
            active: bool,
        }
        impl Drop for WaiterGuard<'_> {
            fn drop(&mut self) {
                if self.active {
                    let mut gate = self
                        .repo
                        .gate
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    gate.live_waiters = gate.live_waiters.saturating_sub(1);
                    if gate.live_waiters == 0 {
                        // A coalesced live hit can return without starting another fetch.
                        self.repo.ready.notify_all();
                    }
                }
            }
        }
        struct BusyGuard<'a> {
            repo: &'a MatchRepository,
            released: bool,
        }
        impl Drop for BusyGuard<'_> {
            fn drop(&mut self) {
                if !self.released {
                    let mut gate = self
                        .repo
                        .gate
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    gate.busy = false;
                    self.repo.ready.notify_all();
                }
            }
        }
        let mut gate = self.gate.lock().unwrap();
        loop {
            if let Some(hit) = self.cached(id) {
                return hit;
            }
            if let Some(wait) = gate.circuit.remaining() {
                return Err(RiotError::RateLimited(wait));
            }
            let delay = gate.delay(self.cfg.detail_pace);
            if gate.can_start(live) && delay.is_zero() {
                break;
            }
            if live {
                gate.live_waiters += 1;
            }
            let waiter = WaiterGuard {
                repo: self,
                active: live,
            };
            gate = if gate.busy || delay.is_zero() {
                self.ready.wait(gate).unwrap()
            } else {
                self.ready.wait_timeout(gate, delay).unwrap().0
            };
            drop(gate);
            drop(waiter);
            gate = self.gate.lock().unwrap();
        }
        gate.busy = true;
        drop(gate);
        let mut busy = BusyGuard {
            repo: self,
            released: false,
        };
        // Count the time spent on the wire towards the minimum start-to-start gap.
        let result = with_rate_limit_retry(retries, self.cfg.retry_max_wait, || {
            self.gate.lock().unwrap().last_start = Some(Instant::now());
            self.provider.fetch(id)
        })
        .map(Arc::new);
        let mut gate = self.gate.lock().unwrap();
        gate.busy = false;
        busy.released = true;
        gate.circuit.record(&result, self.cfg);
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
        self.ready.notify_all();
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
    use std::thread;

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
    fn no_delay_after_a_slow_response_or_before_the_first_request() {
        let mut gate = Gate::default();
        let pace = Duration::from_millis(60);
        assert!(gate.delay(pace).is_zero());
        gate.last_start = Some(Instant::now() - pace);
        assert!(gate.delay(pace).is_zero());
        gate.last_start = Some(Instant::now());
        assert!(gate.delay(Duration::from_secs(5)) > Duration::from_secs(4));
    }

    #[test]
    fn waiting_live_work_takes_the_next_free_slot_before_history() {
        let mut gate = Gate {
            busy: true,
            live_waiters: 1,
            ..Gate::default()
        };
        assert!(!gate.can_start(false));
        assert!(!gate.can_start(true));
        gate.busy = false;
        assert!(!gate.can_start(false));
        assert!(gate.can_start(true));
        gate.live_waiters = 0;
        assert!(gate.can_start(false));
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
        repo.gate.lock().unwrap().circuit.until = Some(Instant::now() - Duration::from_secs(1));
        assert!(repo.get("4", 0).is_err());
        assert_eq!(mock.calls.load(Ordering::SeqCst), 4);
    }
}
