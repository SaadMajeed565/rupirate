//! Aggregated storage in `pulse_aggregates`.
//!
//! One row per minute, kind, and key, incremented at flush time.
//! Storage is bounded by distinct keys times minutes kept, never
//! by requests served. Keys arrive already sanitized: normalized
//! paths, SQL fingerprints, truncated names.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::db;

use crate::config::PulseConfig;

/// The recorded signal kinds.
pub mod kind {
    /// Every sampled request, by method and normalized path.
    pub const ROUTE: &str = "route";
    /// Requests at or above the slow-route threshold.
    pub const SLOW_ROUTE: &str = "slow_route";
    /// Queries at or above the slow-query threshold, by SQL
    /// fingerprint.
    pub const SLOW_QUERY: &str = "slow_query";
    /// Job attempts at or above the slow-job threshold.
    pub const SLOW_JOB: &str = "slow_job";
    /// 5xx responses and explicitly recorded exceptions.
    pub const EXCEPTION: &str = "exception";
    /// Finished scheduled-task runs, by task name.
    pub const SCHEDULED_TASK: &str = "scheduled_task";
    /// Finished scheduled-task runs that failed, by task name.
    pub const SCHEDULED_TASK_FAILED: &str = "scheduled_task_failed";
}

/// One entry waiting in the buffer or being flushed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEntry {
    /// Signal kind, one of [`kind`].
    pub kind: &'static str,
    /// Sanitized aggregation key.
    pub key: String,
    /// Duration in milliseconds; zero for count-only signals.
    pub duration_ms: i64,
    /// When it happened, Unix seconds.
    pub at: i64,
}

/// One aggregated minute bucket, as stored.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, db::FromRow)]
pub struct AggregateBucket {
    /// Minute start, Unix seconds.
    pub bucket_start: i64,
    /// Signal kind.
    pub kind: String,
    /// Sanitized aggregation key.
    pub entry_key: String,
    /// Occurrences in this bucket.
    pub count: i64,
    /// Sum of durations, milliseconds.
    pub total_duration_ms: i64,
    /// Longest duration, milliseconds.
    pub max_duration_ms: i64,
}

/// One key's totals over a window, for a dashboard card.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct KeyTotals {
    /// The sanitized key.
    pub key: String,
    /// Occurrences in the window.
    pub count: i64,
    /// Mean duration, milliseconds.
    pub average_duration_ms: f64,
    /// Longest duration, milliseconds.
    pub max_duration_ms: i64,
}

/// The dashboard summary over a window: one card per signal.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Summary {
    /// Window start, Unix seconds.
    pub since: i64,
    /// Busiest routes by request count.
    pub routes: Vec<KeyTotals>,
    /// Slow routes by longest duration.
    pub slow_routes: Vec<KeyTotals>,
    /// Slow queries by longest duration.
    pub slow_queries: Vec<KeyTotals>,
    /// Slow jobs by longest duration.
    pub slow_jobs: Vec<KeyTotals>,
    /// Exceptions by count.
    pub exceptions: Vec<KeyTotals>,
    /// Scheduled tasks by longest run.
    pub scheduled_tasks: Vec<KeyTotals>,
    /// Failed scheduled tasks by count.
    pub scheduled_task_failures: Vec<KeyTotals>,
    /// Total sampled requests in the window.
    pub total_requests: i64,
    /// Total exceptions in the window.
    pub total_exceptions: i64,
}

/// Writing aggregates and reading summaries back.
#[derive(Clone)]
pub struct Aggregates {
    config: PulseConfig,
}

