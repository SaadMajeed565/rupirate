//! Where settings live: a database table, or plain memory.
//!
//! The [`SettingsStore`] trait is the seam between the typed [`Settings`]
//! service and its storage. [`DatabaseStore`] is the default — one row
//! per key, values as JSON text. [`MemoryStore`] keeps everything in a
//! `HashMap` and is handy for tests or for apps with no database.

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

use std::future::Future;

use laravel::db;
use serde_json::Value;

use crate::settings::{check_value_size, validate_key, MAX_VALUE_BYTES};

/// One row of the settings table.
#[derive(Debug, db::FromRow)]
struct SettingRow {
    key: String,
    value: String,
}

/// One row's lock flag.
#[derive(Debug, db::FromRow)]
struct LockedRow {
    locked: bool,
}

/// One row's key.
#[derive(Debug, db::FromRow)]
struct KeyRow {
    key: String,
}

/// The storage a [`Settings`](crate::Settings) service reads and writes.
///
/// Every method is async because the database store is. Implement
/// it to plug in your own storage through
/// [`Settings::from_store`](crate::Settings::from_store); the service
/// adds key validation, lock checks, caching, and events on top.
pub trait SettingsStore: Send + Sync {
    /// All settings, as key → JSON value.
    fn all(&self) -> impl Future<Output = laravel::Result<HashMap<String, Value>>> + Send;

    /// One setting's JSON value, or `None`.
    fn get(&self, key: &str) -> impl Future<Output = laravel::Result<Option<Value>>> + Send;

    /// Write one setting, creating it when it doesn't exist yet.
    fn set(&self, key: &str, value: &Value) -> impl Future<Output = laravel::Result<()>> + Send;

    /// Delete one setting. Returns whether a row was there.
    fn forget(&self, key: &str) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// Whether `key` is locked against writes and deletes.
    fn is_locked(&self, key: &str) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// Every locked key.
    fn locked_keys(&self) -> impl Future<Output = laravel::Result<Vec<String>>> + Send;

    /// Lock `key` so it can't be written or deleted until unlocked.
    /// Returns whether the key exists (a missing key can't be locked).
    fn lock(&self, key: &str) -> impl Future<Output = laravel::Result<bool>> + Send;

    /// Unlock `key`. Returns whether the key exists.
    fn unlock(&self, key: &str) -> impl Future<Output = laravel::Result<bool>> + Send;
}

/// The database store: one row per key in the configured table.
///
/// The table is created by the package's migrations
/// (`database/migrations/`): `id`, `key` (unique), `value` (JSON text),
/// `locked` (boolean, default false). Values are stored as JSON so any
/// serializable type round-trips.
#[derive(Debug, Clone)]
pub struct DatabaseStore {
    table: String,
}

impl DatabaseStore {
    /// A store reading the given table.
    ///
    /// The table name is restricted to a safe SQL identifier
    /// (`[A-Za-z_][A-Za-z0-9_]*`, max 64 chars) so a misconfigured
    /// `SETTINGS_TABLE` cannot inject into the query builder.
    pub fn new(table: impl Into<String>) -> Self {
        let table = table.into();
        // Fail loudly at boot: silently falling back to the default
        // table would read and write a different table than the one
        // configured.
        assert!(
            is_safe_table_name(&table),
            "settings table name {table:?} must be a plain SQL identifier ([A-Za-z_][A-Za-z0-9_]*, at most 64 chars)"
        );
        Self { table }
    }

    fn table(&self) -> db::Builder {
        db::table(self.table.as_str())
    }
}

impl SettingsStore for DatabaseStore {
    async fn all(&self) -> laravel::Result<HashMap<String, Value>> {
        let rows = self.table().get::<SettingRow>().await?;
        let mut out = HashMap::with_capacity(rows.len());
        for row in rows {
            validate_key(&row.key).map_err(|error| {
                laravel::Error::msg(format!(
                    "setting row `{}` in `{}` has an invalid key: {error}",
                    row.key, self.table
                ))
            })?;
            check_stored_size(&row.key, &self.table, &row.value)?;
            let value: Value = serde_json::from_str(&row.value).map_err(|_| {
                laravel::Error::msg(format!(
                    "setting `{}` in `{}` has invalid JSON",
                    row.key, self.table
                ))
            })?;
            out.insert(row.key, value);
        }
        Ok(out)
    }

