//! Job throughput and runtime metrics, aggregated per minute.
//!
//! The queue-operations half of pulse (the former rupirate-horizon):
//! every job attempt aggregated per minute, queue, job, and outcome.

use std::collections::BTreeMap;

use laravel::db;
use laravel::queue::events::JobProcessed;

use crate::aggregates::now;
use crate::config::PulseConfig;
use crate::sanitize::truncate;

/// One aggregated minute bucket, as stored.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, db::FromRow)]
pub struct JobMetricBucket {
    /// Minute start, Unix seconds.
    pub bucket_start: i64,
    /// Queue connection the jobs ran on.
    pub connection: String,
    /// Queue the jobs ran on.
    pub queue: String,
    /// Registered job name.
    pub job_name: String,
    /// Attempt outcome: succeeded, failed, retrying, released,
    /// deleted, debounced, or missing models.
    pub outcome: String,
    /// Attempts in this bucket.
    pub attempts: i64,
    /// Sum of attempt durations, milliseconds.
    pub total_duration_ms: i64,
    /// Longest attempt duration, milliseconds.
    pub max_duration_ms: i64,
}

/// Aggregated numbers for one queue or job over a window.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct QueueTotals {
    /// Attempts in the window.
    pub attempts: i64,
    /// Attempts that succeeded.
    pub succeeded: i64,
    /// Attempts that failed for good.
    pub failed: i64,
    /// Attempts that failed and will retry.
    pub retrying: i64,
    /// Mean attempt duration, milliseconds.
    pub average_duration_ms: f64,
    /// Longest attempt duration, milliseconds.
    pub max_duration_ms: i64,
    /// Share of attempts that failed for good, 0.0 to 1.0.
    pub failure_rate: f64,
}

/// A queue-metrics summary over a window.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct QueueSummary {
    /// Window start, Unix seconds.
    pub since: i64,
    /// Totals across every queue and job.
    pub totals: QueueTotals,
    /// Totals per `connection:queue`.
    pub queues: BTreeMap<String, QueueTotals>,
    /// Totals per job name.
    pub jobs: BTreeMap<String, QueueTotals>,
    /// Attempts per minute bucket, oldest first, for charting.
    pub throughput: Vec<ThroughputPoint>,
    /// When each queue last recorded an attempt, Unix seconds.
    /// This is the honest worker signal the framework exposes:
    /// there is no worker registry to read, so recent activity is
    /// reported as activity, not dressed up as worker state.
    pub last_activity: BTreeMap<String, i64>,
}

/// Attempts in one minute.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ThroughputPoint {
    /// Minute start, Unix seconds.
    pub bucket_start: i64,
    /// Attempts in that minute.
    pub attempts: i64,
    /// Attempts that failed for good in that minute.
    pub failed: i64,
}

/// Recording job attempts and reading them back aggregated.
///
/// Reach it through [`Pulse::job_metrics`](crate::Pulse::job_metrics).
///
/// Reach it through [`Pulse::job_metrics`](crate::Pulse::job_metrics).
///
/// The provider registers a listener on the framework's
/// `JobProcessed` event, which every worker attempt dispatches with
/// its outcome and duration. Recording aggregates into one row per
/// minute, queue, job, and outcome, so storage is bounded by queues
/// times jobs times minutes kept, never by jobs run. A recording
/// failure is logged and swallowed: monitoring must never fail the
/// job it monitors.
#[derive(Clone)]
pub struct JobMetrics {
    config: PulseConfig,
}

