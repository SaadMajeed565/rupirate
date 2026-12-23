//! Configuration, read from `PULSE_*` environment variables.

use laravel::config::Section;

/// Configuration for the pulse package.
///
/// Recording is on by default once the middleware is attached;
/// the dashboard is off by default and, when on, refuses everyone
/// until a token is set. A performance dashboard shows routes,
/// queries, and exceptions, so it is never public by default.
/// There is deliberately no `Debug` implementation on this
/// section: it holds the token.
#[derive(Clone, Section)]
pub struct PulseConfig {
    /// Whether recorders record at all. Turning this off makes
    /// the middleware and listeners no-ops.
    #[env("PULSE_ENABLED", default = true)]
    pub enabled: bool,

    /// Whether the dashboard routes are registered at all.
    #[env("PULSE_DASHBOARD_ENABLED", default = false)]
    pub dashboard_enabled: bool,

    /// The path prefix the dashboard is served under.
    #[env("PULSE_DASHBOARD_PREFIX", default = "pulse")]
    pub dashboard_prefix: String,

    /// The token dashboard requests must present in the
    /// `X-Pulse-Token` header. Empty refuses every dashboard
    /// request, even when the dashboard is enabled.
    #[env("PULSE_ACCESS_TOKEN", default = "")]
    pub access_token: String,

    /// The separate token dashboard mutations (failed-job retry
    /// and delete) must present in the `X-Pulse-Write-Token`
    /// header. Empty (the default) disables dashboard mutations
    /// entirely: the read token alone never authorizes a write,
    /// and a write token equal to the read token is refused too.
    #[env("PULSE_DASHBOARD_WRITE_TOKEN", default = "")]
    pub dashboard_write_token: String,

    /// Days of minute aggregates to keep. `pulse:prune` deletes
    /// older buckets; schedule it daily.
    #[env("PULSE_RETENTION_DAYS", default = 7)]
    pub retention_days: u32,

    /// A request at or above this duration also records as a slow
    /// route.
    #[env("PULSE_SLOW_ROUTE_MS", default = 1000)]
    pub slow_route_ms: i64,

    /// A query at or above this duration records as a slow query.
    #[env("PULSE_SLOW_QUERY_MS", default = 1000)]
    pub slow_query_ms: i64,

    /// A job attempt at or above this duration records as a slow
    /// job.
    #[env("PULSE_SLOW_JOB_MS", default = 1000)]
    pub slow_job_ms: i64,

    /// Most entries the in-memory buffer holds between flushes.
    /// Past this, entries drop and a counter records the loss:
    /// instrumentation never blocks or grows without bound.
    #[env("PULSE_BUFFER_CAPACITY", default = 1024)]
    pub buffer_capacity: usize,

    /// Interval between background flushes, in seconds.
    #[env("PULSE_FLUSH_SECONDS", default = 5)]
    pub flush_seconds: u64,

    /// Percent of requests recorded for usage and route timing,
    /// 1 to 100. Slow routes and exceptions always record.
    #[env("PULSE_SAMPLE_RATE", default = 100)]
    pub sample_rate: u32,

    /// The queues the dashboard reports depths for, as
    /// `connection:queue` pairs separated by commas. Empty
    /// reports the default connection's `default` queue.
    #[env("PULSE_QUEUES", default = "")]
    pub queues: String,

    /// Path prefixes never recorded, comma separated. The
    /// dashboard, health endpoint, and liveness route are
    /// excluded by default so monitoring does not monitor itself.
    #[env("PULSE_EXCLUDE_PATHS", default = "pulse,health,up")]
    pub exclude_paths: String,

    /// Whether explicit exception recording keeps the sanitized
    /// message beside the exception name. Off by default:
    /// messages carry user data, names aggregate.
    #[env("PULSE_STORE_EXCEPTION_MESSAGES", default = false)]
    pub store_exception_messages: bool,

    /// Whether job attempts are recorded into `pulse_job_metrics`
    /// (throughput, outcomes, runtimes). Recording is one
    /// aggregated update per job attempt. `PULSE_ENABLED=false`
    /// turns this off too.
    #[env("PULSE_QUEUE_RECORDING_ENABLED", default = true)]
    pub queue_recording_enabled: bool,

