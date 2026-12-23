//! The entry point and the recording buffer: [`Pulse`].

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::aggregates::{now, Aggregates, PendingEntry, Summary};
use crate::config::PulseConfig;
use crate::dashboard::DashboardAuth;
#[cfg(feature = "queues")]
use crate::failed_jobs::FailedJobs;
#[cfg(feature = "queues")]
use crate::job_metrics::JobMetrics;
use crate::recorders::Servers;
#[cfg(feature = "queries")]
use crate::recorders::SlowQueries;
#[cfg(feature = "requests")]
use crate::recorders::{Exceptions, SlowRoutes, Usage};
#[cfg(feature = "queues")]
use crate::recorders::{Queues, SlowJobs};
#[cfg(feature = "schedule")]
use crate::scheduled_tasks::ScheduledTasks;
#[cfg(feature = "queues")]
use crate::supervisors::Supervisors;

struct Inner {
    config: PulseConfig,
    buffer: Mutex<Vec<PendingEntry>>,
    dropped: AtomicU64,
    last_flush: AtomicI64,
    sampled: AtomicU64,
    #[cfg(feature = "queues")]
    queue_manager: Mutex<Option<Arc<laravel::queue::QueueManager>>>,
}

/// Application performance recording for one application.
///
/// Resolve it from the container after registering
/// [`PulseServiceProvider`](crate::PulseServiceProvider), attach
/// the `record_pulse` middleware to the
/// routes you want measured, and take the recorder or card you
/// need. Each signal is its own type; this struct holds the
/// shared configuration and buffer.
///
/// Recording is fail-open and bounded: recorders push sanitized
/// entries into a capped in-memory buffer and never touch the
/// database on the request path. A background loop the provider
/// starts flushes on the configured interval; dashboard reads and
/// `flush` also flush on demand.
/// A full buffer drops entries and counts the loss instead of
/// blocking the application.
#[derive(Clone)]
pub struct Pulse {
    inner: Arc<Inner>,
}