    async fn get(&self, key: &str) -> laravel::Result<Option<Value>> {
        validate_key(key)?;
        let row = self
            .table()
            .filter(db::col("key").eq(key))
            .first::<SettingRow>()
            .await?;
        match row {
            None => Ok(None),
            Some(row) => {
                validate_key(&row.key).map_err(|error| {
                    laravel::Error::msg(format!(
                        "setting row `{}` in `{}` has an invalid key: {error}",
                        row.key, self.table
                    ))
                })?;
                check_stored_size(&row.key, &self.table, &row.value)?;
                let value: Value = serde_json::from_str(&row.value).map_err(|_| {
                    laravel::Error::msg(format!(
                        "setting `{}` in `{}` has invalid JSON",
                        row.key, self.table
                    ))
                })?;
                Ok(Some(value))
            }
        }
    }

    async fn set(&self, key: &str, value: &Value) -> laravel::Result<()> {
        validate_key(key)?;
        let json = serde_json::to_string(value)
            .map_err(|_| laravel::Error::msg(format!("setting `{key}` can't be stored as JSON")))?;
        if json.len() > MAX_VALUE_BYTES {
            return Err(laravel::Error::msg(format!(
                "setting `{key}` is {} bytes as JSON, over the {MAX_VALUE_BYTES} byte limit",
                json.len()
            )));
        }
        // Atomic upsert, not update_or_insert (exists-check +
        // insert): under Laravel Rust 0.5 lost-connection retry
        // the insert half could commit then error on the unique
        // key, reporting failure for a stored value.
        self.table()
            .upsert(db::values! { key: key, value: json }, ["key"], ["value"])
            .await?;
        Ok(())
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        let deleted = self.table().filter(db::col("key").eq(key)).delete().await?;
        Ok(deleted > 0)
    }

    async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        let row = self
            .table()
            .filter(db::col("key").eq(key))
            .first::<LockedRow>()
            .await?;
        Ok(row.map(|row| row.locked).unwrap_or(false))
    }

    async fn locked_keys(&self) -> laravel::Result<Vec<String>> {
        let rows = self
            .table()
            .filter(db::col("locked").eq(true))
            .get::<KeyRow>()
            .await?;
        Ok(rows.into_iter().map(|row| row.key).collect())
    }

    async fn lock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        // Existence is checked separately: an update that changes
        // nothing (already locked) reports zero affected rows on
        // some drivers, but the key still exists.
        if self.get(key).await?.is_none() {
            return Ok(false);
        }
        self.table()
            .filter(db::col("key").eq(key))
            .update(db::values! { locked: true })
            .await?;
        Ok(true)
    }

    async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        if self.get(key).await?.is_none() {
            return Ok(false);
        }
        self.table()
            .filter(db::col("key").eq(key))
            .update(db::values! { locked: false })
            .await?;
        Ok(true)
    }
}

/// The memory store: everything in a `HashMap`, gone on restart.
///
/// Useful for tests, and for apps with no database (`SETTINGS_DRIVER=memory`).
pub struct MemoryStore {
    values: RwLock<HashMap<String, Value>>,
    locked: RwLock<HashSet<String>>,
}

impl std::fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.values.read().map(|guard| guard.len()).unwrap_or(0);
        f.debug_struct("MemoryStore")
            .field("values", &format!("<{count} settings redacted>"))
            .finish()
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self {
            values: RwLock::new(HashMap::new()),
            locked: RwLock::new(HashSet::new()),
        }
    }
}

