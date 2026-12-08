//! The typed settings service: `get` / `set` / `has` / `forget` / `all`.
//!
//! Values are any serializable type — strings, numbers, booleans, lists,
//! structs — stored as JSON. Keys are dotted paths (`site.name`,
//! `mail.from.address`); read them back with the same key and the type
//! you stored, or ask for a default instead.
//!
//! Groups bundle one area's settings into a struct
//! ([`SettingsGroup`](crate::SettingsGroup)): `load_group` /
//! `save_group`. Secrets go through `set_encrypted` /
//! `get_encrypted`, which encrypt with the app key. Keys can be
//! locked against writes and deletes. Migrations that bring stored
//! settings in step with the code live on [`Settings::migrator`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::config::SettingsConfig;
use crate::encrypted;
use crate::events::{dispatch_if_in_app, SettingsDeleted, SettingsLoaded, SettingsSaved};
use crate::groups::SettingsGroup;
use crate::migrator::SettingsMigrator;
use crate::stores::{DatabaseStore, MemoryStore, SettingsStore};

/// Why a settings call failed.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The key isn't a valid dotted path (see [`validate_key`]).
    #[error("invalid settings key `{0}`: keys are dotted paths of letters, digits, `_` and `-`")]
    InvalidKey(String),
    /// A prefix for [`Settings::forget_with_prefix`] / [`Settings::all_with_prefix`] is empty
    /// or contains characters that aren't allowed in keys.
    #[error("invalid settings prefix `{0}`: prefixes must be non-empty dotted paths (a trailing `.` is allowed)")]
    InvalidPrefix(String),
    /// The key is locked against writes and deletes.
    #[error("setting `{0}` is locked: unlock it before changing it")]
    Locked(String),
    /// The key already exists (adding a setting that is already stored).
    #[error("setting `{0}` already exists")]
    AlreadyExists(String),
    /// The key isn't set.
    #[error("setting `{0}` is not set")]
    NotFound(String),
    /// The value isn't encrypted (reading a plain value as encrypted,
    /// or decrypting one).
    #[error("setting `{0}` is stored in plain text, not encrypted")]
    NotEncrypted(String),
    /// The value is already encrypted (encrypting it again).
    #[error("setting `{0}` is already encrypted")]
    AlreadyEncrypted(String),
    /// Encryption or decryption can't run: no application context, no
    /// key, or a ciphertext that can't be decrypted.
    #[error("encryption is unavailable: {0}")]
    EncryptionUnavailable(String),
}

/// One cached snapshot: the values, and when they were loaded, so a
/// cache TTL can expire them.
struct CacheEntry {
    values: HashMap<String, Value>,
    loaded_at: Instant,
}

impl CacheEntry {
    fn new(values: HashMap<String, Value>) -> Self {
        Self {
            values,
            loaded_at: Instant::now(),
        }
    }

    fn fresh(&self, ttl: Duration) -> bool {
        ttl.is_zero() || self.loaded_at.elapsed() <= ttl
    }
}

/// The settings service. Resolve it from the container, or build one
/// in-memory for tests:
///
/// ```rust
/// # tokio::runtime::Runtime::new().unwrap().block_on(async {
/// use rupirate_settings::Settings;
///
/// let settings = Settings::in_memory();
/// assert_eq!(
///     settings.get_or("site.name", "Untitled".to_owned()).await.unwrap(),
///     "Untitled"
/// );
/// settings.set("site.name", "Acme").await.unwrap();
/// assert_eq!(
///     settings.get_or("site.name", "Untitled".to_owned()).await.unwrap(),
///     "Acme"
/// );
/// # });
/// ```
///
/// **Cache scope:** the in-memory cache is process-local. A `set` /
/// `forget` on one instance does not invalidate another process's cache
/// — call [`clear_cache`](Self::clear_cache) (or disable caching) when
/// settings are shared across workers.
pub struct Settings {
    store: Store,
    cache_enabled: bool,
    cache_ttl: Duration,
    cache: RwLock<Option<CacheEntry>>,
    /// Bumped on every write so a concurrent `all()` cannot insert a
    /// snapshot that was loaded before the write. The bump happens
    /// *before* the store write: a load that overlaps a write sees the
    /// bump and reloads instead of caching a stale snapshot.
    cache_generation: AtomicU64,
}

