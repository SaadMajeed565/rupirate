//! Check outcomes and the report they aggregate into.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::sanitize::{sanitize_message, sanitize_meta, MAX_META_ENTRIES};

/// How one check, or a whole report, came out.
///
/// The ordering is severity: `Ok < Warning < Failed`, so a report
/// status is the worst of its checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The check passed.
    Ok,
    /// The check passed with a concern, such as a growing queue.
    Warning,
    /// The check failed.
    Failed,
}

impl Status {
    /// The stored and serialized name: `ok`, `warning`, or `failed`.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Failed => "failed",
        }
    }

    /// Parse a stored status. Unknown values read as `Failed`: a
    /// corrupt row must not present as healthy.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "ok" => Self::Ok,
            "warning" => Self::Warning,
            _ => Self::Failed,
        }
    }

    /// Whether this status should page someone under the usual
    /// policy: failures always, warnings only when configured.
    #[must_use]
    pub fn is_alerting(&self, alert_on_warning: bool) -> bool {
        match self {
            Self::Failed => true,
            Self::Warning => alert_on_warning,
            Self::Ok => false,
        }
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What one check returns, before the runner times and sanitizes it.
///
/// Build one with [`CheckOutcome::ok`], [`CheckOutcome::warning`],
/// or [`CheckOutcome::failed`], and attach display metadata with
/// [`CheckOutcome::meta`]. Messages and metadata are sanitized by
/// the runner, but do not format secrets into them: sanitizing is
/// a backstop, not a license.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    /// The verdict.
    pub status: Status,
    /// A short human explanation, shown in detailed views.
    pub message: Option<String>,
    /// Display metadata, such as a pending count. Keys must be
    /// plain identifiers; secret-shaped keys lose their values.
    pub meta: BTreeMap<String, String>,
}

impl CheckOutcome {
    /// The check passed.
    #[must_use]
    pub fn ok() -> Self {
        Self::new(Status::Ok, None)
    }

    /// The check passed; `message` says what was verified.
    #[must_use]
    pub fn ok_with(message: impl Into<String>) -> Self {
        Self::new(Status::Ok, Some(message.into()))
    }

    /// The check passed with a concern.
    #[must_use]
    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(Status::Warning, Some(message.into()))
    }

    /// The check failed.
    #[must_use]
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(Status::Failed, Some(message.into()))
    }

    fn new(status: Status, message: Option<String>) -> Self {
        Self {
            status,
            message,
            meta: BTreeMap::new(),
        }
    }

    /// Attach one metadata entry for detailed views.
    #[must_use]
    pub fn meta(mut self, key: impl Into<String>, value: impl ToString) -> Self {
        self.meta.insert(key.into(), value.to_string());
        self
    }

    /// The sanitized form the runner stores and shows.
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            status: self.status,
            message: self.message.as_deref().map(sanitize_message),
            meta: self
                .meta
                .iter()
                .filter_map(|(key, value)| sanitize_meta(key, value))
                .take(MAX_META_ENTRIES)
                .collect(),
        }
    }
}

/// One check's sanitized, timed result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CheckResult {
    /// The check's registered name.
    pub name: String,
    /// The verdict.
    pub status: Status,
    /// Sanitized explanation, when the check gave one. Detailed
    /// views only; the public endpoint never sends it.
    pub message: Option<String>,
    /// Sanitized metadata. Detailed views only.
    pub meta: BTreeMap<String, String>,
    /// How long the check ran, milliseconds.
    pub duration_ms: i64,
}

/// One full run of every registered check.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HealthReport {
    /// The worst status across the checks. An empty registry is
    /// `Warning`, never `Ok`: nothing was verified.
    pub status: Status,
    /// When the run finished, Unix seconds.
    pub checked_at: i64,
    /// Per-check results, in registration order.
    pub results: Vec<CheckResult>,
}

impl HealthReport {
    /// Aggregate results into a report stamped now.
    #[must_use]
    pub fn new(results: Vec<CheckResult>) -> Self {
        let status = results
            .iter()
            .map(|result| result.status)
            .max()
            .unwrap_or(Status::Warning);
        Self {
            status,
            checked_at: now(),
            results,
        }
    }

    /// The result for one check by name.
    #[must_use]
    pub fn result(&self, name: &str) -> Option<&CheckResult> {
        self.results.iter().find(|result| result.name == name)
    }

    /// The public JSON view: overall status, check names, and
    /// per-check status. No messages, no metadata, no durations,
    /// no versions. This is what the endpoint sends by default, so
    /// polling it leaks nothing about internals.
    #[must_use]
    pub fn public_json(&self) -> serde_json::Value {
        serde_json::json!({
            "status": self.status.as_str(),
            "checks": self.results.iter().map(|result| {
                serde_json::json!({
                    "name": result.name,
                    "status": result.status.as_str(),
                })
            }).collect::<Vec<_>>(),
        })
    }

    /// The detailed JSON view: messages, metadata, and durations
    /// included. The endpoint sends this only to a request carrying
    /// the configured access token.
    #[must_use]
    pub fn detailed_json(&self) -> serde_json::Value {
        serde_json::json!({
            "status": self.status.as_str(),
            "checked_at": self.checked_at,
            "checks": self.results.iter().map(|result| {
                serde_json::json!({
                    "name": result.name,
                    "status": result.status.as_str(),
                    "message": result.message,
                    "meta": result.meta,
                    "duration_ms": result.duration_ms,
                })
            }).collect::<Vec<_>>(),
        })
    }

    /// The HTTP status for the endpoint: 200 when healthy, 503
    /// when failed. Warnings are 200 unless `fail_on_warning`.
    #[must_use]
    pub fn http_status(&self, fail_on_warning: bool) -> u16 {
        match self.status {
            Status::Failed => 503,
            Status::Warning if fail_on_warning => 503,
            Status::Ok | Status::Warning => 200,
        }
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

    fn result(name: &str, status: Status) -> CheckResult {
        CheckResult {
            name: name.to_owned(),
            status,
            message: Some("password=hunter2".to_owned()),
            meta: BTreeMap::from([("host".to_owned(), "db.internal".to_owned())]),
            duration_ms: 3,
        }
    }

    #[test]
    fn report_status_is_the_worst_check() {
        assert_eq!(
            HealthReport::new(vec![result("a", Status::Ok), result("b", Status::Warning)]).status,
            Status::Warning
        );
        assert_eq!(HealthReport::new(vec![]).status, Status::Warning);
    }

    #[test]
    fn public_json_carries_no_internals() {
        let report = HealthReport::new(vec![result("database", Status::Failed)]);
        let public = report.public_json().to_string();
        assert!(public.contains("\"database\""), "{public}");
        assert!(!public.contains("hunter2"), "{public}");
        assert!(!public.contains("db.internal"), "{public}");
        assert!(!public.contains("duration"), "{public}");
        assert!(!public.contains("message"), "{public}");
    }

    #[test]
    fn outcome_sanitizing_redacts_message_and_meta() {
        let outcome = CheckOutcome::failed("password=hunter2")
            .meta("api_token", "hunter2")
            .meta("pending", 42)
            .sanitized();
        assert!(!outcome.message.unwrap().contains("hunter2"));
        assert_eq!(outcome.meta["api_token"], "[redacted]");
        assert_eq!(outcome.meta["pending"], "42");
    }
}