impl JobMetrics {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: PulseConfig) -> Self {
        Self { config }
    }

    /// Record one processed attempt. Called by the provider's event
    /// listener; call it directly to record attempts from a custom
    /// worker.
    ///
    /// # Errors
    ///
    /// A framework error when the metrics table cannot be written.
    /// The listener logs and swallows it.
    pub async fn record(&self, event: &JobProcessed) -> laravel::Result<()> {
        if !self.config.enabled || !self.config.queue_recording_enabled {
            return Ok(());
        }
        let duration_ms = i64::try_from(event.duration.as_millis()).unwrap_or(i64::MAX);
        self.record_attempt(
            &event.job.connection,
            &event.job.queue,
            &event.job.name,
            &event.outcome.to_string(),
            duration_ms,
            now(),
        )
        .await
    }

    /// Record one attempt with explicit fields and time, for custom
    /// workers and tests. Names are truncated to 255 characters so a
    /// pathological job name cannot bloat the table.
    ///
    /// # Errors
    ///
    /// A framework error when the metrics table cannot be written.
    pub async fn record_attempt(
        &self,
        connection: &str,
        queue: &str,
        job_name: &str,
        outcome: &str,
        duration_ms: i64,
        at_unix_seconds: i64,
    ) -> laravel::Result<()> {
        if !self.config.enabled || !self.config.queue_recording_enabled {
            return Ok(());
        }
        let bucket = at_unix_seconds - at_unix_seconds.rem_euclid(60);
        let connection = truncate(connection, 255);
        let queue = truncate(queue, 255);
        let job_name = truncate(job_name, 255);
        let outcome = truncate(outcome, 64);
        let duration_ms = duration_ms.max(0);

        if self
            .increment(
                bucket,
                &connection,
                &queue,
                &job_name,
                &outcome,
                duration_ms,
            )
            .await?
            > 0
        {
            return Ok(());
        }
        let inserted = db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO pulse_job_metrics (bucket_start, connection, queue, job_name, outcome, attempts, total_duration_ms, max_duration_ms, created_at, updated_at) VALUES ({bucket}, {connection}, {queue}, {job_name}, {outcome}, 1, {duration_ms}, {duration_ms}, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
            )
            .insert()
            .await
        })
        .await;
        match inserted {
            Ok(_) => Ok(()),
            // Another worker created the bucket first; increment it.
            Err(_) => self
                .increment(
                    bucket,
                    &connection,
                    &queue,
                    &job_name,
                    &outcome,
                    duration_ms,
                )
                .await
                .map(|_| ()),
        }
    }

    async fn increment(
        &self,
        bucket: i64,
        connection: &str,
        queue: &str,
        job_name: &str,
        outcome: &str,
        duration_ms: i64,
    ) -> laravel::Result<u64> {
        // Transaction-wrapped: a relative increment must not
        // double-count on lost-connection retry.
        db::transaction(async |tx| {
            db::query!(
                tx,
                "UPDATE pulse_job_metrics SET attempts = attempts + 1, total_duration_ms = total_duration_ms + {duration_ms}, max_duration_ms = CASE WHEN max_duration_ms < {duration_ms} THEN {duration_ms} ELSE max_duration_ms END, updated_at = CURRENT_TIMESTAMP WHERE bucket_start = {bucket} AND connection = {connection} AND queue = {queue} AND job_name = {job_name} AND outcome = {outcome}"
            )
            .update()
            .await
        })
        .await
    }

    /// Buckets since `since_unix_seconds`, oldest first, capped so a
    /// dashboard request cannot load unbounded history.
    ///
    /// # Errors
    ///
    /// A framework error when the metrics table cannot be read.
    pub async fn buckets(&self, since_unix_seconds: i64) -> laravel::Result<Vec<JobMetricBucket>> {
        let limit = 10_000i64;
        db::query!(
            "SELECT bucket_start, connection, queue, job_name, outcome, attempts, total_duration_ms, max_duration_ms FROM pulse_job_metrics WHERE bucket_start >= {since_unix_seconds} ORDER BY bucket_start ASC LIMIT {limit}"
        )
        .select_as::<JobMetricBucket>()
        .await
    }

    /// The summary for the last `window_seconds`, at most 31 days.
    ///
    /// # Errors
    ///
    /// A framework error when the metrics table cannot be read.
    pub async fn summary(&self, window_seconds: i64) -> laravel::Result<QueueSummary> {
        let window = window_seconds.clamp(60, 31 * 86_400);
        let since = now() - window;
        Ok(summarize_queue_metrics(since, &self.buckets(since).await?))
    }

    /// Delete buckets older than the configured retention. Returns
    /// rows removed. Run by `pulse:prune`; schedule it daily.
    ///
    /// # Errors
    ///
    /// A framework error when the metrics table cannot be written.
    pub async fn prune(&self) -> laravel::Result<u64> {
        let cutoff = now() - i64::from(self.config.retention_days) * 86_400;
        db::query!("DELETE FROM pulse_job_metrics WHERE bucket_start < {cutoff}")
            .delete()
            .await
    }
}