/// The storage behind a [`Settings`] service.
enum Store {
    Database(DatabaseStore),
    Memory(MemoryStore),
}

impl SettingsStore for Store {
    async fn all(&self) -> laravel::Result<HashMap<String, Value>> {
        match self {
            Store::Database(store) => store.all().await,
            Store::Memory(store) => store.all().await,
        }
    }

    async fn get(&self, key: &str) -> laravel::Result<Option<Value>> {
        match self {
            Store::Database(store) => store.get(key).await,
            Store::Memory(store) => store.get(key).await,
        }
    }

    async fn set(&self, key: &str, value: &Value) -> laravel::Result<()> {
        match self {
            Store::Database(store) => store.set(key, value).await,
            Store::Memory(store) => store.set(key, value).await,
        }
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        match self {
            Store::Database(store) => store.forget(key).await,
            Store::Memory(store) => store.forget(key).await,
        }
    }

    async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
        match self {
            Store::Database(store) => store.is_locked(key).await,
            Store::Memory(store) => store.is_locked(key).await,
        }
    }

    async fn locked_keys(&self) -> laravel::Result<Vec<String>> {
        match self {
            Store::Database(store) => store.locked_keys().await,
            Store::Memory(store) => store.locked_keys().await,
        }
    }

    async fn lock(&self, key: &str) -> laravel::Result<bool> {
        match self {
            Store::Database(store) => store.lock(key).await,
            Store::Memory(store) => store.lock(key).await,
        }
    }

    async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        match self {
            Store::Database(store) => store.unlock(key).await,
            Store::Memory(store) => store.unlock(key).await,
        }
    }
}

impl Settings {
    /// Build from the package config: picks the store from `driver`,
    /// the table from `table`, caching from `cache`, and the cache TTL
    /// from `cache_ttl`.
    pub fn new(config: SettingsConfig) -> Self {
        let store = match config.driver.as_str() {
            "memory" => Store::Memory(MemoryStore::new()),
            _ => Store::Database(DatabaseStore::new(config.table)),
        };
        Self {
            store,
            cache_enabled: config.cache,
            cache_ttl: Duration::from_secs(config.cache_ttl),
            cache: RwLock::new(None),
            cache_generation: AtomicU64::new(0),
        }
    }

    /// Build on a database table, with caching on and no cache expiry.
    /// The provider's `Settings::new` is the same thing from config.
    pub fn on_table(table: impl Into<String>) -> Self {
        Self {
            store: Store::Database(DatabaseStore::new(table)),
            cache_enabled: true,
            cache_ttl: Duration::ZERO,
            cache: RwLock::new(None),
            cache_generation: AtomicU64::new(0),
        }
    }

    /// Build on an in-memory store, with caching on and no cache
    /// expiry. Nothing persists.
    pub fn in_memory() -> Self {
        Self {
            store: Store::Memory(MemoryStore::new()),
            cache_enabled: true,
            cache_ttl: Duration::ZERO,
            cache: RwLock::new(None),
            cache_generation: AtomicU64::new(0),
        }
    }

    /// The stored value for `key`, decoded as `T`, or `None` when the key
    /// was never set.
    ///
    /// # Errors
    ///
    /// Fails on an invalid key, on a database error, or when the stored
    /// value isn't a `T`. The error never echoes the stored value.
    pub async fn get<T: DeserializeOwned>(&self, key: &str) -> laravel::Result<Option<T>> {
        let value = self.get_raw(key).await?;
        match value {
            None => Ok(None),
            Some(value) => serde_json::from_value(value).map(Some).map_err(|_| {
                laravel::Error::msg(format!(
                    "setting `{key}` isn't a {}",
                    std::any::type_name::<T>()
                ))
            }),
        }
    }

