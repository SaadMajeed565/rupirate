//! The activity logger service.

use std::sync::atomic::{AtomicBool, Ordering};

use laravel::db;
use laravel::time::Timestamp;
use serde_json::{Map, Value};

use crate::activity::{diff, Activity};

/// Log who did what to which model, with the changed attributes.
///
/// Fluent, in Spatie Activitylog's shape:
///
/// ```ignore
/// logger
///     .log("updated post")
///     .performed_on("post", post.id)
///     .caused_by("user", user.id)
///     .with_properties(diff(&old, &new))
///     .event("updated")
///     .save()
///     .await?;
/// ```
pub struct ActivityLogger {
    default_log: String,
    retention_days: u32,
    /// Master switch, from `ACTIVITYLOG_ENABLED` (default true) and the
    /// runtime [`ActivityLogger::set_logging_enabled`] toggle. Manual
    /// saves fail while it is off; automatic model-event logging skips
    /// silently instead, like upstream's `disableLogging()`.
    enabled: AtomicBool,
}

impl ActivityLogger {
    pub fn new(default_log: impl Into<String>, retention_days: u32, enabled: bool) -> Self {
        Self {
            default_log: default_log.into(),
            retention_days,
            enabled: AtomicBool::new(enabled),
        }
    }

    pub fn retention_days(&self) -> u32 {
        self.retention_days
    }

    /// Whether logging is on, from config plus the runtime toggle.
    pub fn logging_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// Turn logging off or back on at runtime. This is the runtime
    /// equivalent of upstream's per-model `disableLogging()` /
    /// `enableLogging()`, at logger scope: it gates automatic
    /// model-event logging and makes manual saves fail, so a disabled
    /// logger never silently drops a manual entry.
    pub fn set_logging_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
    }

    /// A fresh batch id. Pass it to [`LogEntry::in_batch`] on every entry
    /// of one unit of work so the entries can be read back together with
    /// [`ActivityLogger::activities_in_batch`]. The logger keeps no
    /// request scope of its own: the caller owns the batch id.
    pub fn start_batch() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    /// Start a log entry with a description.
    pub fn log(&self, description: impl Into<String>) -> LogEntry<'_> {
        LogEntry {
            logger: self,
            log_name: None,
            description: description.into(),
            subject_type: None,
            subject_id: None,
            causer_type: None,
            causer_id: None,
            properties: None,
            event: None,
            batch_uuid: None,
            created_at: None,
        }
    }

    /// One entry by id.
    pub async fn find(&self, id: i64) -> laravel::Result<Option<Activity>> {
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE id = {id}"
        )
        .select_one_as::<Activity>()
        .await
    }

    /// Delete one entry by id. Returns whether a row was removed.
    pub async fn delete(&self, id: i64) -> laravel::Result<bool> {
        let removed = db::query!("DELETE FROM activity_log WHERE id = {id}")
            .delete()
            .await?;
        Ok(removed > 0)
    }

    /// All activities, newest first.
    pub async fn all(&self, limit: i64) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities in one log name, newest first.
    pub async fn in_log(&self, log_name: &str, limit: i64) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE log_name = {log_name} ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities with one event name, newest first.
    pub async fn for_event(&self, event: &str, limit: i64) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE event = {event} ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities in one batch, newest first.
    pub async fn activities_in_batch(
        &self,
        batch_uuid: &str,
        limit: i64,
    ) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE batch_uuid = {batch_uuid} ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities performed on one model, newest first.
    pub async fn activities_for(
        &self,
        subject_type: &str,
        subject_id: i64,
        limit: i64,
    ) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE subject_type = {subject_type} AND subject_id = {subject_id} ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities caused by one model (usually a user), newest first.
    pub async fn activities_by(
        &self,
        causer_type: &str,
        causer_id: i64,
        limit: i64,
    ) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE causer_type = {causer_type} AND causer_id = {causer_id} ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Delete entries older than the configured retention. Returns the
    /// number of rows removed.
    ///
    /// Uses a single `DELETE … WHERE created_at < cutoff` so large logs
    /// are not loaded into memory row-by-row.
    pub async fn clean(&self) -> laravel::Result<u64> {
        self.clean_older_than(self.retention_days).await
    }

    /// Delete entries older than `days` days, ignoring the configured
    /// retention. Used by `activitylog:clean --days`.
    pub async fn clean_older_than(&self, days: u32) -> laravel::Result<u64> {
        let cutoff_secs = laravel::now().timestamp().as_second() - days as i64 * 86_400;
        let cutoff = Timestamp::from_second(cutoff_secs).unwrap_or(Timestamp::UNIX_EPOCH);
        db::query!("DELETE FROM activity_log WHERE created_at < {cutoff}")
            .delete()
            .await
    }
}

