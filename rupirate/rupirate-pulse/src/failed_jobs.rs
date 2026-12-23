//! Inspecting, retrying, and deleting failed jobs.

use laravel::db::{self, col};
use laravel::time::Timestamp;

use crate::config::PulseConfig;
use crate::error::PulseError;

/// One failed job, safe to show an operator.
///
/// The payload is never included. Job payloads routinely carry
/// personal data and secrets, so the dashboard shows the job name
/// and the shape of its data, keys and value types only. The error
/// is truncated to the configured preview length. The full payload
/// and error stay in the table, where `queue:failed` and your
/// database tools can reach them under your own access control.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FailedJob {
    /// The job ID, as `queue:retry` takes it.
    pub id: String,
    /// Queue connection the job failed on.
    pub connection: String,
    /// Queue the job failed on.
    pub queue: String,
    /// Registered job name from the payload, when it parses.
    pub job_name: Option<String>,
    /// Display name from the payload, when present.
    pub display_name: Option<String>,
    /// Payload data shape: key to value type, never values.
    pub data_shape: Vec<(String, String)>,
    /// Truncated error text.
    pub error_preview: String,
    /// Whether the error was truncated for display.
    pub error_truncated: bool,
    /// When the job failed, Unix seconds.
    pub failed_at: i64,
    /// Whether this job may be retried from pulse.
    pub retryable: bool,
}

#[derive(Debug, Clone, db::FromRow)]
struct FailedRow {
    job_id: String,
    connection: String,
    queue: String,
    payload: String,
    error: String,
    failed_at: Timestamp,
}

/// Failed-job inspection and actions over the framework's
/// failed-jobs table.
///
/// Reach it through [`Pulse::failed_jobs`](crate::Pulse::failed_jobs).
///
/// The framework keeps failed jobs in a database table but exposes
/// no public reader: `QueueManager::failed` is crate-private, and
/// `queue:failed` / `queue:retry` / `queue:forget` are console
/// commands. Pulse reads the same table the framework writes,
/// with the table name configurable and identifier-checked, and
/// never shows payload values.
#[derive(Clone)]
pub struct FailedJobs {
    config: PulseConfig,
}

impl FailedJobs {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: PulseConfig) -> Self {
        Self { config }
    }

    fn table(&self) -> db::Builder {
        db::table(self.config.failed_jobs_table.clone())
    }

    /// Failed jobs, newest first. `limit` is clamped to 1..=100 so
    /// a dashboard request cannot load the whole table.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be read, including
    /// when the application discards failed jobs and the table does
    /// not exist.
    pub async fn list(&self, limit: u64, offset: u64) -> laravel::Result<Vec<FailedJob>> {
        let rows: Vec<FailedRow> = self
            .table()
            .select([
                "job_id",
                "connection",
                "queue",
                "payload",
                "error",
                "failed_at",
            ])
            .order_by(col("id").desc())
            .limit(limit.clamp(1, 100))
            .offset(offset.min(100_000))
            .get()
            .await?;
        Ok(rows.into_iter().map(|row| self.present(row)).collect())
    }

    /// How many failed jobs are stored.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be read.
    pub async fn count(&self) -> laravel::Result<u64> {
        self.table().count().await
    }

    /// One failed job by ID.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be read.
    pub async fn find(&self, id: &str) -> laravel::Result<Option<FailedJob>> {
        Ok(self.find_row(id).await?.map(|row| self.present(row)))
    }

    async fn find_row(&self, id: &str) -> laravel::Result<Option<FailedRow>> {
        if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return Ok(None);
        }
        self.table()
            .select([
                "job_id",
                "connection",
                "queue",
                "payload",
                "error",
                "failed_at",
            ])
            .filter(col("job_id").eq(id.to_owned()))
            .use_write_connection()
            .first()
            .await
    }

    /// Delete one failed job. Returns whether a row was removed.
    /// Deleting is final; the payload goes with it.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written.
    pub async fn forget(&self, id: &str) -> laravel::Result<bool> {
        if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return Ok(false);
        }
        Ok(self
            .table()
            .filter(col("job_id").eq(id.to_owned()))
            .delete()
            .await?
            > 0)
    }

    /// Retry one failed job: claim (delete) the failed row,
    /// then insert its payload back into the jobs table.
    ///
    /// Retry is opt-in and narrow by design. The framework exposes
    /// no public requeue, so pulse only retries when
    /// `PULSE_RETRY_CONNECTION` names the connection the job
    /// failed on and that connection is a database connection using
    /// `PULSE_JOBS_TABLE`. The payload is reinserted unchanged,
    /// with attempts reset, exactly as stored; unlike
    /// `queue:retry`, the dispatch timestamp and deduplication ID
    /// inside the payload are not refreshed, because the payload
    /// format is the framework's private shape. For every other
    /// driver, use `queue:retry`.
    ///
    /// # Errors
    ///
    /// [`PulseError::FailedJobNotFound`] for an unknown ID,
    /// [`PulseError::RetryNotAllowed`] when retry is disabled or
    /// the connection does not match, or a framework error.
    pub async fn retry(&self, id: &str) -> laravel::Result<()> {
        let row = self
            .find_row(id)
            .await?
            .ok_or_else(|| PulseError::FailedJobNotFound.into_laravel_error())?;
        if self.config.retry_connection.is_empty() || row.connection != self.config.retry_connection
        {
            return Err(PulseError::RetryNotAllowed.into_laravel_error());
        }
        // Claim-delete and jobs-insert in ONE transaction: a
        // lost connection mid-retry (Laravel Rust 0.5 retries
        // writes outside transactions) must not queue the job
        // twice or lose it, and a failed insert rolls the claim
        // back instead of needing a restore insert. Note: the
        // raw reinsert does not acquire a unique job's lock, so
        // retrying a failed unique job while a newer same-unique
        // job is queued can run both — use `queue:retry` for
        // unique jobs.
        let failed_table = self.config.failed_jobs_table.clone();
        let jobs_table = self.config.jobs_table.clone();
        let id = id.to_string();
        db::transaction(async move |_tx| {
            let claimed = db::table(failed_table)
                .filter(col("job_id").eq(id.clone()))
                .delete()
                .await?;
            if claimed == 0 {
                return Err(PulseError::FailedJobNotFound.into_laravel_error());
            }
            let now = Timestamp::now();
            db::table(jobs_table)
                .insert(db::values! {
                    queue: row.queue.clone(),
                    payload: row.payload.clone(),
                    attempts: 0i64,
                    reserved_at: None::<Timestamp>,
                    available_at: now,
                    created_at: now,
                })
                .await?;
            Ok(())
        })
        .await?;
        Ok(())
    }

    fn present(&self, row: FailedRow) -> FailedJob {
        let (job_name, display_name, data_shape) = payload_shape(&row.payload);
        let preview_chars = self.config.error_preview_chars;
        let error_truncated = row.error.chars().count() > preview_chars;
        let error_preview: String = scrub_error(&row.error)
            .chars()
            .take(preview_chars)
            .collect();
        FailedJob {
            retryable: !self.config.retry_connection.is_empty()
                && row.connection == self.config.retry_connection,
            id: row.job_id,
            connection: row.connection,
            queue: row.queue,
            job_name,
            display_name,
            data_shape,
            error_preview,
            error_truncated,
            failed_at: row.failed_at.as_second(),
        }
    }
}