    /// The stored value for `key`, decoded as `T`, or `default` when the
    /// key was never set.
    pub async fn get_or<T: DeserializeOwned>(&self, key: &str, default: T) -> laravel::Result<T> {
        Ok(self.get::<T>(key).await?.unwrap_or(default))
    }

    /// The stored value for `key` as raw JSON, or `None`.
    ///
    /// An encrypted value comes back as its marker object, never as
    /// plaintext; use [`get_encrypted`](Self::get_encrypted) for those.
    pub async fn get_raw(&self, key: &str) -> laravel::Result<Option<Value>> {
        validate_key(key)?;
        if self.cache_enabled {
            if let Some(cached) = self.fresh_cache() {
                return Ok(cached.get(key).cloned());
            }
        }
        let value = self.store.get(key).await?;
        Ok(value)
    }

    /// Whether `key` has a stored value.
    pub async fn has(&self, key: &str) -> laravel::Result<bool> {
        Ok(self.get_raw(key).await?.is_some())
    }

    /// Store `value` under `key`, creating it when it doesn't exist yet.
    ///
    /// Fails on an invalid key, on a locked key, when `value` can't be
    /// serialized, or on a database error.
    pub async fn set<T: Serialize>(&self, key: &str, value: T) -> laravel::Result<()> {
        validate_key(key)?;
        let value = serde_json::to_value(value)
            .map_err(|_| laravel::Error::msg(format!("setting `{key}` can't be stored as JSON")))?;
        self.set_raw(key, value).await
    }

    /// Store a pre-built JSON `value` under `key`.
    ///
    /// Fails on an invalid key, on a locked key, or on a database
    /// error. Dispatches [`SettingsSaved`](crate::events::SettingsSaved)
    /// when the caller runs inside the application.
    pub async fn set_raw(&self, key: &str, value: Value) -> laravel::Result<()> {
        validate_key(key)?;
        self.store_raw(key, value).await
    }

    /// Store `value` under `key` encrypted with the app key, so the
    /// database and the cache hold ciphertext, never plaintext.
    ///
    /// Fails on an invalid key, on a locked key, or when encryption is
    /// unavailable (outside the application, or no app key). Read it
    /// back with [`get_encrypted`](Self::get_encrypted): `get` on an
    /// encrypted key fails with a type error.
    pub async fn set_encrypted<T: Serialize>(&self, key: &str, value: T) -> laravel::Result<()> {
        validate_key(key)?;
        let json = serde_json::to_value(value)
            .map_err(|_| laravel::Error::msg(format!("setting `{key}` can't be stored as JSON")))?;
        let stored = encrypted::encrypt_value(&json)?;
        self.store_raw(key, stored).await
    }

    /// The encrypted value for `key`, decoded as `T`, or `None` when
    /// the key was never set.
    ///
    /// Fails on an invalid key, when the stored value isn't encrypted,
    /// when the ciphertext can't be decrypted, or when the decrypted
    /// value isn't a `T`. The error never echoes the stored value.
    pub async fn get_encrypted<T: DeserializeOwned>(
        &self,
        key: &str,
    ) -> laravel::Result<Option<T>> {
        let value = self.get_raw(key).await?;
        match value {
            None => Ok(None),
            Some(value) => {
                let plain = encrypted::decrypt_value(key, &value)?;
                serde_json::from_value(plain).map(Some).map_err(|_| {
                    laravel::Error::msg(format!(
                        "encrypted setting `{key}` isn't a {}",
                        std::any::type_name::<T>()
                    ))
                })
            }
        }
    }

    /// Whether `key` holds an encrypted value.
    pub async fn is_encrypted(&self, key: &str) -> laravel::Result<bool> {
        Ok(self
            .get_raw(key)
            .await?
            .map(|value| encrypted::is_encrypted_value(&value))
            .unwrap_or(false))
    }