    /// The failed-jobs table to inspect, matching the framework's
    /// `config.queue.failed` table. Must be a plain identifier.
    #[env("PULSE_FAILED_JOBS_TABLE", default = "failed_jobs")]
    pub failed_jobs_table: String,

    /// The jobs table a retry inserts into, for a database queue
    /// connection. Must be a plain identifier.
    #[env("PULSE_JOBS_TABLE", default = "jobs")]
    pub jobs_table: String,

    /// The one queue connection whose failed jobs may be retried
    /// from the dashboard, by inserting the payload back into the
    /// jobs table. Empty disables retry entirely. Set it only when
    /// that connection is a database connection using
    /// `PULSE_JOBS_TABLE`; the framework exposes no public
    /// requeue for other drivers, and pulse does not fake one.
    #[env("PULSE_RETRY_CONNECTION", default = "")]
    pub retry_connection: String,

    /// Whether scheduled-task runs are recorded from the
    /// framework scheduler events. `PULSE_ENABLED=false` turns
    /// this off too. Explicit registration and status reads keep
    /// working either way.
    #[env("PULSE_SCHEDULE_RECORDING_ENABLED", default = true)]
    pub schedule_recording_enabled: bool,

    /// How long past an expected time a scheduled run may start
    /// before the task counts as missed, in seconds. A task may
    /// declare its own grace at registration.
    #[env("PULSE_SCHEDULE_GRACE_SECONDS", default = 300)]
    pub schedule_grace_seconds: i64,

    /// The longest failed-job error text the dashboard shows, in
    /// characters. Errors can carry sensitive values; the full text
    /// stays in the table and in `queue:failed`.
    #[env("PULSE_ERROR_PREVIEW_CHARS", default = 500)]
    pub error_preview_chars: usize,
}

/// One queue to report depths for.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WatchedQueue {
    /// The queue connection name, or empty for the default.
    pub connection: String,
    /// The queue name.
    pub queue: String,
}

impl PulseConfig {
    /// The dashboard prefix without leading or trailing slashes.
    #[must_use]
    pub fn prefix(&self) -> &str {
        self.dashboard_prefix.trim_matches('/')
    }

    /// The watched queues, parsed from `PULSE_QUEUES`.
    #[must_use]
    pub fn watched_queues(&self) -> Vec<WatchedQueue> {
        let parsed: Vec<WatchedQueue> = split_list(&self.queues)
            .into_iter()
            .map(|entry| match entry.split_once(':') {
                Some((connection, queue)) => WatchedQueue {
                    connection: connection.trim().to_owned(),
                    queue: queue.trim().to_owned(),
                },
                None => WatchedQueue {
                    connection: String::new(),
                    queue: entry,
                },
            })
            .filter(|watched| !watched.queue.is_empty())
            .collect();
        if parsed.is_empty() {
            vec![WatchedQueue {
                connection: String::new(),
                queue: "default".to_owned(),
            }]
        } else {
            parsed
        }
    }

    /// Path prefixes never recorded, normalized without slashes.
    #[must_use]
    pub fn excluded_prefixes(&self) -> Vec<String> {
        split_list(&self.exclude_paths)
            .into_iter()
            .map(|path| path.trim_matches('/').to_owned())
            .filter(|path| !path.is_empty())
            .collect()
    }

    /// Whether a request path is excluded from recording.
    #[must_use]
    pub fn is_excluded(&self, path: &str) -> bool {
        let path = path.trim_matches('/');
        self.excluded_prefixes()
            .iter()
            .any(|prefix| path == prefix || path.starts_with(&format!("{prefix}/")))
    }

