//! Stored result history in `health_check_results`.

use std::collections::BTreeMap;

use laravel::db;

use crate::config::HealthConfig;
use crate::report::{now, HealthReport, Status};
use crate::sanitize::sanitize_message;

/// One stored result row.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, db::FromRow)]
pub struct StoredResult {
    /// When the run finished, Unix seconds.
    pub checked_at: i64,
    /// The check name.
    pub name: String,
    /// `ok`, `warning`, or `failed`.
    pub status: String,
    /// The sanitized message, when there was one.
    pub message: Option<String>,
    /// How long the check ran, milliseconds.
    pub duration_ms: i64,
}

impl StoredResult {
    /// The status as a [`Status`]; unknown values read as failed.
    #[must_use]
    pub fn status(&self) -> Status {
        Status::parse(&self.status)
    }
}

/// Recording reports and reading history back.
///
/// Storage is bounded by checks times runs kept: one row per
/// check per recorded run, messages already sanitized and
/// truncated by the runner, metadata not stored at all. Prune on
/// a schedule with `health:prune`.
#[derive(Clone)]
pub struct Results {
    config: HealthConfig,
}

impl Results {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: HealthConfig) -> Self {
        Self { config }
    }

    /// Store one report. A no-op when result storage is disabled.
    ///
    /// # Errors
    ///
    /// A framework error when the results table cannot be written.
    pub async fn record(&self, report: &HealthReport) -> laravel::Result<()> {
        if !self.config.store_results {
            return Ok(());
        }
        // One transaction for the whole report: atomic, and a
        // lost-connection retry cannot duplicate result rows
        // (which would skew failure counts and uptime ratios).
        let checked_at = report.checked_at;
        let rows: Vec<(String, &'static str, Option<String>, i64)> = report
            .results
            .iter()
            .map(|result| {
                (
                    result.name.clone(),
                    result.status.as_str(),
                    // Sanitize again at storage: a hand-built
                    // report must not smuggle an unsanitized
                    // message into history.
                    result.message.as_deref().map(sanitize_message),
                    result.duration_ms,
                )
            })
            .collect();
        db::transaction(async move |tx| {
            for (name, status, message, duration_ms) in rows {
                db::query!(
                    tx,
                    "INSERT INTO health_check_results (checked_at, name, status, message, duration_ms, created_at, updated_at) VALUES ({checked_at}, {name}, {status}, {message}, {duration_ms}, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
                )
                .insert()
                .await?;
            }
            Ok(())
        })
        .await
    }

    /// The most recent stored result per check name.
    ///
    /// # Errors
    ///
    /// A framework error when the results table cannot be read.
    pub async fn latest(&self) -> laravel::Result<BTreeMap<String, StoredResult>> {
        let limit = 1000i64;
        let rows = db::query!(
            "SELECT checked_at, name, status, message, duration_ms FROM health_check_results AS r WHERE r.checked_at = (SELECT MAX(checked_at) FROM health_check_results WHERE name = r.name) ORDER BY r.checked_at DESC, r.id DESC LIMIT {limit}"
        )
        .select_as::<StoredResult>()
        .await?;
        let mut latest: BTreeMap<String, StoredResult> = BTreeMap::new();
        for row in rows {
            latest.entry(row.name.clone()).or_insert(row);
        }
        Ok(latest)
    }

    /// Recent history for one check, newest first, capped.
    ///
    /// # Errors
    ///
    /// A framework error when the results table cannot be read.
    pub async fn history(&self, name: &str, limit: u64) -> laravel::Result<Vec<StoredResult>> {
        let limit = limit.clamp(1, 1000) as i64;
        db::query!(
            "SELECT checked_at, name, status, message, duration_ms FROM health_check_results WHERE name = {name} ORDER BY checked_at DESC, id DESC LIMIT {limit}"
        )
        .select_as::<StoredResult>()
        .await
    }

    /// How many stored runs of one check failed since a time. The
    /// uptime-ratio input: failures over runs in a window.
    ///
    /// # Errors
    ///
    /// A framework error when the results table cannot be read.
    pub async fn failure_count(&self, name: &str, since_unix_seconds: i64) -> laravel::Result<i64> {
        let rows: Vec<(i64,)> = db::query!(
            "SELECT COUNT(*) FROM health_check_results WHERE name = {name} AND status = 'failed' AND checked_at >= {since_unix_seconds}"
        )
        .select_as()
        .await?;
        Ok(rows.first().map_or(0, |row| row.0))
    }

    /// Delete results older than the configured retention. Returns
    /// rows removed.
    ///
    /// # Errors
    ///
    /// A framework error when the results table cannot be written.
    pub async fn prune(&self) -> laravel::Result<u64> {
        let cutoff = now() - i64::from(self.config.retention_days) * 86_400;
        db::query!("DELETE FROM health_check_results WHERE checked_at < {cutoff}")
            .delete()
            .await
    }
}