    /// Write one setting: the shared core of every write path. The
    /// key is validated and the lock is checked here, so no caller can
    /// forget either. A group field renamed with `#[serde(rename)]` to
    /// something that isn't a valid key fails here, not by writing a
    /// row that breaks every later read.
    async fn store_raw(&self, key: &str, value: Value) -> laravel::Result<()> {
        validate_key(key)?;
        self.require_unlocked(key).await?;
        // Bump before the write (see `cache_generation`): a concurrent
        // `all()` that loaded before this write sees the bump and
        // reloads instead of caching a snapshot that predates it.
        self.cache_generation.fetch_add(1, Ordering::AcqRel);
        self.store.set(key, &value).await?;
        if self.cache_enabled {
            let mut cache = self.cache.write().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = cache.as_mut() {
                entry.values.insert(key.to_owned(), value);
            }
        }
        dispatch_if_in_app(SettingsSaved {
            key: key.to_owned(),
        })
        .await?;
        Ok(())
    }

    /// Store several settings at once.
    ///
    /// Each key is written individually (not one DB transaction). Prefer
    /// a single `set` when atomicity across keys matters. A locked key
    /// stops the run: earlier keys are already stored.
    pub async fn set_many<T: Serialize>(
        &self,
        items: impl IntoIterator<Item = (&str, T)>,
    ) -> laravel::Result<()> {
        for (key, value) in items {
            self.set(key, value).await?;
        }
        Ok(())
    }

    /// Delete `key`. Returns whether anything was there.
    ///
    /// Fails on an invalid key or a locked key.
    pub async fn forget(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        self.require_unlocked(key).await?;
        self.cache_generation.fetch_add(1, Ordering::AcqRel);
        let removed = self.store.forget(key).await?;
        if self.cache_enabled {
            let mut cache = self.cache.write().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = cache.as_mut() {
                entry.values.remove(key);
            }
        }
        if removed {
            dispatch_if_in_app(SettingsDeleted {
                key: key.to_owned(),
            })
            .await?;
        }
        Ok(removed)
    }

