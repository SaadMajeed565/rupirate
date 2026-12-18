//! Querying the activity log.
//!
//! [`ActivityQuery`] is the querying concept: filters combine with
//! AND, so "updates to this post by this user in the moderation
//! log" is one query instead of three list calls intersected by
//! hand. Start one with [`ActivityLogger::query`]. The flat list
//! methods on the logger remain as deprecated shims.

use laravel::db;

use crate::activity::Activity;
use crate::logger::ActivityLogger;

/// A composable query over the activity log. Newest first unless
/// [`ActivityQuery::oldest_first`] is set; the limit is clamped to
/// 1..=1000 like every other list read in the crate.
pub struct ActivityQuery<'a> {
    logger: &'a ActivityLogger,
    log_name: Option<String>,
    event: Option<String>,
    subject_type: Option<String>,
    subject_id: Option<i64>,
    causer_type: Option<String>,
    causer_id: Option<i64>,
    anonymous_causer: bool,
    batch_uuid: Option<String>,
    limit: i64,
    offset: i64,
    oldest_first: bool,
}

impl<'a> ActivityQuery<'a> {
    pub(crate) fn new(logger: &'a ActivityLogger) -> Self {
        Self {
            logger,
            log_name: None,
            event: None,
            subject_type: None,
            subject_id: None,
            causer_type: None,
            causer_id: None,
            anonymous_causer: false,
            batch_uuid: None,
            limit: 100,
            offset: 0,
            oldest_first: false,
        }
    }

    /// Only entries in one log name.
    pub fn in_log(mut self, log_name: impl Into<String>) -> Self {
        self.log_name = Some(log_name.into());
        self
    }

    /// Only entries with one event name.
    pub fn event(mut self, event: impl Into<String>) -> Self {
        self.event = Some(event.into());
        self
    }

    /// Only entries performed on one model.
    pub fn subject(mut self, subject_type: impl Into<String>, subject_id: i64) -> Self {
        self.subject_type = Some(subject_type.into());
        self.subject_id = Some(subject_id);
        self
    }

    /// Only entries caused by one model (usually a user).
    pub fn causer(mut self, causer_type: impl Into<String>, causer_id: i64) -> Self {
        self.causer_type = Some(causer_type.into());
        self.causer_id = Some(causer_id);
        self
    }

    /// Only entries with no causer model.
    pub fn anonymous_causer(mut self) -> Self {
        self.anonymous_causer = true;
        self.causer_type = None;
        self.causer_id = None;
        self
    }

    /// Only entries in one batch.
    pub fn batch(mut self, batch_uuid: impl Into<String>) -> Self {
        self.batch_uuid = Some(batch_uuid.into());
        self
    }

    /// At most this many entries (clamped to 1..=1000).
    pub fn limit(mut self, limit: i64) -> Self {
        self.limit = limit.clamp(1, 1_000);
        self
    }

    /// Skip this many entries first (clamped to 0..=1_000_000), for
    /// paging with [`ActivityQuery::limit`].
    pub fn offset(mut self, offset: i64) -> Self {
        self.offset = offset.clamp(0, 1_000_000);
        self
    }

    /// Oldest entries first instead of newest first.
    pub fn oldest_first(mut self) -> Self {
        self.oldest_first = true;
        self
    }

    /// Run the query.
    pub async fn get(&self) -> laravel::Result<Vec<Activity>> {
        let log_name = &self.log_name;
        let event = &self.event;
        let subject_type = &self.subject_type;
        let subject_id = self.subject_id;
        let causer_type = &self.causer_type;
        let causer_id = self.causer_id;
        let anonymous: i64 = if self.anonymous_causer { 1 } else { 0 };
        let batch_uuid = &self.batch_uuid;
        let limit = self.limit;
        let offset = self.offset;
        if self.oldest_first {
            db::query!(
                "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE ({log_name} IS NULL OR log_name = {log_name}) AND ({event} IS NULL OR event = {event}) AND ({subject_type} IS NULL OR subject_type = {subject_type}) AND ({subject_id} IS NULL OR subject_id = {subject_id}) AND ({causer_type} IS NULL OR causer_type = {causer_type}) AND ({causer_id} IS NULL OR causer_id = {causer_id}) AND ({anonymous} = 0 OR causer_id IS NULL) AND ({batch_uuid} IS NULL OR batch_uuid = {batch_uuid}) ORDER BY id ASC LIMIT {limit} OFFSET {offset}"
            )
            .select_as::<Activity>()
            .await
        } else {
            db::query!(
                "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE ({log_name} IS NULL OR log_name = {log_name}) AND ({event} IS NULL OR event = {event}) AND ({subject_type} IS NULL OR subject_type = {subject_type}) AND ({subject_id} IS NULL OR subject_id = {subject_id}) AND ({causer_type} IS NULL OR causer_type = {causer_type}) AND ({causer_id} IS NULL OR causer_id = {causer_id}) AND ({anonymous} = 0 OR causer_id IS NULL) AND ({batch_uuid} IS NULL OR batch_uuid = {batch_uuid}) ORDER BY id DESC LIMIT {limit} OFFSET {offset}"
            )
            .select_as::<Activity>()
            .await
        }
    }

    /// The first entry matching the filters, in the query's order.
    pub async fn first(&self) -> laravel::Result<Option<Activity>> {
        let query = ActivityQuery {
            logger: self.logger,
            log_name: self.log_name.clone(),
            event: self.event.clone(),
            subject_type: self.subject_type.clone(),
            subject_id: self.subject_id,
            causer_type: self.causer_type.clone(),
            causer_id: self.causer_id,
            anonymous_causer: self.anonymous_causer,
            batch_uuid: self.batch_uuid.clone(),
            limit: 1,
            offset: self.offset,
            oldest_first: self.oldest_first,
        };
        Ok(query.get().await?.into_iter().next())
    }

    /// How many entries match the filters, ignoring limit and
    /// offset.
    pub async fn count(&self) -> laravel::Result<i64> {
        let log_name = &self.log_name;
        let event = &self.event;
        let subject_type = &self.subject_type;
        let subject_id = self.subject_id;
        let causer_type = &self.causer_type;
        let causer_id = self.causer_id;
        let anonymous: i64 = if self.anonymous_causer { 1 } else { 0 };
        let batch_uuid = &self.batch_uuid;
        let count = db::query!(
            "SELECT COUNT(*) FROM activity_log WHERE ({log_name} IS NULL OR log_name = {log_name}) AND ({event} IS NULL OR event = {event}) AND ({subject_type} IS NULL OR subject_type = {subject_type}) AND ({subject_id} IS NULL OR subject_id = {subject_id}) AND ({causer_type} IS NULL OR causer_type = {causer_type}) AND ({causer_id} IS NULL OR causer_id = {causer_id}) AND ({anonymous} = 0 OR causer_id IS NULL) AND ({batch_uuid} IS NULL OR batch_uuid = {batch_uuid})"
        )
        .scalar::<i64>()
        .await?
        .unwrap_or(0);
        Ok(count.max(0))
    }
}