/// Keep query limits in a sane range (reject zero/negative, cap DoS).
fn clamp_limit(limit: i64) -> i64 {
    limit.clamp(1, 1_000)
}

/// The fields a [`LogEntry::tap`] callback may change before the entry
/// is saved. This is the Rust shape of upstream's `tap()` callback,
/// which receives the activity before it is stored.
#[derive(Debug, Clone)]
pub struct ActivityDraft {
    pub description: String,
    pub log_name: Option<String>,
    pub subject_type: Option<String>,
    pub subject_id: Option<i64>,
    pub causer_type: Option<String>,
    pub causer_id: Option<i64>,
    pub properties: Option<Value>,
    pub event: Option<String>,
    pub batch_uuid: Option<String>,
    /// A custom `created_at` when the tap sets one; `None` means now.
    pub created_at: Option<Timestamp>,
}

/// One log entry being built. Call `.save().await` to write it.
pub struct LogEntry<'a> {
    logger: &'a ActivityLogger,
    log_name: Option<String>,
    description: String,
    subject_type: Option<String>,
    subject_id: Option<i64>,
    causer_type: Option<String>,
    causer_id: Option<i64>,
    properties: Option<Value>,
    event: Option<String>,
    batch_uuid: Option<String>,
    created_at: Option<Timestamp>,
}

impl<'a> LogEntry<'a> {
    pub fn in_log(mut self, log_name: impl Into<String>) -> Self {
        self.log_name = Some(log_name.into());
        self
    }

    /// The model the activity was performed on.
    pub fn performed_on(mut self, subject_type: impl Into<String>, subject_id: i64) -> Self {
        self.subject_type = Some(subject_type.into());
        self.subject_id = Some(subject_id);
        self
    }

    /// Short alias for [`LogEntry::performed_on`], like upstream's `on()`.
    pub fn on(self, subject_type: impl Into<String>, subject_id: i64) -> Self {
        self.performed_on(subject_type, subject_id)
    }

    /// The model that caused the activity (usually the acting user).
    pub fn caused_by(mut self, causer_type: impl Into<String>, causer_id: i64) -> Self {
        self.causer_type = Some(causer_type.into());
        self.causer_id = Some(causer_id);
        self
    }

    /// Short alias for [`LogEntry::caused_by`], like upstream's `by()`.
    pub fn by(self, causer_type: impl Into<String>, causer_id: i64) -> Self {
        self.caused_by(causer_type, causer_id)
    }

    /// No causer model for this activity, like upstream's
    /// `causedByAnonymous()`. The causer stays empty, which is also the
    /// default when no causer is set.
    pub fn caused_by_anonymous(mut self) -> Self {
        self.causer_type = None;
        self.causer_id = None;
        self
    }

    /// Short alias for [`LogEntry::caused_by_anonymous`].
    pub fn by_anonymous(self) -> Self {
        self.caused_by_anonymous()
    }

    /// Replace the whole properties object.
    pub fn with_properties(mut self, properties: Value) -> Self {
        self.properties = Some(properties);
        self
    }

