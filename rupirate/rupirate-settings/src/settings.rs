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
#[cfg(feature = "redis")]
use crate::stores::RedisStore;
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
    /// The configuration itself is invalid (unknown driver, unsafe
    /// table name).
    #[error("invalid settings configuration: {0}")]
    InvalidConfiguration(String),
}

/// Largest setting value, as JSON bytes.
pub const MAX_VALUE_BYTES: usize = 1024 * 1024;

/// Serialize `value` to JSON, refusing non-finite floats anywhere
/// inside it. Plain `serde_json::to_value` silently stores `NaN`
/// and infinities as `null`, so a setting written as `NaN` would
/// read back as a different value with no error anywhere.
pub(crate) fn to_json_value<T: Serialize>(key: &str, value: &T) -> laravel::Result<Value> {
    // Probe pass: serde_json silently writes NaN/inf as `null`
    // without consulting the formatter, so walk the value with a
    // serializer that only checks floats.
    struct FiniteProbe;
    #[derive(Debug)]
    struct NonFinite;
    impl std::fmt::Display for NonFinite {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "non-finite float")
        }
    }
    impl std::error::Error for NonFinite {}
    impl serde::ser::Error for NonFinite {
        fn custom<T: std::fmt::Display>(_msg: T) -> Self {
            NonFinite
        }
    }
    macro_rules! compound {
        ($name:ident, $method:ident) => {
            struct $name;
            impl serde::ser::$name for $name {
                type Ok = ();
                type Error = NonFinite;
                fn $method<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), NonFinite> {
                    v.serialize(FiniteProbe)
                }
                fn end(self) -> Result<(), NonFinite> {
                    Ok(())
                }
            }
        };
    }
    compound!(SerializeSeq, serialize_element);
    compound!(SerializeTuple, serialize_element);
    compound!(SerializeTupleStruct, serialize_field);
    compound!(SerializeTupleVariant, serialize_field);
    struct SerializeMap;
    impl serde::ser::SerializeMap for SerializeMap {
        type Ok = ();
        type Error = NonFinite;
        fn serialize_key<T: ?Sized + Serialize>(&mut self, k: &T) -> Result<(), NonFinite> {
            k.serialize(FiniteProbe)
        }
        fn serialize_value<T: ?Sized + Serialize>(&mut self, v: &T) -> Result<(), NonFinite> {
            v.serialize(FiniteProbe)
        }
        fn end(self) -> Result<(), NonFinite> {
            Ok(())
        }
    }
    struct SerializeStruct;
    impl serde::ser::SerializeStruct for SerializeStruct {
        type Ok = ();
        type Error = NonFinite;
        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            _key: &'static str,
            v: &T,
        ) -> Result<(), NonFinite> {
            v.serialize(FiniteProbe)
        }
        fn end(self) -> Result<(), NonFinite> {
            Ok(())
        }
    }
    struct SerializeStructVariant;
    impl serde::ser::SerializeStructVariant for SerializeStructVariant {
        type Ok = ();
        type Error = NonFinite;
        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            _key: &'static str,
            v: &T,
        ) -> Result<(), NonFinite> {
            v.serialize(FiniteProbe)
        }
        fn end(self) -> Result<(), NonFinite> {
            Ok(())
        }
    }
    impl serde::Serializer for FiniteProbe {
        type Ok = ();
        type Error = NonFinite;
        type SerializeSeq = SerializeSeq;
        type SerializeTuple = SerializeTuple;
        type SerializeTupleStruct = SerializeTupleStruct;
        type SerializeTupleVariant = SerializeTupleVariant;
        type SerializeMap = SerializeMap;
        type SerializeStruct = SerializeStruct;
        type SerializeStructVariant = SerializeStructVariant;
        fn serialize_f32(self, v: f32) -> Result<(), NonFinite> {
            if v.is_finite() {
                Ok(())
            } else {
                Err(NonFinite)
            }
        }
        fn serialize_f64(self, v: f64) -> Result<(), NonFinite> {
            if v.is_finite() {
                Ok(())
            } else {
                Err(NonFinite)
            }
        }
        fn serialize_seq(self, _len: Option<usize>) -> Result<SerializeSeq, NonFinite> {
            Ok(SerializeSeq)
        }
        fn serialize_tuple(self, _len: usize) -> Result<SerializeTuple, NonFinite> {
            Ok(SerializeTuple)
        }
        fn serialize_tuple_struct(
            self,
            _name: &'static str,
            _len: usize,
        ) -> Result<SerializeTupleStruct, NonFinite> {
            Ok(SerializeTupleStruct)
        }
        fn serialize_tuple_variant(
            self,
            _name: &'static str,
            _idx: u32,
            _variant: &'static str,
            _len: usize,
        ) -> Result<SerializeTupleVariant, NonFinite> {
            Ok(SerializeTupleVariant)
        }
        fn serialize_map(self, _len: Option<usize>) -> Result<SerializeMap, NonFinite> {
            Ok(SerializeMap)
        }
        fn serialize_struct(
            self,
            _name: &'static str,
            _len: usize,
        ) -> Result<SerializeStruct, NonFinite> {
            Ok(SerializeStruct)
        }
        fn serialize_struct_variant(
            self,
            _name: &'static str,
            _idx: u32,
            _variant: &'static str,
            _len: usize,
        ) -> Result<SerializeStructVariant, NonFinite> {
            Ok(SerializeStructVariant)
        }
        fn serialize_bool(self, _v: bool) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_i8(self, _v: i8) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_i16(self, _v: i16) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_i32(self, _v: i32) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_i64(self, _v: i64) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_i128(self, _v: i128) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_u8(self, _v: u8) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_u16(self, _v: u16) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_u32(self, _v: u32) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_u64(self, _v: u64) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_u128(self, _v: u128) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_char(self, _v: char) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_str(self, _v: &str) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_bytes(self, _v: &[u8]) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_none(self) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> Result<(), NonFinite> {
            v.serialize(FiniteProbe)
        }
        fn serialize_unit(self) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_unit_struct(self, _n: &'static str) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_unit_variant(
            self,
            _n: &'static str,
            _i: u32,
            _v: &'static str,
        ) -> Result<(), NonFinite> {
            Ok(())
        }
        fn serialize_newtype_struct<T: ?Sized + Serialize>(
            self,
            _n: &'static str,
            v: &T,
        ) -> Result<(), NonFinite> {
            v.serialize(FiniteProbe)
        }
        fn serialize_newtype_variant<T: ?Sized + Serialize>(
            self,
            _n: &'static str,
            _i: u32,
            _v: &'static str,
            value: &T,
        ) -> Result<(), NonFinite> {
            value.serialize(FiniteProbe)
        }
    }
    if value.serialize(FiniteProbe).is_err() {
        return Err(laravel::Error::msg(format!(
            "setting `{key}` can't be stored as JSON (non-finite floats are refused, not stored as null)"
        )));
    }
    serde_json::to_value(value)
        .map_err(|_| laravel::Error::msg(format!("setting `{key}` can't be stored as JSON")))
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
    #[cfg(feature = "redis")]
    Redis(RedisStore),
    Custom(std::sync::Arc<dyn DynStore>),
}

