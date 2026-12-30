use crate::error::{Result, RiotError};
use std::{thread, time::Duration};

/// Retries a fallible API call on HTTP 429 with bounded exponential backoff.
pub(crate) fn with_rate_limit_retry<T>(
    max_retries: usize,
    max_backoff: Duration,
    mut f: impl FnMut() -> Result<T>,
) -> Result<T> {
    for attempt in 0..max_retries {
        match f() {
            Err(RiotError::RateLimited(wait)) => {
                if wait > max_backoff {
                    return Err(RiotError::RateLimited(wait));
                }
                let backoff = wait
                    .max(Duration::from_secs(2u64 << attempt))
                    .min(max_backoff);
                thread::sleep(backoff);
            }
            other => return other,
        }
    }
    f()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_retry_after_is_returned_instead_of_retrying_early() {
        let mut calls = 0;
        let result: Result<()> = with_rate_limit_retry(2, Duration::ZERO, || {
            calls += 1;
            Err(RiotError::RateLimited(Duration::from_secs(30)))
        });
        assert!(matches!(result, Err(RiotError::RateLimited(_))));
        assert_eq!(calls, 1);
    }
}
