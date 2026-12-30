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