impl MemoryStore {
    /// An empty memory store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SettingsStore for MemoryStore {
    async fn all(&self) -> laravel::Result<HashMap<String, Value>> {
        Ok(self
            .values
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }

    async fn get(&self, key: &str) -> laravel::Result<Option<Value>> {
        validate_key(key)?;
        Ok(self
            .values
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned())
    }

    async fn set(&self, key: &str, value: &Value) -> laravel::Result<()> {
        validate_key(key)?;
        check_value_size(key, value)?;
        self.values
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_owned(), value.clone());
        Ok(())
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        self.locked
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        Ok(self
            .values
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key)
            .is_some())
    }

    async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        Ok(self
            .locked
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(key))
    }

    async fn locked_keys(&self) -> laravel::Result<Vec<String>> {
        Ok(self
            .locked
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect())
    }

    async fn lock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        if !self
            .values
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(key)
        {
            return Ok(false);
        }
        self.locked
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_owned());
        Ok(true)
    }

    async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        if !self
            .values
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(key)
        {
            return Ok(false);
        }
        self.locked
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        // The key exists (checked above), locked or not.
        Ok(true)
    }
}

#[cfg(test)]
mod store_security_tests {
    use super::*;

    #[tokio::test]
    async fn debug_does_not_leak_setting_values() {
        let store = MemoryStore::new();
        store
            .set("secret.api_key", &Value::String("hunter2".into()))
            .await
            .unwrap();
        let debug = format!("{store:?}");
        assert!(!debug.contains("hunter2"));
        assert!(debug.contains("redacted"));
    }
}

/// A stored row far over the write cap was not written through this
/// crate; refuse it instead of caching an unbounded value. The
/// allowance covers an encrypted marker around a max-size value.
fn check_stored_size(key: &str, table: &str, stored: &str) -> laravel::Result<()> {
    if stored.len() > MAX_VALUE_BYTES * 2 {
        return Err(laravel::Error::msg(format!(
            "setting `{key}` in `{table}` is {} bytes, over the stored-value limit",
            stored.len()
        )));
    }
    Ok(())
}

