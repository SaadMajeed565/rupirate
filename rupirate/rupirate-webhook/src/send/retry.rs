use std::time::Duration;

use crate::error::WebhookError;

/// The most attempts any policy may ask for. A cap keeps a bad
/// configuration from turning one call into a flood.
pub const MAX_ATTEMPTS: u32 = 10;
/// The longest single wait between attempts.
pub const MAX_DELAY: Duration = Duration::from_secs(3600);

/// How a failed delivery is retried: how many attempts, and how
/// long to wait between them. Waits grow exponentially from the
/// base delay and are capped, and a receiver's `Retry-After` is
/// honored up to the same cap, never beyond it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    max_attempts: u32,
    base_delay: Duration,
    max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_delay: Duration::from_secs(10),
            max_delay: Duration::from_secs(900),
        }
    }
}

impl RetryPolicy {
    /// The default policy: 5 attempts, waits of 10s, 20s, 40s, 80s.
    pub fn new() -> Self {
        Self::default()
    }

    /// One attempt, no retries.
    pub fn none() -> Self {
        Self {
            max_attempts: 1,
            ..Self::default()
        }
    }

    pub fn max_attempts(mut self, attempts: u32) -> Self {
        self.max_attempts = attempts;
        self
    }

    pub fn base_delay(mut self, delay: Duration) -> Self {
        self.base_delay = delay;
        self
    }

    pub fn max_delay(mut self, delay: Duration) -> Self {
        self.max_delay = delay;
        self
    }

    pub fn attempts(&self) -> u32 {
        self.max_attempts
    }

    pub fn validate(&self) -> Result<(), WebhookError> {
        if self.max_attempts == 0 || self.max_attempts > MAX_ATTEMPTS {
            return Err(WebhookError::invalid(format!(
                "max attempts must be between 1 and {MAX_ATTEMPTS}"
            )));
        }
        if self.max_delay > MAX_DELAY {
            return Err(WebhookError::invalid(format!(
                "max retry delay must be at most {} seconds",
                MAX_DELAY.as_secs()
            )));
        }
        if self.base_delay > MAX_DELAY {
            return Err(WebhookError::invalid(format!(
                "base retry delay must be at most {} seconds",
                MAX_DELAY.as_secs()
            )));
        }
        if self.base_delay > self.max_delay && self.max_attempts > 1 {
            return Err(WebhookError::invalid(
                "the base retry delay is longer than the max retry delay",
            ));
        }
        Ok(())
    }

    /// The wait before attempt `attempt + 1`, after `attempt`
    /// (1-based) failed. `retry_after` is the receiver's ask; the
    /// longer of the two wins, capped at the policy maximum.
    pub fn delay_after(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        let exponent = attempt.saturating_sub(1).min(20);
        let grown = self
            .base_delay
            .checked_mul(1u32 << exponent)
            .unwrap_or(self.max_delay);
        let delay = grown.min(self.max_delay);
        match retry_after {
            Some(asked) => delay.max(asked.min(self.max_delay)),
            None => delay,
        }
    }

    /// Whether a status is worth another attempt. Timeouts, rate
    /// limits, and server errors retry; other client errors and
    /// redirects do not, because resending the same bytes gets the
    /// same answer.
    pub fn should_retry_status(&self, status: u16) -> bool {
        status == 408 || status == 429 || (500..=599).contains(&status)
    }
}