    /// Delete every key under `prefix`.
    ///
    /// `mail.` removes `mail.from` but not `mailbox`. A prefix without a
    /// trailing dot matches that exact key or `prefix.*` only — so
    /// `forget_with_prefix("mail")` does **not** delete `mailbox.host`.
    /// Fails before deleting anything when a key under the prefix is
    /// locked.
    pub async fn forget_with_prefix(&self, prefix: &str) -> laravel::Result<usize> {
        validate_prefix(prefix)?;
        let keys: Vec<String> = self
            .all()
            .await?
            .keys()
            .filter(|key| key_matches_prefix(key, prefix))
            .cloned()
            .collect();
        for key in &keys {
            if self.is_locked(key).await? {
                return Err(SettingsError::Locked(key.clone()).into());
            }
        }
        let mut removed = 0;
        for key in keys {
            if self.forget(&key).await? {
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Every setting, as key → JSON value.
    ///
    /// With caching on, the first call loads the whole table and later
    /// calls read the cache until a write, [`clear_cache`](Self::clear_cache),
    /// or the cache TTL expires. Encrypted values appear as their
    /// marker objects, never as plaintext.
    pub async fn all(&self) -> laravel::Result<HashMap<String, Value>> {
        if self.cache_enabled {
            if let Some(cached) = self.fresh_cache() {
                return Ok(cached);
            }
            let generation = self.cache_generation.load(Ordering::Acquire);
            let loaded = self.store.all().await?;
            if self.cache_generation.load(Ordering::Acquire) != generation {
                // A write landed while this load was in flight, so the
                // snapshot may predate it. Return a fresh load instead
                // of caching the stale one; the next call populates
                // the cache.
                return self.store.all().await;
            }
            let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
            match guard.as_ref() {
                Some(entry) if entry.fresh(self.cache_ttl) => {
                    return Ok(entry.values.clone());
                }
                _ => {
                    *guard = Some(CacheEntry::new(loaded.clone()));
                    return Ok(loaded);
                }
            }
        }
        self.store.all().await
    }

    /// Every setting under `prefix` (same matching rules as
    /// [`forget_with_prefix`](Self::forget_with_prefix)).
    pub async fn all_with_prefix(&self, prefix: &str) -> laravel::Result<HashMap<String, Value>> {
        validate_prefix(prefix)?;
        Ok(self
            .all()
            .await?
            .into_iter()
            .filter(|(key, _)| key_matches_prefix(key, prefix))
            .collect())
    }

    /// Drop the in-memory cache, so the next read loads the table again.
    pub fn clear_cache(&self) {
        self.cache_generation.fetch_add(1, Ordering::AcqRel);
        *self.cache.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The cached values when the cache is populated and its TTL has
    /// not expired.
    fn fresh_cache(&self) -> Option<HashMap<String, Value>> {
        let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
        let entry = guard.as_ref()?;
        if !entry.fresh(self.cache_ttl) {
            return None;
        }
        Some(entry.values.clone())
    }

    /// Whether the cache is populated and its TTL has not expired.
    fn cache_is_fresh(&self) -> bool {
        let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .map(|entry| entry.fresh(self.cache_ttl))
            .unwrap_or(false)
    }

    /// Fail when `key` is locked.
    async fn require_unlocked(&self, key: &str) -> laravel::Result<()> {
        if self.store.is_locked(key).await? {
            return Err(SettingsError::Locked(key.to_owned()).into());
        }
        Ok(())
    }

    /// Lock `key` so it can't be written or deleted until unlocked.
    /// Returns whether the key exists (a missing key can't be locked).
    ///
    /// A lock is a guard against accidental writes, not a concurrent
    /// lock: a write already in flight when you lock can still land.
    pub async fn lock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        self.store.lock(key).await
    }

    /// Unlock `key`. Returns whether the key exists.
    pub async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        self.store.unlock(key).await
    }

    /// Whether `key` is locked.
    pub async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        self.store.is_locked(key).await
    }

    /// Every locked key.
    pub async fn locked_keys(&self) -> laravel::Result<Vec<String>> {
        self.store.locked_keys().await
    }

    /// Load a settings group: the struct's `Default` values, overlaid
    /// with the stored values under `group.`.
    ///
    /// # Errors
    ///
    /// Fails on a database error, or when a stored value has the wrong
    /// type for its field. The error never echoes the stored value.
    /// A field stored encrypted can't load: keep secrets on
    /// `set_encrypted` / `get_encrypted`, not in groups.
    pub async fn load_group<G: SettingsGroup>(&self) -> laravel::Result<G> {
        let from_cache = self.cache_is_fresh();
        let stored = self.all_with_prefix(G::group()).await?;
        let object = crate::groups::group_object::<G>(&stored);
        let group: G = serde_json::from_value(object).map_err(|_| {
            laravel::Error::msg(format!(
                "settings group `{}` can't be loaded: a stored value has the wrong type for its field",
                G::group()
            ))
        })?;
        dispatch_if_in_app(SettingsLoaded {
            group: G::group().to_owned(),
            from_cache,
        })
        .await?;
        Ok(group)
    }

    /// Save a settings group: every top-level field is stored under
    /// `group.field`.
    ///
    /// Locked fields are skipped, keeping their stored value (the
    /// spatie `save()` behavior for locked properties); the rest are
    /// saved.
    pub async fn save_group<G: SettingsGroup>(&self, group: &G) -> laravel::Result<()> {
        let object = serde_json::to_value(group).map_err(|_| {
            laravel::Error::msg(format!(
                "settings group `{}` can't be stored as JSON",
                G::group()
            ))
        })?;
        let object = object.as_object().ok_or_else(|| {
            laravel::Error::msg(format!(
                "settings group `{}` didn't serialize to an object",
                G::group()
            ))
        })?;
        let locked: std::collections::HashSet<String> =
            self.store.locked_keys().await?.into_iter().collect();
        for (field, value) in object {
            let key = format!("{}.{}", G::group(), field);
            if locked.contains(&key) {
                continue;
            }
            self.store_raw(&key, value.clone()).await?;
        }
        Ok(())
    }

    /// Delete every key in a settings group. Fails before deleting
    /// anything when a key in the group is locked.
    pub async fn forget_group<G: SettingsGroup>(&self) -> laravel::Result<usize> {
        self.forget_with_prefix(G::group()).await
    }

    /// The settings migrator: bring stored settings in step with the
    /// code that reads them (`add` / `rename` / `update` / `delete` /
    /// `in_group`).
    pub fn migrator(&self) -> SettingsMigrator<'_> {
        SettingsMigrator::new(self)
    }
}