/// Object-safe view of a [`SettingsStore`], so an application can
/// plug in its own store through [`Settings::from_store`]. The trait
/// itself returns `impl Future`, which is not dyn-compatible.
type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

trait DynStore: Send + Sync {
    fn all<'a>(&'a self) -> BoxFuture<'a, laravel::Result<HashMap<String, Value>>>;
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<Option<Value>>>;
    fn set<'a>(&'a self, key: &'a str, value: &'a Value) -> BoxFuture<'a, laravel::Result<()>>;
    fn forget<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>>;
    fn is_locked<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>>;
    fn locked_keys<'a>(&'a self) -> BoxFuture<'a, laravel::Result<Vec<String>>>;
    fn lock<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>>;
    fn unlock<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>>;
}

impl<T: SettingsStore> DynStore for T {
    fn all<'a>(&'a self) -> BoxFuture<'a, laravel::Result<HashMap<String, Value>>> {
        Box::pin(SettingsStore::all(self))
    }
    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<Option<Value>>> {
        Box::pin(SettingsStore::get(self, key))
    }
    fn set<'a>(&'a self, key: &'a str, value: &'a Value) -> BoxFuture<'a, laravel::Result<()>> {
        Box::pin(SettingsStore::set(self, key, value))
    }
    fn forget<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>> {
        Box::pin(SettingsStore::forget(self, key))
    }
    fn is_locked<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>> {
        Box::pin(SettingsStore::is_locked(self, key))
    }
    fn locked_keys<'a>(&'a self) -> BoxFuture<'a, laravel::Result<Vec<String>>> {
        Box::pin(SettingsStore::locked_keys(self))
    }
    fn lock<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>> {
        Box::pin(SettingsStore::lock(self, key))
    }
    fn unlock<'a>(&'a self, key: &'a str) -> BoxFuture<'a, laravel::Result<bool>> {
        Box::pin(SettingsStore::unlock(self, key))
    }
}

