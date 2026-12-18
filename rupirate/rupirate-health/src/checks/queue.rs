//! The queue check: depth and oldest-pending age thresholds.

use std::future::Future;
use std::pin::Pin;

use crate::check::{Check, CheckContext};
use crate::report::{now, CheckOutcome};

/// Verify a queue is draining: pending depth and the age of the
/// oldest pending job stay under thresholds.
///
/// Counts come from the framework queue manager, so every driver
/// that can count is covered. A driver that cannot count reports
/// a warning, not an invented zero.
#[derive(Debug, Clone)]
pub struct QueueCheck {
    connection: String,
    queue: String,
    max_pending: u64,
    max_age_seconds: i64,
}

impl QueueCheck {
    /// Watch `queue` on `connection` (empty for the default
    /// connection), warning above `max_pending` pending jobs or an
    /// oldest pending job older than `max_age_seconds` (zero
    /// disables the age threshold).
    #[must_use]
    pub fn new(
        connection: impl Into<String>,
        queue: impl Into<String>,
        max_pending: u64,
        max_age_seconds: i64,
    ) -> Self {
        Self {
            connection: connection.into(),
            queue: queue.into(),
            max_pending,
            max_age_seconds,
        }
    }
}

impl Check for QueueCheck {
    fn name(&self) -> &str {
        "queue"
    }

    fn run<'a>(
        &'a self,
        context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin(async move {
            let Some(manager) = context.queue() else {
                return CheckOutcome::warning("queue manager is not available to the check");
            };
            let connection = if self.connection.is_empty() {
                manager.default_connection().to_owned()
            } else {
                self.connection.clone()
            };
            let sizes = match manager.sizes(&connection, &self.queue).await {
                Ok(Some(sizes)) => sizes,
                Ok(None) => {
                    return CheckOutcome::warning("queue driver cannot report its depth")
                        .meta("queue", &self.queue);
                }
                Err(error) => {
                    log::warn!("health queue check could not count the queue: {error}");
                    return CheckOutcome::failed("queue depth could not be read")
                        .meta("queue", &self.queue);
                }
            };
            let outcome = CheckOutcome::ok_with("queue is draining")
                .meta("queue", &self.queue)
                .meta("pending", sizes.pending)
                .meta("delayed", sizes.delayed)
                .meta("reserved", sizes.reserved);
            if sizes.pending > self.max_pending {
                return CheckOutcome::warning("queue pending depth is above the threshold")
                    .meta("queue", &self.queue)
                    .meta("pending", sizes.pending)
                    .meta("max_pending", self.max_pending);
            }
            if self.max_age_seconds > 0 {
                if let Some(oldest) = sizes.oldest_pending {
                    let age = now() - oldest.as_second();
                    if age > self.max_age_seconds {
                        return CheckOutcome::warning(
                            "oldest pending job is older than the threshold",
                        )
                        .meta("queue", &self.queue)
                        .meta("pending", sizes.pending)
                        .meta("oldest_age_seconds", age)
                        .meta("max_age_seconds", self.max_age_seconds);
                    }
                }
            }
            outcome
        })
    }
}