impl Aggregates {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: PulseConfig) -> Self {
        Self { config }
    }

    /// Flush buffered entries, aggregated in memory first so one
    /// flush costs one upsert per distinct bucket, kind, and key.
    ///
    /// # Errors
    ///
    /// A framework error when the aggregates table cannot be
    /// written. Callers on the request path log and swallow it:
    /// recording must never break the application.
    pub async fn record(&self, entries: &[PendingEntry]) -> laravel::Result<()> {
        let mut grouped: BTreeMap<(i64, &'static str, String), (i64, i64, i64)> = BTreeMap::new();
        // Cap distinct keys per flush: hostile traffic minting
        // unique normalized paths cannot turn one flush into
        // unbounded rows. Excess entries drop with a log line.
        const MAX_DISTINCT_KEYS_PER_FLUSH: usize = 1024;
        let mut dropped = 0usize;
        for entry in entries {
            let bucket = entry.at - entry.at.rem_euclid(60);
            let key: String = entry.key.chars().filter(|c| !c.is_control()).collect();
            let key = crate::sanitize::truncate(&key, crate::sanitize::MAX_KEY_CHARS);
            let group = (bucket, entry.kind, key);
            if !grouped.contains_key(&group) && grouped.len() >= MAX_DISTINCT_KEYS_PER_FLUSH {
                dropped += 1;
                continue;
            }
            let duration = entry.duration_ms.clamp(0, 86_400_000);
            let slot = grouped.entry(group).or_insert((0, 0, 0));
            slot.0 = slot.0.saturating_add(1);
            slot.1 = slot.1.saturating_add(duration);
            slot.2 = slot.2.max(duration);
        }
        if dropped > 0 {
            log::warn!("pulse dropped {dropped} entries past the per-flush key cap");
        }
        for ((bucket, kind, key), (count, total, max)) in grouped {
            self.upsert(bucket, kind, &key, count, total, max).await?;
        }
        Ok(())
    }

    async fn upsert(
        &self,
        bucket: i64,
        kind: &str,
        key: &str,
        count: i64,
        total: i64,
        max: i64,
    ) -> laravel::Result<()> {
        if self.increment(bucket, kind, key, count, total, max).await? > 0 {
            return Ok(());
        }
        // Transaction-wrapped writes: relative increments and
        // the insert must not double-apply on lost-connection
        // retry.
        let inserted = db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO pulse_aggregates (bucket_start, kind, entry_key, count, total_duration_ms, max_duration_ms, created_at, updated_at) VALUES ({bucket}, {kind}, {key}, {count}, {total}, {max}, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
            )
            .insert()
            .await
        })
        .await;
        match inserted {
            Ok(_) => Ok(()),
            // Another process created the bucket first. When the
            // retry updates nothing, the insert failed for a real
            // reason (a missing table, say) and that error stands:
            // recording must not report success it did not achieve.
            Err(error) => {
                if self.increment(bucket, kind, key, count, total, max).await? > 0 {
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }
    }

    async fn increment(
        &self,
        bucket: i64,
        kind: &str,
        key: &str,
        count: i64,
        total: i64,
        max: i64,
    ) -> laravel::Result<u64> {
        db::transaction(async |tx| {
            db::query!(
                tx,
                "UPDATE pulse_aggregates SET count = count + {count}, total_duration_ms = total_duration_ms + {total}, max_duration_ms = CASE WHEN max_duration_ms < {max} THEN {max} ELSE max_duration_ms END, updated_at = CURRENT_TIMESTAMP WHERE bucket_start = {bucket} AND kind = {kind} AND entry_key = {key}"
            )
            .update()
            .await
        })
        .await
    }

    /// Buckets since a time, newest first, capped so a dashboard
    /// request cannot load unbounded history. The cap keeps the
    /// most recent buckets, so summaries stay current.
    ///
    /// # Errors
    ///
    /// A framework error when the aggregates table cannot be read.
    pub async fn buckets(&self, since_unix_seconds: i64) -> laravel::Result<Vec<AggregateBucket>> {
        let limit = 20_000i64;
        db::query!(
            "SELECT bucket_start, kind, entry_key, count, total_duration_ms, max_duration_ms FROM pulse_aggregates WHERE bucket_start >= {since_unix_seconds} ORDER BY bucket_start DESC LIMIT {limit}"
        )
        .select_as::<AggregateBucket>()
        .await
    }

    /// The summary for the last `window_seconds`, at most 31
    /// days. Each card holds at most `per_card` keys.
    ///
    /// # Errors
    ///
    /// A framework error when the aggregates table cannot be read.
    pub async fn summary(&self, window_seconds: i64, per_card: usize) -> laravel::Result<Summary> {
        let window = window_seconds.clamp(60, 31 * 86_400);
        let since = now() - window;
        Ok(summarize(since, &self.buckets(since).await?, per_card))
    }

    /// Delete buckets older than the configured retention.
    /// Returns rows removed.
    ///
    /// # Errors
    ///
    /// A framework error when the aggregates table cannot be
    /// written.
    pub async fn prune(&self) -> laravel::Result<u64> {
        let cutoff = now() - i64::from(self.config.retention_days) * 86_400;
        db::query!("DELETE FROM pulse_aggregates WHERE bucket_start < {cutoff}")
            .delete()
            .await
    }
}

