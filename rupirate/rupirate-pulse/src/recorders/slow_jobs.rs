//! Slow job recording from the framework job events.

use laravel::queue::events::JobProcessed;

use crate::aggregates::kind;
use crate::pulse::Pulse;
use crate::sanitize::sanitize_text;

/// Slow job attempts, by job name.
///
/// The provider listens to the framework `JobProcessed` event,
/// which every worker attempt dispatches with its duration. Only
/// attempts at or above the threshold record. This is the slow
/// tail; every attempt's throughput and outcome record through
/// [`JobMetrics`](crate::JobMetrics) from the same event.
#[derive(Clone)]
pub struct SlowJobs {
    pulse: Pulse,
}

impl SlowJobs {
    /// Build over a pulse instance.
    #[must_use]
    pub fn new(pulse: Pulse) -> Self {
        Self { pulse }
    }

    /// Record one processed attempt when it is slow enough.
    pub fn record(&self, event: &JobProcessed) {
        let duration_ms = i64::try_from(event.duration.as_millis()).unwrap_or(i64::MAX);
        self.record_attempt(&event.job.name, duration_ms);
    }

    /// Record one attempt with explicit fields, for custom
    /// workers and tests.
    pub fn record_attempt(&self, job_name: &str, duration_ms: i64) {
        if duration_ms < self.pulse.config().slow_job_ms {
            return;
        }
        self.pulse
            .push(kind::SLOW_JOB, sanitize_text(job_name), duration_ms);
    }
}