    /// Check the configuration at boot.
    ///
    /// # Errors
    ///
    /// Returns an error naming the first unsafe setting, so a bad
    /// value fails the boot instead of exposing the dashboard or
    /// recording without bound.
    pub fn validate(&self) -> laravel::Result<()> {
        let bad = |message: &str| Err(laravel::Error::msg(message.to_owned()));
        if self.retention_days == 0 || self.retention_days > 365 {
            return bad("PULSE_RETENTION_DAYS must be between 1 and 365");
        }
        if self.prefix().is_empty()
            || self.prefix().len() > 64
            || !self
                .prefix()
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/')
            || self
                .prefix()
                .split('/')
                .any(|part| part.is_empty() || part == "..")
        {
            return bad("PULSE_DASHBOARD_PREFIX must be a plain path prefix");
        }
        if self.dashboard_enabled && !self.access_token.is_empty() && self.access_token.len() < 16 {
            return bad("PULSE_ACCESS_TOKEN must be at least 16 characters");
        }
        if !self.dashboard_write_token.is_empty()
            && (self.dashboard_write_token.len() < 16
                || self.dashboard_write_token == self.access_token)
        {
            return bad(
                "PULSE_DASHBOARD_WRITE_TOKEN must be at least 16 characters and differ from PULSE_ACCESS_TOKEN",
            );
        }
        for (name, value) in [
            ("PULSE_SLOW_ROUTE_MS", self.slow_route_ms),
            ("PULSE_SLOW_QUERY_MS", self.slow_query_ms),
            ("PULSE_SLOW_JOB_MS", self.slow_job_ms),
        ] {
            if !(1..=3_600_000).contains(&value) {
                return Err(laravel::Error::msg(format!(
                    "{name} must be between 1 and 3600000"
                )));
            }
        }
        if self.buffer_capacity == 0 || self.buffer_capacity > 100_000 {
            return bad("PULSE_BUFFER_CAPACITY must be between 1 and 100000");
        }
        if self.flush_seconds > 3600 {
            return bad("PULSE_FLUSH_SECONDS must be at most 3600");
        }
        if self.watched_queues().len() > 32
            || self
                .watched_queues()
                .iter()
                .any(|watched| watched.connection.len() > 64 || watched.queue.len() > 255)
        {
            return bad("PULSE_QUEUES may name at most 32 queues");
        }
        if self.excluded_prefixes().len() > 32 {
            return bad("PULSE_EXCLUDE_PATHS may name at most 32 prefixes");
        }
        if self.sample_rate == 0 || self.sample_rate > 100 {
            return bad("PULSE_SAMPLE_RATE must be between 1 and 100");
        }
        if !is_identifier(&self.failed_jobs_table) {
            return bad("PULSE_FAILED_JOBS_TABLE must be a plain table name");
        }
        if !is_identifier(&self.jobs_table) {
            return bad("PULSE_JOBS_TABLE must be a plain table name");
        }
        if !(0..=604_800).contains(&self.schedule_grace_seconds) {
            return bad("PULSE_SCHEDULE_GRACE_SECONDS must be between 0 and 604800");
        }
        if self.error_preview_chars == 0 || self.error_preview_chars > 10_000 {
            return bad("PULSE_ERROR_PREVIEW_CHARS must be between 1 and 10000");
        }
        Ok(())
    }
}

/// Whether a value is safe to interpolate as a table name: letters,
/// digits, and underscores, not starting with a digit, at most 64
/// characters. Table names cannot be bound parameters, so this is
/// the injection guard for the two configurable tables.
#[must_use]
pub fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Split a comma-separated setting, trimming and dropping
/// empties, capped so a pathological value cannot register
/// unbounded work.
pub(crate) fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .take(64)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_validate_and_exclude_monitoring_paths() {
        let config = PulseConfig::default();
        config.validate().unwrap();
        assert!(config.is_excluded("/pulse"));
        assert!(config.is_excluded("/health"));
        assert!(config.is_excluded("/up"));
        assert!(!config.is_excluded("/dashboard"));
        assert!(!config.is_excluded("/pulse-check"));
    }

    #[test]
    fn unsafe_settings_are_refused() {
        let mut config = PulseConfig {
            dashboard_enabled: true,
            access_token: "short".to_owned(),
            ..PulseConfig::default()
        };
        assert!(config.validate().is_err());
        config.access_token = String::new();
        config.sample_rate = 0;
        assert!(config.validate().is_err());
    }
}
