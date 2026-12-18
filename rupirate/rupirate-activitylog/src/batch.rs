//! Grouping entries into a batch.
//!
//! [`ActivityBatch`] is the batching concept: one unit of work
//! (a request that touches several models) logs its entries under
//! one batch id and reads them back together. Start one with
//! [`ActivityLogger::batch`]; the caller-owned id from
//! [`ActivityLogger::start_batch`] remains supported.

use crate::activity::Activity;
use crate::logger::{ActivityLogger, LogEntry};
use crate::query::ActivityQuery;

/// One batch of activity entries, under one batch id.
pub struct ActivityBatch<'a> {
    logger: &'a ActivityLogger,
    uuid: String,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> ActivityBatch<'a> {
    pub(crate) fn new(logger: &'a ActivityLogger) -> Self {
        Self {
            logger,
            uuid: ActivityLogger::start_batch(),
        }
    }

    pub(crate) fn with_uuid(logger: &'a ActivityLogger, uuid: String) -> Self {
        Self { logger, uuid }
    }

    /// The batch id stored on every entry of this batch.
    pub fn uuid(&self) -> &str {
        &self.uuid
    }

    /// Start an entry in this batch.
    pub fn log(&self, description: impl Into<String>) -> LogEntry<'a> {
        self.logger.log(description).in_batch(self.uuid.clone())
    }

    /// A query over this batch's entries, for combining with the
    /// other filters.
    pub fn query(&self) -> ActivityQuery<'a> {
        self.logger.query().batch(self.uuid.clone())
    }

    /// This batch's entries, newest first, at most `limit`.
    pub async fn activities(&self, limit: i64) -> laravel::Result<Vec<Activity>> {
        self.query().limit(limit).get().await
    }
}
