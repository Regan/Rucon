use crate::error::{Result, RiotError};
use std::{
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::Duration,
};

/// Cooperative cancellation signal interrupting HTTP 429 retry sleeps immediately on shutdown.
#[derive(Clone, Default)]
pub(crate) struct CancelToken(Arc<(Mutex<bool>, Condvar)>);

impl CancelToken {
    pub(crate) fn cancel(&self) {
        let mut cancelled = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        *cancelled = true;
        self.0.1.notify_all();
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits up to `delay`, returning `true` if cancelled before the timeout elapsed.
    pub(crate) fn wait(&self, delay: Duration) -> bool {
        let guard = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        if *guard {
            return true;
        }
        let (guard, _) = self
            .0
            .1
            .wait_timeout_while(guard, delay, |cancelled| !*cancelled)
            .unwrap_or_else(PoisonError::into_inner);
        *guard
    }
}

/// Retries a fallible API call on HTTP 429 with bounded, cancellable exponential backoff.
pub(crate) fn with_rate_limit_retry<T>(
    max_retries: usize,
    max_backoff: Duration,
    cancel: &CancelToken,
    mut f: impl FnMut() -> Result<T>,
) -> Result<T> {
    for attempt in 0..max_retries {
        if cancel.is_cancelled() {
            return Err(RiotError::ClientClosed);
        }
        match f() {
            Err(RiotError::RateLimited(wait)) => {
                if wait > max_backoff || cancel.is_cancelled() {
                    return Err(RiotError::RateLimited(wait));
                }
                let backoff = wait
                    .max(Duration::from_secs(2u64 << attempt))
                    .min(max_backoff);
                if cancel.wait(backoff) {
                    return Err(RiotError::RateLimited(wait));
                }
            }
            other => return other,
        }
    }
    if cancel.is_cancelled() {
        return Err(RiotError::ClientClosed);
    }
    f()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn long_retry_after_is_returned_instead_of_retrying_early() {
        let mut calls = 0;
        let result: Result<()> =
            with_rate_limit_retry(2, Duration::ZERO, &CancelToken::default(), || {
                calls += 1;
                Err(RiotError::RateLimited(Duration::from_secs(30)))
            });
        assert!(matches!(result, Err(RiotError::RateLimited(_))));
        assert_eq!(calls, 1);
    }

    #[test]
    fn cancel_interrupts_rate_limit_backoff_immediately() {
        let cancel = CancelToken::default();
        let trigger = cancel.clone();
        let start = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            trigger.cancel();
        });
        let result: Result<()> = with_rate_limit_retry(2, Duration::from_secs(10), &cancel, || {
            Err(RiotError::RateLimited(Duration::from_secs(10)))
        });
        assert!(matches!(result, Err(RiotError::RateLimited(_))));
        assert!(start.elapsed() < Duration::from_millis(250));
    }

    #[test]
    fn already_cancelled_skips_api_call_completely() {
        let cancel = CancelToken::default();
        cancel.cancel();
        for max_retries in [2, 0] {
            let mut calls = 0;
            let result: Result<()> =
                with_rate_limit_retry(max_retries, Duration::from_secs(10), &cancel, || {
                    calls += 1;
                    Ok(())
                });
            assert!(matches!(result, Err(RiotError::ClientClosed)));
            assert_eq!(calls, 0);
        }
    }
}