/// Aggregate buckets into a summary. Pure, so the arithmetic is
/// testable without a database.
#[must_use]
pub fn summarize_queue_metrics(since: i64, buckets: &[JobMetricBucket]) -> QueueSummary {
    let mut totals = QueueTotals::default();
    let mut queues: BTreeMap<String, QueueTotals> = BTreeMap::new();
    let mut jobs: BTreeMap<String, QueueTotals> = BTreeMap::new();
    let mut throughput: BTreeMap<i64, ThroughputPoint> = BTreeMap::new();
    let mut last_activity: BTreeMap<String, i64> = BTreeMap::new();
    let mut total_duration = 0i64;

    for bucket in buckets {
        let queue_key = format!("{}:{}", bucket.connection, bucket.queue);
        accumulate(&mut totals, bucket);
        accumulate(queues.entry(queue_key.clone()).or_default(), bucket);
        accumulate(jobs.entry(bucket.job_name.clone()).or_default(), bucket);
        total_duration += bucket.total_duration_ms;
        let point = throughput
            .entry(bucket.bucket_start)
            .or_insert(ThroughputPoint {
                bucket_start: bucket.bucket_start,
                attempts: 0,
                failed: 0,
            });
        point.attempts += bucket.attempts;
        if bucket.outcome == "failed" {
            point.failed += bucket.attempts;
        }
        let last = last_activity
            .entry(queue_key)
            .or_insert(bucket.bucket_start);
        *last = (*last).max(bucket.bucket_start);
    }

    finish(&mut totals, total_duration);
    for (key, queue_totals) in &mut queues {
        let duration: i64 = buckets
            .iter()
            .filter(|b| format!("{}:{}", b.connection, b.queue) == *key)
            .map(|b| b.total_duration_ms)
            .sum();
        finish(queue_totals, duration);
    }
    for (name, job_totals) in &mut jobs {
        let duration: i64 = buckets
            .iter()
            .filter(|b| &b.job_name == name)
            .map(|b| b.total_duration_ms)
            .sum();
        finish(job_totals, duration);
    }

    QueueSummary {
        since,
        totals,
        queues,
        jobs,
        throughput: throughput.into_values().collect(),
        last_activity,
    }
}

fn accumulate(totals: &mut QueueTotals, bucket: &JobMetricBucket) {
    totals.attempts += bucket.attempts;
    match bucket.outcome.as_str() {
        "succeeded" => totals.succeeded += bucket.attempts,
        "failed" => totals.failed += bucket.attempts,
        "retrying" => totals.retrying += bucket.attempts,
        _ => {}
    }
    totals.max_duration_ms = totals.max_duration_ms.max(bucket.max_duration_ms);
}

fn finish(totals: &mut QueueTotals, total_duration_ms: i64) {
    if totals.attempts > 0 {
        totals.average_duration_ms = total_duration_ms as f64 / totals.attempts as f64;
        totals.failure_rate = totals.failed as f64 / totals.attempts as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(queue: &str, job: &str, outcome: &str, attempts: i64, at: i64) -> JobMetricBucket {
        JobMetricBucket {
            bucket_start: at,
            connection: "database".to_owned(),
            queue: queue.to_owned(),
            job_name: job.to_owned(),
            outcome: outcome.to_owned(),
            attempts,
            total_duration_ms: attempts * 100,
            max_duration_ms: 250,
        }
    }

    #[test]
    fn summary_aggregates_queues_jobs_and_throughput() {
        let buckets = vec![
            bucket("emails", "SendInvoice", "succeeded", 90, 1_700_000_040),
            bucket("emails", "SendInvoice", "failed", 10, 1_700_000_040),
            bucket("default", "ResizeImage", "succeeded", 50, 1_700_000_100),
        ];
        let summary = summarize_queue_metrics(1_700_000_000, &buckets);
        assert_eq!(summary.totals.attempts, 150);
        assert_eq!(summary.totals.failed, 10);
        assert!((summary.totals.failure_rate - 10.0 / 150.0).abs() < 1e-9);
        assert_eq!(summary.queues["database:emails"].attempts, 100);
        assert_eq!(summary.jobs["ResizeImage"].succeeded, 50);
        assert_eq!(summary.throughput.len(), 2);
        assert_eq!(summary.throughput[0].failed, 10);
        assert_eq!(summary.last_activity["database:default"], 1_700_000_100);
    }
}
