//! Automatic logging of model events, in Spatie Activitylog's shape.
//!
//! Implement [`LogsActivity`] on a model, then call the
//! [`ActivityLogger::log_model_created`] / `log_model_updated` /
//! `log_model_deleted` helpers from the model's `Created` / `Updated` /
//! `Deleted` listeners:
//!
//! ```ignore
//! use laravel::event::{Event, listener};
//! use laravel::model::{Created, Updated, Deleted};
//! use laravel::container::Inject;
//! use rupirate_activitylog::{ActivityLogger, LogsActivity};
//!
//! #[listener]
//! async fn log_post_created(
//!     event: Event<Created<Post>>,
//!     logger: Inject<ActivityLogger>,
//! ) -> laravel::Result<()> {
//!     logger.log_model_created(&event.model, None).await?;
//!     Ok(())
//! }
//!
//! #[listener]
//! async fn log_post_updated(
//!     event: Event<Updated<Post>>,
//!     logger: Inject<ActivityLogger>,
//! ) -> laravel::Result<()> {
//!     logger
//!         .log_model_updated(&event.model, &event.changes, None)
//!         .await?;
//!     Ok(())
//! }
//! ```
//!
//! The framework dispatches these events after single-model writes, and
//! `Updated` carries `changes` with the old and new value of every
//! changed column. Bulk updates never instantiate models, so they do not
//! dispatch events and are not logged; load the models and update them
//! one by one when the audit trail must see them.

use std::collections::HashSet;
use std::sync::Arc;

use laravel::db::Value as DbValue;
use laravel::model::{Changes, Model};
use serde_json::{json, Map, Value};

use crate::activity::Activity;
use crate::logger::ActivityLogger;

/// Convert one framework database value to JSON for the audit log.
///
/// Dates, times, and timestamps become ISO strings, decimals become
/// exact strings (never lossy floats), UUIDs and ULIDs become strings,
/// and binary becomes a byte array. A JSON column becomes `null`: the
/// framework keeps a JSON value encoded and opaque (`EncodedJson` has
/// no public reader), so its content cannot be recovered from a
/// `Changes` entry. Models with JSON columns that must be audited
/// should override [`LogsActivity::activity_attributes`] with a
/// serde-based map, or call
/// [`ActivityLogger::log_model_updated_with_maps`] with maps built by
/// hand.
/// Largest binary or vector value recorded element by element.
/// Past this the audit entry records the size instead of the
/// content: a blob column must not expand into a multi-megabyte
/// JSON array in every activity row that touches it.
const MAX_RECORDED_ELEMENTS: usize = 8_192;

pub fn db_value_to_json(value: &DbValue<'_>) -> Value {
    match value {
        DbValue::Boolean(value) => json!(value),
        DbValue::SmallInteger(value) => json!(value),
        DbValue::Integer(value) => json!(value),
        DbValue::BigInteger(value) => json!(value),
        DbValue::UnsignedInteger(value) => json!(value),
        DbValue::Real(value) => json!(value),
        DbValue::Double(value) => json!(value),
        DbValue::Text(value) => json!(value.as_deref()),
        DbValue::Binary(Some(bytes)) if bytes.len() > MAX_RECORDED_ELEMENTS => {
            json!({ "truncated_binary_bytes": bytes.len() })
        }
        DbValue::Binary(Some(bytes)) => Value::Array(bytes.iter().map(|b| json!(b)).collect()),
        DbValue::Binary(None) => Value::Null,
        DbValue::Date(value) => json!(value.map(|v| v.to_string())),
        DbValue::Time(value) => json!(value.map(|v| v.to_string())),
        DbValue::DateTime(value) => json!(value.map(|v| v.to_string())),
        DbValue::Timestamp(value) => json!(value.map(|v| v.to_string())),
        DbValue::Decimal(value) => json!(value.as_deref().map(|v| v.to_string())),
        DbValue::Json(_) => Value::Null,
        DbValue::Uuid(value) => json!(value.map(|v| v.to_string())),
        DbValue::Ulid(value) => json!(value.map(|v| v.to_string())),
        DbValue::Vector(Some(vector)) if vector.len() > MAX_RECORDED_ELEMENTS => {
            json!({ "truncated_vector_elements": vector.len() })
        }
        DbValue::Vector(Some(vector)) => Value::Array(vector.iter().map(|v| json!(v)).collect()),
        DbValue::Vector(None) => Value::Null,
        // A future framework variant has no JSON shape yet: record null
        // rather than failing the whole audit write.
        _ => Value::Null,
    }
}