// Dispatch is fully qualified: the blanket `DynStore` impl gives
// every built-in store both traits' methods under the same names.
macro_rules! dispatch {
    ($self:expr, $method:ident $(, $arg:expr)*) => {
        match $self {
            Store::Database(store) => SettingsStore::$method(store $(, $arg)*).await,
            Store::Memory(store) => SettingsStore::$method(store $(, $arg)*).await,
            #[cfg(feature = "redis")]
            Store::Redis(store) => SettingsStore::$method(store $(, $arg)*).await,
            Store::Custom(store) => DynStore::$method(&**store $(, $arg)*).await,
        }
    };
}

impl SettingsStore for Store {
    async fn all(&self) -> laravel::Result<HashMap<String, Value>> {
        dispatch!(self, all)
    }
    async fn get(&self, key: &str) -> laravel::Result<Option<Value>> {
        dispatch!(self, get, key)
    }
    async fn set(&self, key: &str, value: &Value) -> laravel::Result<()> {
        dispatch!(self, set, key, value)
    }
    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        dispatch!(self, forget, key)
    }
    async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
        dispatch!(self, is_locked, key)
    }
    async fn locked_keys(&self) -> laravel::Result<Vec<String>> {
        dispatch!(self, locked_keys)
    }
    async fn lock(&self, key: &str) -> laravel::Result<bool> {
        dispatch!(self, lock, key)
    }
    async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        dispatch!(self, unlock, key)
    }
}

impl Settings {
    /// Build from the package config: picks the store from `driver`,
    /// the table from `table`, caching from `cache`, and the cache TTL
    /// from `cache_ttl`.
    pub fn new(config: SettingsConfig) -> Self {
        match Self::try_new(config) {
            Ok(settings) => settings,
            Err(error) => panic!("{error}"),
        }
    }

    /// Build from config, returning the configuration error instead
    /// of panicking. An unknown driver or an unsafe table name is
    /// the error: a typo silently using another store or table is a
    /// data-loss bug in waiting.
    pub fn try_new(config: SettingsConfig) -> Result<Self, SettingsError> {
        let driver = config.driver.trim().to_ascii_lowercase();
        let store = match driver.as_str() {
            "memory" => Store::Memory(MemoryStore::new()),
            "database" => {
                if !crate::stores::is_safe_table_name(&config.table) {
                    return Err(SettingsError::InvalidConfiguration(format!(
                        "SETTINGS_TABLE {:?} must be a plain SQL identifier \
                         ([A-Za-z_][A-Za-z0-9_]*, at most 64 chars)",
                        config.table
                    )));
                }
                Store::Database(DatabaseStore::new(config.table))
            }
            #[cfg(feature = "redis")]
            "redis" => {
                if !crate::stores::is_safe_redis_prefix(&config.redis_prefix) {
                    return Err(SettingsError::InvalidConfiguration(format!(
                        "SETTINGS_REDIS_PREFIX {:?} must be letters, digits, `_`, `-`, or `:` (at most 128 chars)",
                        config.redis_prefix
                    )));
                }
                Store::Redis(RedisStore::new(
                    config.redis_connection,
                    config.redis_prefix,
                ))
            }
            #[cfg(not(feature = "redis"))]
            "redis" => {
                return Err(SettingsError::InvalidConfiguration(
                    "SETTINGS_DRIVER=redis needs the rupirate-settings `redis` feature".to_string(),
                ))
            }
            other => {
                return Err(SettingsError::InvalidConfiguration(format!(
                    "SETTINGS_DRIVER must be \"database\", \"memory\", or \"redis\", got {other:?}"
                )))
            }
        };
        Ok(Self {
            store,
            cache_enabled: config.cache,
            cache_ttl: Duration::from_secs(config.cache_ttl),
            cache: RwLock::new(None),
            cache_generation: AtomicU64::new(0),
        })
    }