/// Match `prefix.` as a literal prefix, or `prefix` as exact / `prefix.*`.
fn key_matches_prefix(key: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    if prefix.ends_with('.') {
        key.starts_with(prefix)
    } else {
        key == prefix || key.starts_with(&format!("{prefix}."))
    }
}

/// Check a settings key: a dotted path whose segments are letters,
/// digits, `_` or `-`, with no empty segments.
///
/// ```rust
/// use rupirate_settings::validate_key;
///
/// assert!(validate_key("site.name").is_ok());
/// assert!(validate_key("mail.from-address").is_ok());
/// assert!(validate_key("").is_err());
/// assert!(validate_key("site..name").is_err());
/// assert!(validate_key("site name").is_err());
/// ```
pub fn validate_key(key: &str) -> Result<(), SettingsError> {
    let valid = !key.is_empty()
        && key.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        });
    if valid {
        Ok(())
    } else {
        Err(SettingsError::InvalidKey(key.to_owned()))
    }
}

/// Prefix rules match [`validate_key`], but a trailing `.` is allowed (`mail.`).
fn validate_prefix(prefix: &str) -> Result<(), SettingsError> {
    if prefix.is_empty() {
        return Err(SettingsError::InvalidPrefix(prefix.to_owned()));
    }
    let probe = if prefix.ends_with('.') {
        format!("{prefix}x")
    } else {
        prefix.to_owned()
    };
    validate_key(&probe).map_err(|_| SettingsError::InvalidPrefix(prefix.to_owned()))
}