/// Aggregate buckets into dashboard cards. Pure, so the ranking
/// is testable without a database.
#[must_use]
pub fn summarize(since: i64, buckets: &[AggregateBucket], per_card: usize) -> Summary {
    let per_card = per_card.clamp(1, 100);
    let mut by_kind: BTreeMap<&str, BTreeMap<&str, (i64, i64, i64)>> = BTreeMap::new();
    for bucket in buckets {
        let slot = by_kind
            .entry(bucket.kind.as_str())
            .or_default()
            .entry(bucket.entry_key.as_str())
            .or_insert((0, 0, 0));
        slot.0 += bucket.count;
        slot.1 += bucket.total_duration_ms;
        slot.2 = slot.2.max(bucket.max_duration_ms);
    }
    let card = |kind: &str, by_duration: bool| -> Vec<KeyTotals> {
        let mut totals: Vec<KeyTotals> = by_kind
            .get(kind)
            .map(|keys| {
                keys.iter()
                    .map(|(key, (count, total, max))| KeyTotals {
                        key: (*key).to_owned(),
                        count: *count,
                        average_duration_ms: if *count > 0 {
                            *total as f64 / *count as f64
                        } else {
                            0.0
                        },
                        max_duration_ms: *max,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if by_duration {
            totals.sort_by_key(|a| std::cmp::Reverse(a.max_duration_ms));
        } else {
            totals.sort_by_key(|a| std::cmp::Reverse(a.count));
        }
        totals.truncate(per_card);
        totals
    };
    let total = |kind: &str| -> i64 {
        by_kind
            .get(kind)
            .map(|keys| keys.values().map(|(count, _, _)| count).sum())
            .unwrap_or(0)
    };
    Summary {
        since,
        routes: card(kind::ROUTE, false),
        slow_routes: card(kind::SLOW_ROUTE, true),
        slow_queries: card(kind::SLOW_QUERY, true),
        slow_jobs: card(kind::SLOW_JOB, true),
        exceptions: card(kind::EXCEPTION, false),
        scheduled_tasks: card(kind::SCHEDULED_TASK, true),
        scheduled_task_failures: card(kind::SCHEDULED_TASK_FAILED, false),
        total_requests: total(kind::ROUTE),
        total_exceptions: total(kind::EXCEPTION),
    }
}

/// The current Unix time in seconds.
#[must_use]
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(kind: &str, key: &str, count: i64, total: i64, max: i64) -> AggregateBucket {
        AggregateBucket {
            bucket_start: 1_700_000_040,
            kind: kind.to_owned(),
            entry_key: key.to_owned(),
            count,
            total_duration_ms: total,
            max_duration_ms: max,
        }
    }

    #[test]
    fn summary_ranks_cards_and_totals() {
        let buckets = vec![
            bucket(kind::ROUTE, "GET /", 100, 5_000, 200),
            bucket(kind::ROUTE, "GET /checkout", 10, 20_000, 3_000),
            bucket(kind::SLOW_QUERY, "SELECT ?", 3, 9_000, 4_000),
            bucket(kind::EXCEPTION, "GET /checkout 500", 2, 0, 0),
        ];
        let summary = summarize(0, &buckets, 10);
        assert_eq!(summary.total_requests, 110);
        assert_eq!(summary.total_exceptions, 2);
        assert_eq!(summary.routes[0].key, "GET /");
        assert_eq!(summary.slow_queries[0].max_duration_ms, 4_000);
        assert!((summary.routes[1].average_duration_ms - 2_000.0).abs() < 1e-9);
    }
}