impl Pulse {
    /// Build from configuration. The provider does this for the
    /// container; construct it directly in tests.
    #[must_use]
    pub fn new(config: PulseConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                buffer: Mutex::new(Vec::new()),
                dropped: AtomicU64::new(0),
                last_flush: AtomicI64::new(0),
                sampled: AtomicU64::new(0),
                #[cfg(feature = "queues")]
                queue_manager: Mutex::new(None),
            }),
        }
    }

    /// The configuration every recorder runs under. It holds the
    /// dashboard token; never serialize or log it.
    #[must_use]
    pub fn config(&self) -> &PulseConfig {
        &self.inner.config
    }

    /// Attach the framework queue manager for the queues card.
    /// The provider calls this at boot.
    pub fn set_queue_manager(&self, manager: Arc<laravel::queue::QueueManager>) {
        #[cfg(feature = "queues")]
        {
            *self
                .inner
                .queue_manager
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(manager);
        }
        #[cfg(not(feature = "queues"))]
        let _ = manager;
    }

    /// Push one entry into the buffer. Never blocks on I/O and
    /// never panics: a full buffer drops the entry and counts it.
    pub fn push(&self, kind: &'static str, key: String, duration_ms: i64) {
        if !self.inner.config.enabled {
            return;
        }
        let mut buffer = self
            .inner
            .buffer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if buffer.len() >= self.inner.config.buffer_capacity {
            self.inner.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // Defense in depth for direct callers: recorders already
        // sanitize, but a hand-pushed key still cannot carry
        // control characters or unbounded length into storage,
        // and a duration cannot overflow aggregate sums.
        let key: String = key.chars().filter(|c| !c.is_control()).collect();
        buffer.push(PendingEntry {
            kind,
            key: crate::sanitize::truncate(&key, crate::sanitize::MAX_KEY_CHARS),
            duration_ms: duration_ms.clamp(0, 86_400_000),
            at: now(),
        });
    }

    /// Entries dropped because the buffer was full, since boot.
    /// A rising count means flushes cannot keep up; raise the
    /// buffer or lower the sample rate.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.inner.dropped.load(Ordering::Relaxed)
    }

    /// Entries waiting in the buffer.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.inner
            .buffer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Whether this request is in the usage sample. Slow routes
    /// and exceptions bypass sampling and always record.
    #[must_use]
    pub fn in_sample(&self) -> bool {
        let rate = u64::from(self.inner.config.sample_rate);
        if rate >= 100 {
            return true;
        }
        let ticket = self.inner.sampled.fetch_add(1, Ordering::Relaxed) % 100;
        ticket < rate
    }

    /// Write buffered entries to storage. Returns how many were
    /// flushed.
    ///
    /// # Errors
    ///
    /// A framework error when the aggregates table cannot be
    /// written. The entries are lost; recording is best-effort by
    /// design and must never retry on the request path.
    pub async fn flush(&self) -> laravel::Result<usize> {
        let entries: Vec<PendingEntry> = {
            let mut buffer = self
                .inner
                .buffer
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *buffer)
        };
        self.inner.last_flush.store(now(), Ordering::Relaxed);
        if entries.is_empty() {
            return Ok(0);
        }
        let count = entries.len();
        self.aggregates().record(&entries).await?;
        Ok(count)
    }

    /// Flush when the configured interval has elapsed, swallowing
    /// and logging failures. For custom flush scheduling; the
    /// provider background loop covers the usual case.
    pub async fn flush_if_due(&self) {
        let due = now() - self.inner.last_flush.load(Ordering::Relaxed)
            >= self.inner.config.flush_seconds as i64;
        if due && self.buffered() > 0 {
            if let Err(error) = self.flush().await {
                log::warn!("pulse could not flush recorded entries: {error}");
            }
        }
    }

    /// The dashboard summary, flushing first so the cards include
    /// the current minute.
    ///
    /// # Errors
    ///
    /// A framework error when the aggregates table cannot be read.
    pub async fn summary(&self, window_seconds: i64) -> laravel::Result<Summary> {
        if let Err(error) = self.flush().await {
            log::warn!("pulse could not flush before summary: {error}");
        }
        self.aggregates().summary(window_seconds, 10).await
    }

    /// Aggregated storage.
    #[must_use]
    pub fn aggregates(&self) -> Aggregates {
        Aggregates::new(self.inner.config.clone())
    }

    /// Request usage recording.
    #[cfg(feature = "requests")]
    #[must_use]
    pub fn usage(&self) -> Usage {
        Usage::new(self.clone())
    }

    /// Slow route recording.
    #[cfg(feature = "requests")]
    #[must_use]
    pub fn slow_routes(&self) -> SlowRoutes {
        SlowRoutes::new(self.clone())
    }

    /// Slow query recording.
    #[cfg(feature = "queries")]
    #[must_use]
    pub fn slow_queries(&self) -> SlowQueries {
        SlowQueries::new(self.clone())
    }

    /// Slow job recording.
    #[cfg(feature = "queues")]
    #[must_use]
    pub fn slow_jobs(&self) -> SlowJobs {
        SlowJobs::new(self.clone())
    }

    /// Exception recording.
    #[cfg(feature = "requests")]
    #[must_use]
    pub fn exceptions(&self) -> Exceptions {
        Exceptions::new(self.clone())
    }

    /// Queue depths card.
    #[cfg(feature = "queues")]
    #[must_use]
    pub fn queues(&self) -> Queues {
        let manager = self
            .inner
            .queue_manager
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        Queues::new(self.inner.config.clone(), manager)
    }

    /// Job throughput and runtime metrics.
    #[cfg(feature = "queues")]
    #[must_use]
    pub fn job_metrics(&self) -> JobMetrics {
        JobMetrics::new(self.inner.config.clone())
    }

    /// Failed-job inspection, retry, and deletion.
    #[cfg(feature = "queues")]
    #[must_use]
    pub fn failed_jobs(&self) -> FailedJobs {
        FailedJobs::new(self.inner.config.clone())
    }

    /// An empty supervisor pool set to declare pools into.
    #[cfg(feature = "queues")]
    #[must_use]
    pub fn supervisors(&self) -> Supervisors {
        Supervisors::new()
    }

    /// Scheduled-task monitoring: registration, run recording,
    /// and missed/late status.
    #[cfg(feature = "schedule")]
    #[must_use]
    pub fn scheduled_tasks(&self) -> ScheduledTasks {
        ScheduledTasks::new(self.clone())
    }

    /// Server snapshot card.
    #[must_use]
    pub fn servers(&self) -> Servers {
        Servers::new()
    }

    /// Dashboard token authorization, for mounting your own
    /// dashboard handlers with the same check.
    #[must_use]
    pub fn dashboard_auth(&self) -> DashboardAuth {
        DashboardAuth::new(self.inner.config.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregates::kind;

    #[test]
    fn buffer_is_bounded_and_counts_drops() {
        let pulse = Pulse::new(PulseConfig {
            buffer_capacity: 2,
            ..PulseConfig::default()
        });
        for _ in 0..5 {
            pulse.push(kind::ROUTE, "GET /".to_owned(), 1);
        }
        assert_eq!(pulse.buffered(), 2);
        assert_eq!(pulse.dropped(), 3);
    }

    #[test]
    fn disabled_pulse_records_nothing() {
        let pulse = Pulse::new(PulseConfig {
            enabled: false,
            ..PulseConfig::default()
        });
        pulse.push(kind::ROUTE, "GET /".to_owned(), 1);
        assert_eq!(pulse.buffered(), 0);
    }

    #[test]
    fn sampling_keeps_the_configured_share() {
        let pulse = Pulse::new(PulseConfig {
            sample_rate: 10,
            ..PulseConfig::default()
        });
        let kept = (0..100).filter(|_| pulse.in_sample()).count();
        assert_eq!(kept, 10);
    }
}
