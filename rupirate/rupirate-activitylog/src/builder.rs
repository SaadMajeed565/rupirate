//! Building a configured [`ActivityLogger`].
//!
//! Configuration is its own concept: `ActivityLogger::builder()`
//! names each setting instead of relying on the positional
//! `ActivityLogger::new(default_log, retention_days, enabled)`,
//! which remains supported.

use crate::logger::ActivityLogger;

/// Builder for a configured [`ActivityLogger`]. Start one with
/// [`ActivityLogger::builder`]. Defaults match the config section:
/// the `default` log, 365 days of retention, logging enabled.
pub struct ActivityLoggerBuilder {
    default_log: String,
    retention_days: u32,
    enabled: bool,
}

impl ActivityLoggerBuilder {
    pub(crate) fn new() -> Self {
        Self {
            default_log: "default".to_string(),
            retention_days: 365,
            enabled: true,
        }
    }

    /// The log name entries use when they do not name one.
    pub fn default_log(mut self, default_log: impl Into<String>) -> Self {
        self.default_log = default_log.into();
        self
    }

    /// Entries older than this many days are removed by cleanup.
    pub fn retention_days(mut self, retention_days: u32) -> Self {
        self.retention_days = retention_days;
        self
    }

    /// The master switch: when false, manual saves fail and
    /// automatic model-event logging is skipped.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Finish building the logger.
    pub fn build(self) -> ActivityLogger {
        ActivityLogger::new(self.default_log, self.retention_days, self.enabled)
    }
}
