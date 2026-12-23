//! The activity logger service.

use std::sync::atomic::{AtomicBool, Ordering};

use laravel::db;
use laravel::time::Timestamp;
use serde_json::{Map, Value};

use crate::activity::{diff, Activity};
use crate::batch::ActivityBatch;
use crate::builder::ActivityLoggerBuilder;
use crate::cleaner::ActivityCleaner;
use crate::config::ActivityLogConfig;
use crate::model_events::ModelEventLogger;
use crate::model_logging::redact_nested;
use crate::query::ActivityQuery;

/// Largest properties document stored on one entry, as serialized
/// JSON. Properties are audit metadata, not a document store; an
/// unbounded value bloats every row read. The cap is generous
/// (upstream has none) so real diffs never hit it.
pub const MAX_PROPERTIES_BYTES: usize = 4 * 1024 * 1024;

/// Largest description stored on one entry, in characters.
const MAX_DESCRIPTION_CHARS: usize = 10_000;

/// Largest log name, subject/causer type, event, batch id, or
/// property key, in characters. These columns are `string` columns
/// (varchar 255 on databases that enforce it), so a longer value
/// would store on SQLite and fail on Postgres.
const MAX_NAME_CHARS: usize = 255;

fn validate_name(label: &str, value: &str) -> laravel::Result<()> {
    validate_name_inner(label, value, false)
}

/// An empty log name is an established stored value (entries saved
/// with `in_log("")` read back under `""`), so it stays allowed;
/// every other name must be non-empty, and a whitespace-only log
/// name still rejects.
fn validate_log_name(value: &str) -> laravel::Result<()> {
    validate_name_inner("log name", value, true)
}

fn validate_name_inner(label: &str, value: &str, allow_empty: bool) -> laravel::Result<()> {
    if value.trim().is_empty() && !(allow_empty && value.is_empty()) {
        return Err(laravel::Error::msg(format!(
            "activity {label} must not be empty"
        )));
    }
    if value.chars().count() > MAX_NAME_CHARS {
        return Err(laravel::Error::msg(format!(
            "activity {label} exceeds {MAX_NAME_CHARS} characters"
        )));
    }
    // Names are copied into log lines, exports, and admin screens:
    // a newline or escape sequence in one forges entries there
    // (log injection), so control characters never store.
    if value.chars().any(|c| c.is_control()) {
        return Err(laravel::Error::msg(format!(
            "activity {label} must not contain control characters"
        )));
    }
    Ok(())
}

/// Validate a properties document before it stores: nesting is
/// capped (serialization recurses), and every key at every depth
/// is capped and control-free, since keys reach the same log
/// lines and screens as names.
fn validate_properties(properties: &Value) -> laravel::Result<()> {
    let mut stack: Vec<(&Value, usize)> = vec![(properties, 0)];
    while let Some((value, depth)) = stack.pop() {
        if depth > 32 {
            return Err(laravel::Error::msg(
                "activity properties are nested too deeply",
            ));
        }
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    if key.chars().count() > MAX_NAME_CHARS || key.chars().any(|c| c.is_control()) {
                        return Err(laravel::Error::msg("activity property key is invalid"));
                    }
                    stack.push((child, depth + 1));
                }
            }
            Value::Array(items) => {
                for child in items {
                    stack.push((child, depth + 1));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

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

#[allow(deprecated)] // the flat methods are the engine the concept classes delegate to
impl ActivityLogger {
    pub fn new(default_log: impl Into<String>, retention_days: u32, enabled: bool) -> Self {
        Self {
            default_log: default_log.into(),
            retention_days,
            enabled: AtomicBool::new(enabled),
        }
    }

    /// Start building a configured logger with named settings:
    /// `ActivityLogger::builder().default_log("blog").retention_days(90).build()`.
    pub fn builder() -> ActivityLoggerBuilder {
        ActivityLoggerBuilder::new()
    }

    /// Build a logger from the config section, as the provider does.
    pub fn from_config(config: &ActivityLogConfig) -> Self {
        Self::new(
            config.default_log.clone(),
            config.retention_days,
            config.enabled,
        )
    }

    /// Query the log with combined filters:
    /// `logger.query().subject("post", 7).event("updated").get().await`.
    pub fn query(&self) -> ActivityQuery<'_> {
        ActivityQuery::new(self)
    }

    /// Delete entries past their retention:
    /// `logger.cleaner().older_than(30).await`.
    pub fn cleaner(&self) -> ActivityCleaner<'_> {
        ActivityCleaner::new(self)
    }

    /// Start a batch of entries under one batch id:
    /// `let batch = logger.batch(); batch.log("created post").save().await`.
    pub fn batch(&self) -> ActivityBatch<'_> {
        ActivityBatch::new(self)
    }

    /// Reopen a batch by its id, to add entries or read it back.
    pub fn batch_with_id(&self, batch_uuid: impl Into<String>) -> ActivityBatch<'_> {
        ActivityBatch::with_uuid(self, batch_uuid.into())
    }

    /// Log model creates, updates, and deletes automatically:
    /// `logger.model_events().created(&post, causer).await`.
    pub fn model_events(&self) -> ModelEventLogger<'_> {
        ModelEventLogger::new(self)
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
    #[deprecated(
        since = "0.3.0",
        note = "use `logger.batch()` and read the id with `batch.uuid()`"
    )]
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
            allow_sensitive_properties: false,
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
    #[deprecated(since = "0.3.0", note = "use `logger.query().limit(...).get()`")]
    pub async fn all(&self, limit: i64) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities in one log name, newest first.
    #[deprecated(since = "0.3.0", note = "use `logger.query().in_log(...).get()`")]
    pub async fn in_log(&self, log_name: &str, limit: i64) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE log_name = {log_name} ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities with one event name, newest first.
    #[deprecated(since = "0.3.0", note = "use `logger.query().event(...).get()`")]
    pub async fn for_event(&self, event: &str, limit: i64) -> laravel::Result<Vec<Activity>> {
        let limit = clamp_limit(limit);
        db::query!(
            "SELECT id, log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at FROM activity_log WHERE event = {event} ORDER BY id DESC LIMIT {limit}"
        )
        .select_as::<Activity>()
        .await
    }

    /// Activities in one batch, newest first.
    #[deprecated(
        since = "0.3.0",
        note = "use `logger.batch_with_id(...).activities(...)`"
    )]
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
    #[deprecated(since = "0.3.0", note = "use `logger.query().subject(...).get()`")]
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
    #[deprecated(since = "0.3.0", note = "use `logger.query().causer(...).get()`")]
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
    #[deprecated(
        since = "0.3.0",
        note = "use `logger.cleaner().older_than_retention()`"
    )]
    pub async fn clean(&self) -> laravel::Result<u64> {
        self.clean_older_than(self.retention_days).await
    }

    /// Delete entries older than `days` days, ignoring the configured
    /// retention. Used by `activitylog:clean --days`.
    #[deprecated(since = "0.3.0", note = "use `logger.cleaner().older_than(days)`")]
    pub async fn clean_older_than(&self, days: u32) -> laravel::Result<u64> {
        // One second past the cutoff, compared with `<`: an entry
        // created in the same second as the cutoff (above all
        // `older_than(0)`, which promises to delete the whole log)
        // must still be deleted, whatever sub-second or string
        // form its stored `created_at` takes.
        let cutoff_secs = laravel::now().timestamp().as_second() - days as i64 * 86_400 + 1;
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
    /// Set only by the model-event path when its options opted in
    /// with `allow_sensitive_values`; manual entries always redact.
    allow_sensitive_properties: bool,
}