// `SettingsError` converts to `laravel::Error` via the framework's blanket
// `From<E> where E: Into<anyhow::Error>` — do not add an explicit `From`
// (it conflicts with that blanket).

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_validated() {
        for key in ["site.name", "a", "mail.from-address", "x_y.z-1"] {
            assert!(validate_key(key).is_ok(), "{key}");
        }
        for key in [
            "",
            ".",
            "site.",
            ".site",
            "site..name",
            "site name",
            "site/name",
            "sité",
        ] {
            assert!(validate_key(key).is_err(), "{key}");
        }
    }

    #[tokio::test]
    async fn memory_store_round_trips_typed_values() {
        let settings = Settings::in_memory();
        settings.set("site.name", "Acme").await.unwrap();
        settings.set("site.users", 42).await.unwrap();
        settings.set("site.open", true).await.unwrap();
        settings.set("site.tags", vec!["a", "b"]).await.unwrap();

        assert_eq!(
            settings.get::<String>("site.name").await.unwrap(),
            Some("Acme".to_owned())
        );
        assert_eq!(settings.get::<i64>("site.users").await.unwrap(), Some(42));
        assert_eq!(settings.get::<bool>("site.open").await.unwrap(), Some(true));
        assert_eq!(
            settings.get::<Vec<String>>("site.tags").await.unwrap(),
            Some(vec!["a".to_owned(), "b".to_owned()])
        );
        assert_eq!(settings.get::<String>("missing").await.unwrap(), None);
        assert_eq!(
            settings
                .get_or("missing", "fallback".to_owned())
                .await
                .unwrap(),
            "fallback"
        );
    }

    #[tokio::test]
    async fn memory_store_wrong_type_is_an_error() {
        let settings = Settings::in_memory();
        settings.set("n", 7).await.unwrap();
        assert!(settings.get::<String>("n").await.is_err());
    }

    #[tokio::test]
    async fn memory_store_forget_and_prefix() {
        let settings = Settings::in_memory();
        settings.set("mail.from", "a@example.com").await.unwrap();
        settings.set("mail.host", "smtp").await.unwrap();
        settings.set("mailbox.host", "other").await.unwrap();
        settings.set("site.name", "Acme").await.unwrap();

        assert!(settings.has("mail.from").await.unwrap());
        assert!(settings.forget("mail.from").await.unwrap());
        assert!(!settings.forget("mail.from").await.unwrap());
        assert!(!settings.has("mail.from").await.unwrap());

        let mail = settings.all_with_prefix("mail.").await.unwrap();
        assert_eq!(mail.len(), 1);
        assert_eq!(settings.forget_with_prefix("mail.").await.unwrap(), 1);
        // `mail` without a trailing dot must not wipe `mailbox.*`.
        assert!(settings.has("mailbox.host").await.unwrap());
        assert_eq!(settings.forget_with_prefix("mail").await.unwrap(), 0);
        assert_eq!(settings.all().await.unwrap().len(), 2);
    }

    #[test]
    fn prefix_matching_does_not_cross_segment_boundaries() {
        assert!(key_matches_prefix("mail.from", "mail"));
        assert!(key_matches_prefix("mail.from", "mail."));
        assert!(!key_matches_prefix("mailbox.host", "mail"));
        assert!(!key_matches_prefix("mailbox.host", "mail."));
        assert!(key_matches_prefix("mail", "mail"));
    }

    #[tokio::test]
    async fn cache_is_kept_fresh_by_writes() {
        let settings = Settings::in_memory();
        settings.set("k", "v1").await.unwrap();
        assert_eq!(settings.all().await.unwrap().len(), 1);
        settings.set("k", "v2").await.unwrap();
        assert_eq!(
            settings.get::<String>("k").await.unwrap(),
            Some("v2".to_owned())
        );
        settings.clear_cache();
        assert_eq!(
            settings.get::<String>("k").await.unwrap(),
            Some("v2".to_owned())
        );
    }

    #[tokio::test]
    async fn invalid_keys_are_rejected() {
        let settings = Settings::in_memory();
        assert!(settings.set("bad key", 1).await.is_err());
        assert!(settings.get::<String>("bad key").await.is_err());
        assert!(settings.forget("bad key").await.is_err());
    }

    #[tokio::test]
    async fn empty_prefix_cannot_wipe_everything() {
        let settings = Settings::in_memory();
        settings.set("site.name", "Acme").await.unwrap();
        settings.set("mail.from", "a@test").await.unwrap();
        assert!(settings.forget_with_prefix("").await.is_err());
        assert!(settings.all_with_prefix("").await.is_err());
        assert_eq!(settings.all().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn wrong_type_errors_do_not_echo_the_stored_value() {
        let settings = Settings::in_memory();
        let secret = "super-secret-token-9f3c";
        settings.set("auth.token", secret).await.unwrap();
        let err = settings
            .get::<i64>("auth.token")
            .await
            .expect_err("expected type mismatch");
        let message = err.to_string();
        assert!(!message.contains(secret));
        assert!(message.contains("auth.token"));
    }

    #[test]
    fn prefix_validation_allows_trailing_dot() {
        assert!(validate_prefix("mail.").is_ok());
        assert!(validate_prefix("mail").is_ok());
        assert!(validate_prefix("").is_err());
        assert!(validate_prefix("mail..").is_err());
    }

    #[tokio::test]
    async fn locked_keys_refuse_writes_and_deletes() {
        let settings = Settings::in_memory();
        settings.set("site.name", "Acme").await.unwrap();
        assert!(!settings.is_locked("site.name").await.unwrap());
        assert!(!settings.lock("missing").await.unwrap());

        assert!(settings.lock("site.name").await.unwrap());
        assert!(settings.is_locked("site.name").await.unwrap());
        assert_eq!(settings.locked_keys().await.unwrap(), vec!["site.name"]);

        let err = settings
            .set("site.name", "Other")
            .await
            .expect_err("locked set must fail");
        assert!(err.to_string().contains("locked"));
        assert_eq!(
            settings.get::<String>("site.name").await.unwrap(),
            Some("Acme".to_owned())
        );
        assert!(settings.forget("site.name").await.is_err());
        assert!(settings.forget_with_prefix("site.").await.is_err());
        assert!(settings.has("site.name").await.unwrap());

        assert!(settings.unlock("site.name").await.unwrap());
        assert!(!settings.is_locked("site.name").await.unwrap());
        assert!(settings.forget("site.name").await.unwrap());
    }

    #[tokio::test]
    async fn locked_keys_are_not_written_by_set_many() {
        let settings = Settings::in_memory();
        settings.set("a", 1).await.unwrap();
        settings.set("b", 2).await.unwrap();
        settings.lock("b").await.unwrap();
        let err = settings
            .set_many([("a", 10), ("b", 20)])
            .await
            .expect_err("locked key must stop set_many");
        assert!(err.to_string().contains("locked"));
        assert_eq!(settings.get::<i64>("a").await.unwrap(), Some(10));
        assert_eq!(settings.get::<i64>("b").await.unwrap(), Some(2));
    }

    #[tokio::test]
    async fn hostile_inputs_are_rejected() {
        let settings = Settings::in_memory();
        // SQL injection through a key, path traversal, newlines, unicode.
        for key in [
            "x'; DROP TABLE settings;--",
            "../../etc/passwd",
            "site\nname",
            "sité",
        ] {
            assert!(settings.set(key, 1).await.is_err(), "{key}");
            assert!(settings.get::<i64>(key).await.is_err());
            assert!(settings.lock(key).await.is_err());
        }
        // A very long but valid key stores fine.
        let long = "a".repeat(10_000);
        settings.set(&long, 1).await.unwrap();
        assert_eq!(settings.get::<i64>(&long).await.unwrap(), Some(1));
        // Non-finite floats store as JSON null: that is serde_json's
        // behavior, not an error, so a NaN round-trips as null.
        settings.set("f", f64::NAN).await.unwrap();
        assert_eq!(
            settings.get::<serde_json::Value>("f").await.unwrap(),
            Some(serde_json::Value::Null)
        );
        // A bad group name fails before anything runs.
        assert!(settings.migrator().in_group("").is_err());
        assert!(settings.migrator().in_group("a b").is_err());
    }

    #[tokio::test]
    async fn encryption_outside_the_app_errors_instead_of_panicking() {
        // Plain tokio runtime, no laravel scope: crypt and dispatch
        // would both panic, so both paths must fail gracefully.
        let settings = Settings::in_memory();
        let err = settings
            .set_encrypted("auth.token", "secret")
            .await
            .expect_err("encrypting outside the app must fail");
        assert!(err.to_string().contains("application context"));
        // A spoofed marker stored by hand must not decrypt either.
        settings
            .set_raw(
                "auth.token",
                serde_json::json!({"__rupirate_encrypted": "not-a-real-payload"}),
            )
            .await
            .unwrap();
        assert!(settings.is_encrypted("auth.token").await.unwrap());
        let err = settings
            .get_encrypted::<String>("auth.token")
            .await
            .expect_err("spoofed marker must not decrypt");
        assert!(err.to_string().contains("application context"));
    }

    #[tokio::test]
    async fn spoofed_marker_never_leaks_plaintext() {
        let settings = Settings::in_memory();
        settings
            .set_raw(
                "auth.token",
                serde_json::json!({"__rupirate_encrypted": "fake"}),
            )
            .await
            .unwrap();
        // A plain read sees the marker object, not a string.
        assert!(settings.get::<String>("auth.token").await.is_err());
        assert!(settings.get_raw("auth.token").await.unwrap().is_some());
    }
}
