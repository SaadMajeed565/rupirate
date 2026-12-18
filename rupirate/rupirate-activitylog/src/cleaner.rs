//! Deleting old activity entries.
//!
//! [`ActivityCleaner`] is the retention concept: how long entries
//! are kept, and deleting the ones past it. Start one with
//! [`ActivityLogger::cleaner`]. The `activitylog:clean` command
//! runs the same logic.

use crate::logger::ActivityLogger;

/// Deletes activity entries past their retention.
pub struct ActivityCleaner<'a> {
    logger: &'a ActivityLogger,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> ActivityCleaner<'a> {
    pub(crate) fn new(logger: &'a ActivityLogger) -> Self {
        Self { logger }
    }

    /// The configured retention, in days.
    pub fn retention_days(&self) -> u32 {
        self.logger.retention_days()
    }

    /// Delete entries older than the configured retention. Returns
    /// the number of rows removed.
    pub async fn older_than_retention(&self) -> laravel::Result<u64> {
        self.logger.clean().await
    }

    /// Delete entries older than `days` days, ignoring the
    /// configured retention. `older_than(0)` deletes every entry
    /// created before now: the whole log. Returns the number of
    /// rows removed.
    pub async fn older_than(&self, days: u32) -> laravel::Result<u64> {
        self.logger.clean_older_than(days).await
    }
}