/// The safe shape of a job payload: names and data keys with value
/// types, never values. An unparsable payload yields no names and
/// no shape, never the raw text.
#[must_use]
pub fn payload_shape(payload: &str) -> (Option<String>, Option<String>, Vec<(String, String)>) {
    if payload.len() > 1024 * 1024 {
        return (None, None, Vec::new());
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return (None, None, Vec::new());
    };
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(|name| name.chars().take(255).collect::<String>())
    };
    let mut shape = Vec::new();
    if let Some(data) = value.get("data") {
        match data {
            serde_json::Value::Object(map) => {
                for (key, field) in map.iter().take(64) {
                    shape.push((
                        key.chars().take(128).collect(),
                        value_type(field).to_owned(),
                    ));
                }
            }
            other => shape.push(("(data)".to_owned(), value_type(other).to_owned())),
        }
    }
    (text("job"), text("display_name"), shape)
}

fn value_type(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

/// Best-effort scrub of the obvious secrets in error text before
/// display: email addresses, `password=`/`token=`/`secret=` style
/// assignments, and bearer tokens. Error text is arbitrary, so this
/// cannot catch everything; the dashboard stays token-gated and the
/// full error stays in the table.
#[must_use]
pub fn scrub_error(error: &str) -> String {
    // Bound the work, then run the shared sanitizer (Basic and
    // Bearer credentials, cookie/password assignments) before
    // the email pass below.
    let bounded: String = error.chars().take(8192).collect();
    let error = crate::sanitize::sanitize_text(&bounded);
    let error = error.as_str();
    let mut out = String::with_capacity(error.len());
    let mut previous_bearer = false;
    for token in error.split_inclusive(char::is_whitespace) {
        let trimmed = token.trim_end();
        let suffix = &token[trimmed.len()..];
        let lower = trimmed.to_lowercase();
        let scrubbed = if previous_bearer {
            "[redacted]".to_owned()
        } else if trimmed.contains('@')
            && trimmed.rsplit('@').next().is_some_and(|d| d.contains('.'))
        {
            "[email]".to_owned()
        } else if let Some((key, _)) = trimmed.split_once('=') {
            let key_lower = key.to_lowercase();
            if [
                "password",
                "token",
                "secret",
                "api_key",
                "apikey",
                "authorization",
            ]
            .iter()
            .any(|k| key_lower.contains(k))
            {
                format!("{key}=[redacted]")
            } else {
                trimmed.to_owned()
            }
        } else {
            trimmed.to_owned()
        };
        previous_bearer = lower == "bearer" || lower == "basic";
        out.push_str(&scrubbed);
        out.push_str(suffix);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_shape_never_carries_values() {
        let payload = r#"{"job":"SendInvoice","display_name":"Invoice 7","data":{"invoice_id":42,"email":"ada@example.com","secret":"hunter2"},"context":{"token":"abc"}}"#;
        let (job, display, shape) = payload_shape(payload);
        assert_eq!(job.as_deref(), Some("SendInvoice"));
        assert_eq!(display.as_deref(), Some("Invoice 7"));
        assert!(shape.contains(&("invoice_id".to_owned(), "number".to_owned())));
        let rendered = format!("{shape:?}");
        assert!(!rendered.contains("ada@example.com"));
        assert!(!rendered.contains("hunter2"));
        assert!(!rendered.contains("abc"));
    }

    #[test]
    fn unparsable_payload_yields_nothing() {
        let (job, display, shape) = payload_shape("not json with secret hunter2");
        assert!(job.is_none() && display.is_none() && shape.is_empty());
    }
}