    /// Set the in-memory cache behavior, for services built with
    /// [`Settings::on_table`], [`Settings::from_store`], or
    /// [`Settings::in_memory`] (which default to caching on, no
    /// expiry). `ttl` of zero never expires.
    pub fn with_cache(mut self, enabled: bool, ttl: Duration) -> Self {
        self.cache_enabled = enabled;
        self.cache_ttl = ttl;
        self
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

    /// Build on your own [`SettingsStore`] implementation, with
    /// caching on and no cache expiry.
    pub fn from_store(store: impl SettingsStore + 'static) -> Self {
        Self {
            store: Store::Custom(std::sync::Arc::new(store)),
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
            // Look up just this key: cloning the whole cached table
            // on every read would make a hot setting cost O(table).
            if let Some(cached) = self.cached_value(key) {
                return Ok(cached);
            }
        }
        let value = SettingsStore::get(&self.store, key).await?;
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
        let value = to_json_value(key, &value)?;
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
        let json = to_json_value(key, &value)?;
        let stored = encrypted::encrypt_value(&json)?;
        self.store_raw_inner(key, stored, true).await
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
        self.store_raw_inner(key, value, false).await
    }

    /// Write a plain value over an encrypted one, for the migrator's
    /// explicit `decrypt` only. Every other plain write refuses an
    /// encrypted key (see [`Self::require_not_encrypted`]).
    pub(crate) async fn set_raw_after_decrypt(
        &self,
        key: &str,
        value: Value,
    ) -> laravel::Result<()> {
        validate_key(key)?;
        self.store_raw_inner(key, value, true).await
    }

    /// Refuse a plain write to a key that currently holds an
    /// encrypted value: `set` / `set_raw` (and the console command
    /// over them) must not silently downgrade a secret to
    /// plaintext. Re-encrypt with `set_encrypted`, or decrypt
    /// explicitly through the migrator first.
    async fn require_not_encrypted(&self, key: &str) -> laravel::Result<()> {
        if let Some(existing) = SettingsStore::get(&self.store, key).await? {
            if encrypted::is_encrypted_value(&existing) {
                return Err(SettingsError::AlreadyEncrypted(key.to_owned()).into());
            }
        }
        Ok(())
    }

    async fn store_raw_inner(
        &self,
        key: &str,
        value: Value,
        allow_encrypted_transition: bool,
    ) -> laravel::Result<()> {
        validate_key(key)?;
        if !allow_encrypted_transition {
            self.require_not_encrypted(key).await?;
        }
        // Settings are configuration, not blob storage: an unbounded
        // value would live in the database text column and in every
        // process's cache forever.
        check_value_size(key, &value)?;
        self.require_unlocked(key).await?;
        // Bump before the write (see `cache_generation`): a concurrent
        // `all()` that loaded before this write sees the bump and
        // reloads instead of caching a snapshot that predates it.
        self.cache_generation.fetch_add(1, Ordering::AcqRel);
        SettingsStore::set(&self.store, key, &value).await?;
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
    /// Every key, value size, and lock is checked before anything is
    /// written, so a bad or locked key late in the list does not
    /// leave a half-applied batch behind. The writes themselves are
    /// individual (not one DB transaction), so a store failure
    /// mid-batch can still leave earlier keys stored.
    pub async fn set_many<T: Serialize>(
        &self,
        items: impl IntoIterator<Item = (&str, T)>,
    ) -> laravel::Result<()> {
        let mut prepared: Vec<(&str, Value)> = Vec::new();
        for (key, value) in items {
            if prepared.len() >= 1000 {
                return Err(laravel::Error::msg(
                    "set_many accepts at most 1000 settings at once",
                ));
            }
            validate_key(key)?;
            let value = to_json_value(key, &value)?;
            check_value_size(key, &value)?;
            self.require_unlocked(key).await?;
            self.require_not_encrypted(key).await?;
            if let Some(existing) = prepared.iter_mut().find(|(held, _)| *held == key) {
                existing.1 = value;
            } else {
                prepared.push((key, value));
            }
        }
        for (key, value) in prepared {
            self.store_raw(key, value).await?;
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
        let removed = SettingsStore::forget(&self.store, key).await?;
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
            let loaded = SettingsStore::all(&self.store).await?;
            if self.cache_generation.load(Ordering::Acquire) != generation {
                // A write landed while this load was in flight, so the
                // snapshot may predate it. Return a fresh load instead
                // of caching the stale one; the next call populates
                // the cache.
                return SettingsStore::all(&self.store).await;
            }
            // The guard lives in its own scope: it must never be
            // alive across an await, or the future stops being Send.
            let cached = {
                let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
                if self.cache_generation.load(Ordering::Acquire) != generation {
                    // A write landed after the check above but before
                    // this lock: its cache update may already be in
                    // the entry, and inserting the stale snapshot
                    // would undo it. Drop the cache and reload.
                    *guard = None;
                    None
                } else {
                    Some(match guard.as_ref() {
                        Some(entry) if entry.fresh(self.cache_ttl) => Ok(entry.values.clone()),
                        _ => {
                            *guard = Some(CacheEntry::new(loaded.clone()));
                            Ok(loaded)
                        }
                    })
                }
            };
            match cached {
                Some(result) => return result,
                None => return SettingsStore::all(&self.store).await,
            }
        }
        SettingsStore::all(&self.store).await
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

    /// One cached value: `Some(value)` when the cache is populated
    /// and fresh (the inner `None` means the key is not set), `None`
    /// when there is no usable cache.
    fn cached_value(&self, key: &str) -> Option<Option<Value>> {
        let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
        let entry = guard.as_ref()?;
        if !entry.fresh(self.cache_ttl) {
            return None;
        }
        Some(entry.values.get(key).cloned())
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
        if SettingsStore::is_locked(&self.store, key).await? {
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
        SettingsStore::lock(&self.store, key).await
    }

    /// Unlock `key`. Returns whether the key exists.
    pub async fn unlock(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        SettingsStore::unlock(&self.store, key).await
    }

    /// Whether `key` is locked.
    pub async fn is_locked(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        SettingsStore::is_locked(&self.store, key).await
    }

    /// Every locked key.
    pub async fn locked_keys(&self) -> laravel::Result<Vec<String>> {
        let mut keys = SettingsStore::locked_keys(&self.store).await?;
        keys.sort();
        Ok(keys)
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
        crate::migrator::validate_group(G::group())?;
        let from_cache = self.cache_is_fresh();
        let stored = self.all_with_prefix(G::group()).await?;
        let object = crate::groups::group_object::<G>(&stored).map_err(laravel::Error::msg)?;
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
    /// locked-field behavior); the rest are
    /// saved.
    pub async fn save_group<G: SettingsGroup>(&self, group: &G) -> laravel::Result<()> {
        crate::migrator::validate_group(G::group())?;
        let object = to_json_value(G::group(), group)?;
        let object = object.as_object().ok_or_else(|| {
            laravel::Error::msg(format!(
                "settings group `{}` didn't serialize to an object",
                G::group()
            ))
        })?;
        let locked: std::collections::HashSet<String> = SettingsStore::locked_keys(&self.store)
            .await?
            .into_iter()
            .collect();
        // Validate every field key and value before writing any, so
        // a renamed field that is not a valid key cannot leave a
        // half-saved group behind.
        let mut prepared: Vec<(String, Value)> = Vec::new();
        for (field, value) in object {
            let key = format!("{}.{}", G::group(), field);
            if locked.contains(&key) {
                continue;
            }
            validate_key(&key)?;
            check_value_size(&key, value)?;
            self.require_not_encrypted(&key).await?;
            prepared.push((key, value.clone()));
        }
        for (key, value) in prepared {
            self.store_raw(&key, value).await?;
        }
        Ok(())
    }

    /// Delete every key in a settings group. Fails before deleting
    /// anything when a key in the group is locked.
    pub async fn forget_group<G: SettingsGroup>(&self) -> laravel::Result<usize> {
        crate::migrator::validate_group(G::group())?;
        self.forget_with_prefix(G::group()).await
    }

    /// The settings migrator: bring stored settings in step with the
    /// code that reads them (`add` / `rename` / `update` / `delete` /
    /// `in_group`).
    pub fn migrator(&self) -> SettingsMigrator<'_> {
        SettingsMigrator::new(self)
    }
}

/// Refuse a value over [`MAX_VALUE_BYTES`] as JSON.
pub(crate) fn check_value_size(key: &str, value: &Value) -> laravel::Result<()> {
    // Count serialized bytes with a writer that stops at the limit,
    // so checking a huge value does not copy it first.
    struct CountingWriter(usize);
    impl std::io::Write for CountingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(buf.len());
            if self.0 > MAX_VALUE_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "setting value over the size limit",
                ));
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = CountingWriter(0);
    match serde_json::to_writer(&mut writer, value) {
        Ok(()) => Ok(()),
        Err(_) if writer.0 > MAX_VALUE_BYTES => Err(laravel::Error::msg(format!(
            "setting `{key}` is over the {MAX_VALUE_BYTES} byte JSON limit"
        ))),
        Err(_) => Err(laravel::Error::msg(format!(
            "setting `{key}` can't be stored as JSON"
        ))),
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
    // 255 bytes fits the key column on every driver (MySQL's
    // varchar(255) included); a longer key would fail or truncate
    // there while working on SQLite.
    let valid = !key.is_empty()
        && key.len() <= 255
        && key.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        });
    if valid {
        Ok(())
    } else {
        Err(SettingsError::InvalidKey(key.chars().take(64).collect()))
    }
}

/// Prefix rules match [`validate_key`], but a trailing `.` is allowed (`mail.`).
fn validate_prefix(prefix: &str) -> Result<(), SettingsError> {
    if prefix.is_empty() {
        return Err(SettingsError::InvalidPrefix(
            prefix.chars().take(64).collect(),
        ));
    }
    let probe = if prefix.ends_with('.') {
        format!("{prefix}x")
    } else {
        prefix.to_owned()
    };
    validate_key(&probe)
        .map_err(|_| SettingsError::InvalidPrefix(prefix.chars().take(64).collect()))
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
        // Locks are checked before writing anything.
        assert_eq!(settings.get::<i64>("a").await.unwrap(), Some(1));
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
        // A key over the 255-byte cap is refused, not truncated.
        let long = "a".repeat(10_000);
        assert!(settings.set(&long, 1).await.is_err());
        // Non-finite floats are refused, not silently stored as
        // JSON null.
        assert!(settings.set("f", f64::NAN).await.is_err());
        assert!(settings.set("f", f64::INFINITY).await.is_err());
        assert!(settings
            .set("f", vec![1.0, f64::NEG_INFINITY])
            .await
            .is_err());
        assert!(!settings.has("f").await.unwrap());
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

    #[test]
    fn keys_are_capped_at_255_bytes() {
        assert!(validate_key(&"a".repeat(255)).is_ok());
        assert!(validate_key(&"a".repeat(256)).is_err());
    }

    #[tokio::test]
    async fn plain_set_refuses_to_downgrade_an_encrypted_key() {
        let settings = Settings::in_memory();
        settings
            .set_raw(
                "auth.token",
                serde_json::json!({"__rupirate_encrypted": "ciphertext"}),
            )
            .await
            .unwrap();
        assert!(settings.set("auth.token", "plaintext").await.is_err());
        assert!(settings
            .set_raw("auth.token", serde_json::json!("plaintext"))
            .await
            .is_err());
        assert!(settings
            .set_many([("auth.token", "plaintext")])
            .await
            .is_err());
        // The encrypted value is untouched.
        assert!(settings.is_encrypted("auth.token").await.unwrap());
    }

    #[tokio::test]
    async fn oversized_values_are_refused() {
        let settings = Settings::in_memory();
        let big = "x".repeat(MAX_VALUE_BYTES + 1);
        assert!(settings.set("site.blob", big).await.is_err());
        assert!(!settings.has("site.blob").await.unwrap());
    }

    #[tokio::test]
    async fn set_many_validates_before_writing_anything() {
        let settings = Settings::in_memory();
        let result = settings
            .set_many([("site.name", "Acme"), ("bad key", "nope")])
            .await;
        assert!(result.is_err());
        assert!(!settings.has("site.name").await.unwrap());
    }

    #[tokio::test]
    async fn custom_store_plugs_in_through_from_store() {
        let settings = Settings::from_store(MemoryStore::new());
        settings.set("site.name", "Acme").await.unwrap();
        assert_eq!(
            settings.get::<String>("site.name").await.unwrap(),
            Some("Acme".to_string())
        );
        assert!(settings.lock("site.name").await.unwrap());
        // Unlocking an existing, unlocked key still reports existence.
        assert!(settings.unlock("site.name").await.unwrap());
        assert!(settings.unlock("site.name").await.unwrap());
        assert!(!settings.unlock("missing.key").await.unwrap());
    }

    #[test]
    #[should_panic(expected = "SETTINGS_DRIVER")]
    fn unknown_driver_fails_at_boot() {
        let _ = Settings::new(SettingsConfig {
            table: "settings".to_string(),
            cache: true,
            cache_ttl: 0,
            driver: "bogus".to_string(),
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[tokio::test]
    async fn audit_set_many_is_bounded() {
        let settings = Settings::in_memory();
        let keys: Vec<String> = (0..20_000).map(|i| format!("key.{i}")).collect();
        let items: Vec<(&str, i64)> = keys.iter().map(|k| (k.as_str(), 1)).collect();
        assert!(settings.set_many(items).await.is_err());
    }
}