pub(crate) fn is_safe_table_name(table: &str) -> bool {
    let mut chars = table.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    table.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod table_name_tests {
    use super::{is_safe_table_name, DatabaseStore};

    #[test]
    fn rejects_unsafe_table_names() {
        assert!(is_safe_table_name("settings"));
        assert!(is_safe_table_name("app_settings"));
        assert!(!is_safe_table_name(""));
        assert!(!is_safe_table_name("settings;drop"));
        assert!(!is_safe_table_name("settings-table"));
        assert!(!is_safe_table_name("1settings"));
        assert_eq!(
            DatabaseStore::new("custom_settings").table,
            "custom_settings"
        );
    }

    #[test]
    #[should_panic(expected = "plain SQL identifier")]
    fn unsafe_table_name_fails_loudly_instead_of_falling_back() {
        let _ = DatabaseStore::new("settings;drop table users");
    }
}

/// The Redis store: values in one hash, locks in one set, on a named
/// framework Redis connection. Needs the crate's `redis` feature and
/// an application context (the connection comes from the app).
///
/// Keys are `{prefix}:values` and `{prefix}:locked`; the braces are
/// a cluster hash tag, so both keys land in one slot.
#[cfg(feature = "redis")]
#[derive(Debug, Clone)]
pub struct RedisStore {
    connection: String,
    prefix: String,
}

#[cfg(feature = "redis")]
impl RedisStore {
    /// A store on the named connection under `prefix`.
    ///
    /// Panics on an invalid prefix: it becomes part of every Redis
    /// key, so it is restricted to letters, digits, `_`, `-`, and
    /// `:` (at most 128 chars).
    pub fn new(connection: impl Into<String>, prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        assert!(
            is_safe_redis_prefix(&prefix),
            "settings redis prefix {prefix:?} must be letters, digits, `_`, `-`, or `:` (at most 128 chars)"
        );
        Self {
            connection: connection.into(),
            prefix,
        }
    }

    fn values_key(&self) -> String {
        format!("{{{}}}:values", self.prefix)
    }

    fn locked_key(&self) -> String {
        format!("{{{}}}:locked", self.prefix)
    }

    fn connect(&self) -> laravel::Result<laravel::redis::Connection> {
        if laravel::context::Context::current().is_none() {
            return Err(laravel::Error::msg(
                "the redis settings store needs an application context \
                 (a request, a command, or app.scope)",
            ));
        }
        laravel::redis::connection(&self.connection)
    }
}

#[cfg(feature = "redis")]
pub(crate) fn is_safe_redis_prefix(prefix: &str) -> bool {
    !prefix.is_empty()
        && prefix.len() <= 128
        && prefix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'))
}

#[cfg(feature = "redis")]
impl SettingsStore for RedisStore {
    async fn all(&self) -> laravel::Result<HashMap<String, Value>> {
        use laravel::redis::Commands;
        let mut conn = self.connect()?;
        let rows: HashMap<String, String> = conn.hgetall(self.values_key()).await?;
        let mut out = HashMap::with_capacity(rows.len());
        for (key, stored) in rows {
            validate_key(&key).map_err(|error| {
                laravel::Error::msg(format!(
                    "a setting field in redis hash `{}` has an invalid key: {error}",
                    self.values_key()
                ))
            })?;
            check_stored_size(&key, &self.values_key(), &stored)?;
            let value: Value = serde_json::from_str(&stored).map_err(|_| {
                laravel::Error::msg(format!(
                    "setting `{key}` in redis hash `{}` has invalid JSON",
                    self.values_key()
                ))
            })?;
            out.insert(key, value);
        }
        Ok(out)
    }

    async fn get(&self, key: &str) -> laravel::Result<Option<Value>> {
        validate_key(key)?;
        use laravel::redis::Commands;
        let mut conn = self.connect()?;
        let stored: Option<String> = conn.hget(self.values_key(), key).await?;
        match stored {
            None => Ok(None),
            Some(stored) => {
                check_stored_size(key, &self.values_key(), &stored)?;
                let value: Value = serde_json::from_str(&stored).map_err(|_| {
                    laravel::Error::msg(format!(
                        "setting `{key}` in redis hash `{}` has invalid JSON",
                        self.values_key()
                    ))
                })?;
                Ok(Some(value))
            }
        }
    }

    async fn set(&self, key: &str, value: &Value) -> laravel::Result<()> {
        use laravel::redis::Commands;
        validate_key(key)?;
        let json = serde_json::to_string(value)
            .map_err(|_| laravel::Error::msg(format!("setting `{key}` can't be stored as JSON")))?;
        if json.len() > MAX_VALUE_BYTES {
            return Err(laravel::Error::msg(format!(
                "setting `{key}` is {} bytes as JSON, over the {MAX_VALUE_BYTES} byte limit",
                json.len()
            )));
        }
        let mut conn = self.connect()?;
        conn.hset(self.values_key(), key, json).await?;
        Ok(())
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        use laravel::redis::Commands;
        let mut conn = self.connect()?;
        let deleted: usize = conn.hdel(self.values_key(), key).await?;
        conn.srem(self.locked_key(), key).await?;
        Ok(deleted > 0)
    }

    async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        use laravel::redis::Commands;
        let mut conn = self.connect()?;
        Ok(conn.sismember(self.locked_key(), key).await?)
    }

    async fn locked_keys(&self) -> laravel::Result<Vec<String>> {
        use laravel::redis::Commands;
        let mut conn = self.connect()?;
        let keys: std::collections::HashSet<String> = conn.smembers(self.locked_key()).await?;
        Ok(keys.into_iter().collect())
    }

    async fn lock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        use laravel::redis::Commands;
        let mut conn = self.connect()?;
        if !conn.hexists(self.values_key(), key).await? {
            return Ok(false);
        }
        conn.sadd(self.locked_key(), key).await?;
        Ok(true)
    }

    async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        use laravel::redis::Commands;
        let mut conn = self.connect()?;
        if !conn.hexists(self.values_key(), key).await? {
            return Ok(false);
        }
        conn.srem(self.locked_key(), key).await?;
        Ok(true)
    }
}