    /// Set one custom property, merging it into the properties built so
    /// far (or starting a fresh object), like upstream's `withProperty()`.
    pub fn with_property(mut self, key: impl Into<String>, value: Value) -> Self {
        let mut properties = self.properties.take().unwrap_or(Value::Object(Map::new()));
        if let Value::Object(map) = &mut properties {
            map.insert(key.into(), value);
        } else {
            // A non-object set by `with_properties` cannot hold a key:
            // keep the caller's object and drop the single property
            // rather than silently replacing their data.
            return self.with_properties(properties);
        }
        self.properties = Some(properties);
        self
    }

    /// Attach the changed attributes as `{"attributes": ..., "old": ...}`,
    /// computed from the before/after maps.
    pub fn with_changes(mut self, old: &Map<String, Value>, new: &Map<String, Value>) -> Self {
        self.properties = Some(diff(old, new));
        self
    }

    pub fn event(mut self, event: impl Into<String>) -> Self {
        self.event = Some(event.into());
        self
    }

    /// Put this entry in a batch, from [`ActivityLogger::start_batch`].
    pub fn in_batch(mut self, batch_uuid: impl Into<String>) -> Self {
        self.batch_uuid = Some(batch_uuid.into());
        self
    }

    /// Store a custom `created_at` instead of now, like upstream's
    /// `createdAt()`. `updated_at` is still now.
    pub fn created_at(mut self, created_at: Timestamp) -> Self {
        self.created_at = Some(created_at);
        self
    }

    /// Change the entry just before it is saved, like upstream's `tap()`.
    pub fn tap(mut self, tap: impl FnOnce(&mut ActivityDraft)) -> Self {
        let mut draft = ActivityDraft {
            description: std::mem::take(&mut self.description),
            log_name: self.log_name.take(),
            subject_type: self.subject_type.take(),
            subject_id: self.subject_id.take(),
            causer_type: self.causer_type.take(),
            causer_id: self.causer_id.take(),
            properties: self.properties.take(),
            event: self.event.take(),
            batch_uuid: self.batch_uuid.take(),
            created_at: self.created_at.take(),
        };
        tap(&mut draft);
        self.description = draft.description;
        self.log_name = draft.log_name;
        self.subject_type = draft.subject_type;
        self.subject_id = draft.subject_id;
        self.causer_type = draft.causer_type;
        self.causer_id = draft.causer_id;
        self.properties = draft.properties;
        self.event = draft.event;
        self.batch_uuid = draft.batch_uuid;
        self.created_at = draft.created_at;
        self
    }

    pub async fn save(self) -> laravel::Result<Activity> {
        if !self.logger.logging_enabled() {
            return Err(laravel::Error::msg(
                "activity logging is disabled (ACTIVITYLOG_ENABLED=false or set_logging_enabled(false))",
            ));
        }
        let log_name = self
            .log_name
            .unwrap_or_else(|| self.logger.default_log.clone());
        let now = laravel::now().timestamp();
        let created_at = self.created_at.unwrap_or(now);
        let properties = self.properties.map(|p| p.to_string());
        let (description, subject_type, subject_id, causer_type, causer_id, event, batch_uuid) = (
            self.description,
            self.subject_type,
            self.subject_id,
            self.causer_type,
            self.causer_id,
            self.event,
            self.batch_uuid,
        );
        let id: Option<i64> = db::query!(
            "INSERT INTO activity_log (log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at) VALUES ({log_name}, {description}, {subject_type}, {subject_id}, {causer_type}, {causer_id}, {properties}, {event}, {batch_uuid}, {created_at}, {now}) RETURNING id"
        )
        .insert_returning_id()
        .await?;
        let id = id.ok_or_else(|| laravel::Error::msg("activity insert returned no id"))?;
        let found = db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE id = {id}"
        )
        .select_one_as::<Activity>()
        .await?;
        found.ok_or_else(|| laravel::Error::msg("activity row disappeared after insert"))
    }
}
