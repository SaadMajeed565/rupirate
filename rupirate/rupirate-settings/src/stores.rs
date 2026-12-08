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

use crate::settings::validate_key;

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
/// Every method is async because the database store is. The service
/// holds one of the built-in stores ([`DatabaseStore`] or
/// [`MemoryStore`]) directly; the trait is the seam between them, not
/// a plug-in point for outside stores.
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
        let safe = if is_safe_table_name(&table) {
            table
        } else {
            "settings".to_owned()
        };
        Self { table: safe }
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
        let json = serde_json::to_string(value)
            .map_err(|_| laravel::Error::msg(format!("setting `{key}` can't be stored as JSON")))?;
        self.table()
            .update_or_insert(db::values! { key: key }, db::values! { value: json })
            .await?;
        Ok(())
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        let deleted = self.table().filter(db::col("key").eq(key)).delete().await?;
        Ok(deleted > 0)
    }

    async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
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
        let updated = self
            .table()
            .filter(db::col("key").eq(key))
            .update(db::values! { locked: true })
            .await?;
        Ok(updated > 0)
    }

    async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        let updated = self
            .table()
            .filter(db::col("key").eq(key))
            .update(db::values! { locked: false })
            .await?;
        Ok(updated > 0)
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
        Ok(self
            .values
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned())
    }

    async fn set(&self, key: &str, value: &Value) -> laravel::Result<()> {
        self.values
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_owned(), value.clone());
        Ok(())
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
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
        if !self
            .values
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(key)
        {
            return Ok(false);
        }
        Ok(self
            .locked
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key))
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

fn is_safe_table_name(table: &str) -> bool {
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
        let store = DatabaseStore::new("settings;drop table users");
        // Falls back to the default rather than embedding the payload.
        assert_eq!(store.table, "settings");
        assert_eq!(
            DatabaseStore::new("custom_settings").table,
            "custom_settings"
        );
    }
}