impl<'a> LogEntry<'a> {
    pub(crate) fn allow_sensitive_properties(mut self, allow: bool) -> Self {
        self.allow_sensitive_properties = allow;
        self
    }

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

    /// Replace the whole properties object. Credential-shaped keys
    /// (see the model-event redaction) are redacted at save time,
    /// at any depth, so a manual entry cannot store a secret the
    /// automatic path would have hidden.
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

    pub async fn save(mut self) -> laravel::Result<Activity> {
        if !self.logger.logging_enabled() {
            return Err(laravel::Error::msg(
                "activity logging is disabled (ACTIVITYLOG_ENABLED=false or set_logging_enabled(false))",
            ));
        }
        let log_name = self
            .log_name
            .unwrap_or_else(|| self.logger.default_log.clone());
        // Validate the final entry, after `tap()` had its chance to
        // change every field: names fit their string columns, the
        // description and properties are bounded, and a subject or
        // causer is a type/id pair or neither, never half a pair.
        validate_log_name(&log_name)?;
        if self.description.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(laravel::Error::msg(format!(
                "activity description exceeds {MAX_DESCRIPTION_CHARS} characters"
            )));
        }
        // Descriptions reach log lines and admin screens: strip
        // every control character (newlines and escapes above all)
        // to a space so one entry cannot forge another there.
        self.description = self
            .description
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        for (label, value) in [
            ("subject type", &self.subject_type),
            ("causer type", &self.causer_type),
            ("event", &self.event),
            ("batch id", &self.batch_uuid),
        ] {
            if let Some(value) = value {
                validate_name(label, value)?;
            }
        }
        if self.subject_type.is_some() != self.subject_id.is_some() {
            return Err(laravel::Error::msg(
                "activity subject needs both a type and an id",
            ));
        }
        if self.causer_type.is_some() != self.causer_id.is_some() {
            return Err(laravel::Error::msg(
                "activity causer needs both a type and an id",
            ));
        }
        if !self.allow_sensitive_properties {
            if let Some(properties) = self.properties.take() {
                self.properties = Some(redact_nested(&properties, 0));
            }
        }
        if let Some(properties) = &self.properties {
            validate_properties(properties)?;
        }
        let now = laravel::now().timestamp();
        let created_at = self.created_at.unwrap_or(now);
        let properties = self.properties.map(|p| p.to_string());
        if let Some(properties) = &properties {
            if properties.len() > MAX_PROPERTIES_BYTES {
                return Err(laravel::Error::msg(format!(
                    "activity properties exceed {MAX_PROPERTIES_BYTES} bytes"
                )));
            }
        }
        let (description, subject_type, subject_id, causer_type, causer_id, event, batch_uuid) = (
            self.description,
            self.subject_type,
            self.subject_id,
            self.causer_type,
            self.causer_id,
            self.event,
            self.batch_uuid,
        );
        // Transaction-wrapped: batch_uuid is shared, so no
        // unique key can dedupe a lost-connection retry.
        let id: Option<i64> = db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO activity_log (log_name, description, subject_type, subject_id, causer_type, causer_id, properties, event, batch_uuid, created_at, updated_at) VALUES ({log_name}, {description}, {subject_type}, {subject_id}, {causer_type}, {causer_id}, {properties}, {event}, {batch_uuid}, {created_at}, {now}) RETURNING id"
            )
            .insert_returning_id()
            .await
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn manual_properties_redact_like_model_events() {
        let cleaned = redact_nested(
            &json!({"password": "hunter2", "deep": {"accessKey": "x"}, "ok": "y"}),
            0,
        );
        assert_eq!(cleaned["password"], json!("[redacted]"));
        assert_eq!(cleaned["deep"]["accessKey"], json!("[redacted]"));
        assert_eq!(cleaned["ok"], json!("y"));
    }
}