/// Whether an attribute name looks like a credential or other
/// value that must never be copied into the audit table. The name
/// is normalized first (camelCase split, `_`/`-`/`.` dropped,
/// lowercased), so `privateKey`, `private_key`, and `private-key`
/// all match, as do `creditCard` and `recoveryCode`. Short needles
/// (`pin`, `pwd`, `seed`, `salt`, ...) must be a whole token, so
/// `shipping_address` is not redacted for containing `pin`.
pub(crate) fn is_sensitive_name(name: &str) -> bool {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut previous_lower = false;
    for ch in name.chars() {
        if ch.is_ascii_uppercase() && previous_lower && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        if ch.is_ascii_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
            previous_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        } else {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            previous_lower = false;
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    const SHORT: &[&str] = &["pwd", "pin", "cvv", "ssn", "otp", "seed", "salt"];
    if tokens.iter().any(|token| SHORT.contains(&token.as_str())) {
        return true;
    }
    let joined = tokens.concat();
    [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "privatekey",
        "creditcard",
        "cardnumber",
        "authorization",
        "credential",
        "cookie",
        "session",
        "recoverycode",
        "accesskey",
        "signingkey",
        "masterkey",
        "mnemonic",
        "bearer",
        "verificationcode",
        "backupcode",
        "dsn",
        "jwt",
    ]
    .iter()
    .any(|needle| joined.contains(needle))
}

/// Clone `value` with every credential-shaped object key, at
/// any depth, replaced by `[redacted]`. Depth-capped so a
/// hostile nested value cannot recurse without bound.
pub(crate) fn redact_nested(value: &Value, depth: usize) -> Value {
    if depth > 32 {
        return Value::String("[redacted]".to_string());
    }
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let value = if is_sensitive_name(key) {
                        Value::String("[redacted]".to_string())
                    } else {
                        redact_nested(value, depth + 1)
                    };
                    (key.clone(), value)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| redact_nested(item, depth + 1))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Per-model options for automatic event logging, in the shape of
/// Spatie's `LogOptions`. Start from [`LogOptions::defaults`] and chain
/// the fluent methods.
pub struct LogOptions {
    log_only: Option<Vec<String>>,
    log_except: Vec<String>,
    redact: Vec<String>,
    allow_sensitive_values: bool,
    log_only_dirty: bool,
    dont_log_if_changed_only: Vec<String>,
    dont_submit_empty_logs: bool,
    log_name: Option<String>,
    record_events: Option<Vec<String>>,
    description_for_event: Arc<dyn Fn(&str) -> String + Send + Sync>,
}

impl Default for LogOptions {
    fn default() -> Self {
        Self::defaults()
    }
}

impl LogOptions {
    /// Sensible defaults: log every attribute of `created`, `updated`,
    /// and `deleted`, with the event name as the description.
    /// Sensitive-named attributes are redacted (see
    /// [`LogOptions::redact`]).
    pub fn defaults() -> Self {
        Self {
            log_only: None,
            log_except: Vec::new(),
            redact: Vec::new(),
            allow_sensitive_values: false,
            log_only_dirty: false,
            dont_log_if_changed_only: Vec::new(),
            dont_submit_empty_logs: false,
            log_name: None,
            record_events: None,
            description_for_event: Arc::new(|event| event.to_string()),
        }
    }

    /// Log only these attributes. `"*"` means every attribute.
    pub fn log_only(mut self, attributes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.log_only = Some(attributes.into_iter().map(Into::into).take(1_000).collect());
        self
    }

    /// Log every attribute, clearing any earlier `log_only` and
    /// `log_except` lists.
    pub fn log_all(mut self) -> Self {
        self.log_only = None;
        self.log_except.clear();
        self
    }

    /// Never log these attributes, even with a wildcard or `log_all`.
    pub fn log_except(mut self, attributes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.log_except = attributes.into_iter().map(Into::into).take(1_000).collect();
        self
    }

    /// Record these attributes as changed, but store `"[redacted]"`
    /// instead of their values. Use it for personal data the audit
    /// trail must notice without keeping (an email address, a
    /// phone number). Attributes whose names look sensitive
    /// (`password`, `remember_token`, anything containing `secret`,
    /// `token`, `api_key`, `private_key`, `credit_card`, `cvv`, or
    /// `ssn`) are redacted by default, so automatic logging never
    /// copies a credential into the audit table; see
    /// [`LogOptions::allow_sensitive_values`] to opt out.
    pub fn redact(mut self, attributes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.redact = attributes.into_iter().map(Into::into).take(1_000).collect();
        self
    }

    /// Store sensitive-named attributes (see [`LogOptions::redact`])
    /// with their real values. Only for a model whose `token` or
    /// `secret` column is not actually a credential.
    pub fn allow_sensitive_values(mut self) -> Self {
        self.allow_sensitive_values = true;
        self
    }

    /// On updates, log only the attributes that actually changed.
    pub fn log_only_dirty(mut self) -> Self {
        self.log_only_dirty = true;
        self
    }

    /// Skip the update entirely when only these attributes changed.
    pub fn dont_log_if_attributes_changed_only(
        mut self,
        attributes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.dont_log_if_changed_only =
            attributes.into_iter().map(Into::into).take(1_000).collect();
        self
    }

    /// Skip the entry when no attribute is left to log after filtering.
    pub fn dont_submit_empty_logs(mut self) -> Self {
        self.dont_submit_empty_logs = true;
        self
    }

    /// Write this model's entries to another log instead of the default.
    pub fn use_log_name(mut self, log_name: impl Into<String>) -> Self {
        self.log_name = Some(log_name.into());
        self
    }

    /// Only these events are recorded (default: created, updated,
    /// deleted).
    pub fn record_events(mut self, events: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.record_events = Some(events.into_iter().map(Into::into).take(1_000).collect());
        self
    }

    /// These events are never recorded.
    pub fn do_not_record_events(
        mut self,
        events: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let excluded: HashSet<String> = events.into_iter().map(Into::into).collect();
        let kept: Vec<String> = ["created", "updated", "deleted"]
            .iter()
            .filter(|event| !excluded.contains(**event))
            .map(|event| event.to_string())
            .collect();
        self.record_events = Some(kept);
        self
    }

    /// Build the description from the event name, like upstream's
    /// `setDescriptionForEvent()`.
    pub fn set_description_for_event(
        mut self,
        description: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> Self {
        self.description_for_event = Arc::new(description);
        self
    }

    /// Whether this event is recorded at all.
    pub fn records(&self, event: &str) -> bool {
        match &self.record_events {
            Some(events) => events.iter().any(|name| name == event),
            None => matches!(event, "created" | "updated" | "deleted"),
        }
    }

    fn description(&self, event: &str) -> String {
        (self.description_for_event)(event)
    }

    /// Apply the attribute filters to a before/after pair. Returns
    /// `None` when the entry must not be written at all (only the
    /// ignored attributes changed, or nothing is left to log and
    /// `dont_submit_empty_logs` is set).
    fn filter(
        &self,
        old: &Map<String, Value>,
        new: &Map<String, Value>,
        changed: &HashSet<String>,
    ) -> Option<(Map<String, Value>, Map<String, Value>)> {
        if !changed.is_empty()
            && !self.dont_log_if_changed_only.is_empty()
            && changed.iter().all(|key| {
                self.dont_log_if_changed_only
                    .iter()
                    .any(|ignored| ignored == key)
            })
        {
            return None;
        }
        let keep = |key: &str| -> bool {
            if let Some(only) = &self.log_only {
                if !only.iter().any(|name| name == "*" || name == key) {
                    return false;
                }
            }
            if self.log_except.iter().any(|name| name == key) {
                return false;
            }
            if self.log_only_dirty && !changed.contains(key) {
                return false;
            }
            true
        };
        let mut old_filtered = Map::new();
        let mut new_filtered = Map::new();
        for key in old
            .keys()
            .map(String::as_str)
            .chain(new.keys().map(String::as_str))
            .collect::<HashSet<_>>()
        {
            if !keep(key) {
                continue;
            }
            let redact = self.redact.iter().any(|name| name == key)
                || (!self.allow_sensitive_values && is_sensitive_name(key));
            // A nested object (a JSON column) can carry its own
            // credential-shaped keys: redact those recursively
            // instead of copying the whole value into the log.
            let clean = |value: &Value| {
                if redact {
                    Value::String("[redacted]".to_string())
                } else if self.allow_sensitive_values {
                    value.clone()
                } else {
                    redact_nested(value, 0)
                }
            };
            if let Some(value) = old.get(key) {
                old_filtered.insert(key.to_string(), clean(value));
            }
            if let Some(value) = new.get(key) {
                new_filtered.insert(key.to_string(), clean(value));
            }
        }
        if self.dont_submit_empty_logs && new_filtered.is_empty() && old_filtered.is_empty() {
            return None;
        }
        Some((old_filtered, new_filtered))
    }
}

/// A model whose creates, updates, and deletes are logged automatically.
///
/// Implement it on a model and call the `log_model_*` helpers from the
/// model's `Created` / `Updated` / `Deleted` listeners. Only
/// [`LogsActivity::activity_subject_id`] is required; the rest have
/// defaults that suit a plain `#[model]` struct:
///
/// - the subject type is the model's morph name (`Post` becomes
///   `"post"`, from `Model::META.morph`);
/// - the attributes are the model's real columns, read through
///   `Model::META.columns` (relation fields are not columns, so they
///   are never logged);
/// - the options are [`LogOptions::defaults`].
///
/// Override [`LogsActivity::activity_attributes`] when a column needs a
/// different JSON shape (notably JSON columns, which the default reads
/// as `null`; see [`db_value_to_json`]).
pub trait LogsActivity: Model {
    /// The model's id, stored as the activity's `subject_id`.
    fn activity_subject_id(&self) -> i64;

    /// The subject type stored on the activity. Defaults to the model's
    /// morph name.
    fn activity_subject_type(&self) -> String {
        Self::META.morph.to_string()
    }

    /// The model's attributes as a JSON map, used as the `attributes`
    /// (and, for updates, the base of the `old` map). Defaults to the
    /// model's columns converted with [`db_value_to_json`].
    fn activity_attributes(&self) -> Map<String, Value> {
        let mut map = Map::new();
        for field in Self::META.columns {
            map.insert(
                field.name.to_string(),
                db_value_to_json(&(field.value)(self)),
            );
        }
        map
    }

    /// This model's [`LogOptions`].
    fn activity_options(&self) -> LogOptions {
        LogOptions::defaults()
    }
}

#[allow(deprecated)] // concept class delegates here
impl ActivityLogger {
    /// Log a model's creation. Returns `None` (without writing) when
    /// logging is off, the options do not record `created`, or the
    /// entry is suppressed by the options.
    #[deprecated(since = "0.3.0", note = "use `logger.model_events().created(...)`")]
    pub async fn log_model_created<M: LogsActivity>(
        &self,
        model: &M,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        let attributes = model.activity_attributes();
        let changed: HashSet<String> = attributes.keys().cloned().collect();
        self.log_model_event(model, "created", &Map::new(), &attributes, &changed, causer)
            .await
    }

    /// Log a model's update from the framework's `Updated` changes.
    /// Returns `None` (without writing) when logging is off, the
    /// options do not record `updated`, or the entry is suppressed by
    /// the options.
    ///
    /// # Panics
    ///
    /// Panics in a queued listener, because a queued `Updated` event
    /// holds only the names of the changed columns, not their values;
    /// read the values in a listener that is not queued.
    #[deprecated(since = "0.3.0", note = "use `logger.model_events().updated(...)`")]
    pub async fn log_model_updated<M: LogsActivity>(
        &self,
        model: &M,
        changes: &Changes<M>,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        let mut old = model.activity_attributes();
        let mut changed = HashSet::new();
        for change in changes.iter() {
            old.insert(change.column.to_string(), db_value_to_json(&change.old));
            changed.insert(change.column.to_string());
        }
        let new = model.activity_attributes();
        self.log_model_event(model, "updated", &old, &new, &changed, causer)
            .await
    }

    /// Log a model's update from hand-built before/after maps, for
    /// callers that already have the values (for example models with
    /// JSON columns, whose values the `Changes` conversion reads as
    /// `null`; see [`db_value_to_json`]).
    #[deprecated(
        since = "0.3.0",
        note = "use `logger.model_events().updated_with_maps(...)`"
    )]
    pub async fn log_model_updated_with_maps<M: LogsActivity>(
        &self,
        model: &M,
        old: &Map<String, Value>,
        new: &Map<String, Value>,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        let changed: HashSet<String> = old
            .keys()
            .chain(new.keys())
            .filter(|key| old.get(*key) != new.get(*key))
            .map(|key| key.to_string())
            .collect();
        self.log_model_event(model, "updated", old, new, &changed, causer)
            .await
    }

    /// Log a model's deletion. Returns `None` (without writing) when
    /// logging is off, the options do not record `deleted`, or the
    /// entry is suppressed by the options.
    #[deprecated(since = "0.3.0", note = "use `logger.model_events().deleted(...)`")]
    pub async fn log_model_deleted<M: LogsActivity>(
        &self,
        model: &M,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        let attributes = model.activity_attributes();
        let changed: HashSet<String> = attributes.keys().cloned().collect();
        self.log_model_event(model, "deleted", &Map::new(), &attributes, &changed, causer)
            .await
    }

    async fn log_model_event<M: LogsActivity>(
        &self,
        model: &M,
        event: &str,
        old: &Map<String, Value>,
        new: &Map<String, Value>,
        changed: &HashSet<String>,
        causer: Option<(&str, i64)>,
    ) -> laravel::Result<Option<Activity>> {
        if !self.logging_enabled() {
            return Ok(None);
        }
        let options = model.activity_options();
        if !options.records(event) {
            return Ok(None);
        }
        let Some((old, new)) = options.filter(old, new, changed) else {
            return Ok(None);
        };
        let properties = if event == "updated" {
            crate::activity::diff(&old, &new)
        } else {
            json!({ "attributes": new, "old": old })
        };
        let mut entry = self
            .log(options.description(event))
            .allow_sensitive_properties(options.allow_sensitive_values)
            .performed_on(model.activity_subject_type(), model.activity_subject_id())
            .with_properties(properties)
            .event(event);
        if let Some(log_name) = &options.log_name {
            entry = entry.in_log(log_name.clone());
        }
        if let Some((causer_type, causer_id)) = causer {
            entry = entry.caused_by(causer_type, causer_id);
        }
        Ok(Some(entry.save().await?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use laravel::model::model;
    use laravel::time::Timestamp;
    use serde_json::json;

    #[model]
    pub struct TestItem {
        pub id: i64,
        pub title: String,
        pub views: i64,
        pub score: Option<f64>,
        pub created_at: Timestamp,
        pub updated_at: Timestamp,
    }

    impl LogsActivity for TestItem {
        fn activity_subject_id(&self) -> i64 {
            self.id
        }
    }

    fn item(id: i64, title: &str, views: i64) -> TestItem {
        TestItem {
            id,
            title: title.to_string(),
            views,
            score: None,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
            __connection: Default::default(),
        }
    }

    #[test]
    fn default_attributes_read_real_columns() {
        let attributes = item(7, "Hello", 3).activity_attributes();
        assert_eq!(attributes["id"], json!(7));
        assert_eq!(attributes["title"], json!("Hello"));
        assert_eq!(attributes["views"], json!(3));
        assert_eq!(attributes["score"], Value::Null);
        assert_eq!(attributes["created_at"], json!("1970-01-01T00:00:00Z"));
    }

    #[test]
    fn subject_type_defaults_to_morph_name() {
        assert_eq!(item(1, "x", 0).activity_subject_type(), "test_item");
    }

    #[test]
    fn db_value_to_json_covers_scalar_types() {
        assert_eq!(db_value_to_json(&DbValue::Boolean(Some(true))), json!(true));
        assert_eq!(db_value_to_json(&DbValue::BigInteger(Some(-5))), json!(-5));
        assert_eq!(db_value_to_json(&DbValue::Double(Some(1.5))), json!(1.5));
        assert_eq!(
            db_value_to_json(&DbValue::Text(Some("hi".into()))),
            json!("hi")
        );
        assert_eq!(db_value_to_json(&DbValue::Text(None)), Value::Null);
        let decimal: laravel::numeric::Decimal = "19.99".parse().unwrap();
        assert_eq!(
            db_value_to_json(&DbValue::Decimal(Some(std::borrow::Cow::Owned(decimal)))),
            json!("19.99")
        );
        assert_eq!(
            db_value_to_json(&DbValue::Json(None)),
            Value::Null,
            "JSON values are opaque to this crate and read as null"
        );
    }

    #[test]
    fn changes_between_two_models_convert_to_json() {
        let before = item(1, "Old", 1);
        let after = item(1, "New", 1);
        let changes = Changes::between(before, after);
        let columns: Vec<&str> = changes.columns().collect();
        assert_eq!(columns, vec!["title"]);
        let mut old = Map::new();
        let mut new = Map::new();
        for change in changes.iter() {
            old.insert(change.column.to_string(), db_value_to_json(&change.old));
            new.insert(change.column.to_string(), db_value_to_json(&change.new));
        }
        assert_eq!(old["title"], json!("Old"));
        assert_eq!(new["title"], json!("New"));
    }

    #[test]
    fn log_options_log_only_and_except_filter() {
        let options = LogOptions::defaults()
            .log_only(["title", "views"])
            .log_except(["views"]);
        let old = Map::new();
        let mut new = Map::new();
        new.insert("title".to_string(), json!("T"));
        new.insert("views".to_string(), json!(2));
        new.insert("id".to_string(), json!(1));
        let changed: HashSet<String> = ["title".to_string()].into_iter().collect();
        let (old, new) = options.filter(&old, &new, &changed).unwrap();
        assert_eq!(new, json!({ "title": "T" }).as_object().unwrap().clone());
        assert!(old.is_empty());
    }

    #[test]
    fn log_options_only_dirty_keeps_changed_keys() {
        let options = LogOptions::defaults().log_only_dirty();
        let mut old = Map::new();
        old.insert("title".to_string(), json!("Old"));
        old.insert("views".to_string(), json!(1));
        let mut new = Map::new();
        new.insert("title".to_string(), json!("New"));
        new.insert("views".to_string(), json!(1));
        let changed: HashSet<String> = ["title".to_string()].into_iter().collect();
        let (_, new) = options.filter(&old, &new, &changed).unwrap();
        assert_eq!(new.keys().collect::<Vec<_>>(), vec!["title"]);
    }

    #[test]
    fn log_options_dont_log_if_changed_only_skips() {
        let options = LogOptions::defaults().dont_log_if_attributes_changed_only(["updated_at"]);
        let old = Map::new();
        let new = Map::new();
        let changed: HashSet<String> = ["updated_at".to_string()].into_iter().collect();
        assert!(options.filter(&old, &new, &changed).is_none());
        let changed: HashSet<String> = ["updated_at".to_string(), "title".to_string()]
            .into_iter()
            .collect();
        assert!(options.filter(&old, &new, &changed).is_some());
    }

    #[test]
    fn log_options_dont_submit_empty_logs_skips() {
        let options = LogOptions::defaults()
            .log_only(["missing"])
            .dont_submit_empty_logs();
        let old = Map::new();
        let mut new = Map::new();
        new.insert("title".to_string(), json!("T"));
        let changed: HashSet<String> = ["title".to_string()].into_iter().collect();
        assert!(options.filter(&old, &new, &changed).is_none());
    }

    #[test]
    fn log_options_record_events_filters() {
        let options = LogOptions::defaults().record_events(["deleted"]);
        assert!(!options.records("created"));
        assert!(options.records("deleted"));
        let options = LogOptions::defaults().do_not_record_events(["created"]);
        assert!(!options.records("created"));
        assert!(options.records("updated"));
        assert!(options.records("deleted"));
    }

    #[test]
    fn log_options_redact_sensitive_values_by_default() {
        let options = LogOptions::defaults().redact(["email"]);
        let mut old = Map::new();
        old.insert("password".to_string(), json!("old-hash"));
        old.insert("email".to_string(), json!("a@example.com"));
        old.insert("title".to_string(), json!("Old"));
        let mut new = Map::new();
        new.insert("password".to_string(), json!("new-hash"));
        new.insert("email".to_string(), json!("b@example.com"));
        new.insert("title".to_string(), json!("New"));
        let changed: HashSet<String> = ["password", "email", "title"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (old, new) = options.filter(&old, &new, &changed).unwrap();
        assert_eq!(old["password"], json!("[redacted]"));
        assert_eq!(new["password"], json!("[redacted]"));
        assert_eq!(new["email"], json!("[redacted]"));
        assert_eq!(new["title"], json!("New"));
        // The opt-out stores real values again.
        let options = LogOptions::defaults().allow_sensitive_values();
        let (_, new) = options.filter(&Map::new(), &new, &changed).unwrap();
        assert_eq!(new["password"], json!("[redacted]")); // input was already redacted
        let mut raw = Map::new();
        raw.insert("api_token".to_string(), json!("tok-123"));
        let (_, new) = options.filter(&Map::new(), &raw, &changed).unwrap();
        assert_eq!(new["api_token"], json!("tok-123"));
    }

    #[test]
    fn log_options_custom_description() {
        let options =
            LogOptions::defaults().set_description_for_event(|event| format!("a post was {event}"));
        assert_eq!(options.description("created"), "a post was created");
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn sensitive_names_normalize_camel_case_and_separators() {
        for name in [
            "privateKey",
            "accessKey",
            "creditCard",
            "cardNumber",
            "recoveryCode",
            "private-key",
            "pwd",
            "passphrase",
            "user_pin",
            "signing_key",
            "masterKey",
            "mnemonic",
            "bearer",
            "verification_code",
            "backupCode",
            "seed_phrase",
            "password_salt",
        ] {
            assert!(is_sensitive_name(name), "{name}");
        }
        assert!(!is_sensitive_name("shipping_address"));
        assert!(!is_sensitive_name("title"));
        let cleaned = redact_nested(
            &json!({"nested": {"privateKey": "x", "ok": 1}, "list": [{"pin": "1234"}]}),
            0,
        );
        assert_eq!(cleaned["nested"]["privateKey"], json!("[redacted]"));
        assert_eq!(cleaned["nested"]["ok"], json!(1));
        assert_eq!(cleaned["list"][0]["pin"], json!("[redacted]"));
    }

    #[test]
    fn audit_nested_sensitive_values_are_redacted() {
        let options = LogOptions::defaults();
        let mut new = Map::new();
        new.insert(
            "meta".to_string(),
            json!({"password": "hunter2", "nested": {"api_token": "tok-123"}, "title": "ok"}),
        );
        new.insert("authorization".to_string(), json!("Bearer abc"));
        new.insert("cookie".to_string(), json!("session=abc"));
        new.insert("otp_code".to_string(), json!("123456"));
        let changed: HashSet<String> = ["meta", "authorization", "cookie", "otp_code"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (_, new) = options.filter(&Map::new(), &new, &changed).unwrap();
        let rendered = new["meta"].to_string();
        assert!(!rendered.contains("hunter2"), "{rendered}");
        assert!(!rendered.contains("tok-123"), "{rendered}");
        assert!(rendered.contains("ok"), "{rendered}");
        assert_eq!(new["authorization"], json!("[redacted]"));
        assert_eq!(new["cookie"], json!("[redacted]"));
        assert_eq!(new["otp_code"], json!("[redacted]"));
    }
}
