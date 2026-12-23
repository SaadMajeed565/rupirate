# rupirate-settings

- [Introduction](#introduction)
- [Installation](#installation)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
- [The Typed Key-Value API](#the-typed-key-value-api)
  - [Reading values](#reading-values)
  - [Writing values](#writing-values)
  - [Deleting values](#deleting-values)
  - [Working with prefixes](#working-with-prefixes)
- [Settings Groups](#settings-groups)
  - [Load and save a group](#load-and-save-a-group)
  - [Defaults and missing keys](#defaults-and-missing-keys)
  - [Nested structs](#nested-structs)
  - [Locking and group saves](#locking-and-group-saves)
- [Encrypted Settings](#encrypted-settings)
  - [Storing and reading secrets](#storing-and-reading-secrets)
  - [Key rotation](#key-rotation)
  - [The marker shape](#the-marker-shape)
- [Locking Settings](#locking-settings)
- [Settings Migrations](#settings-migrations)
  - [Migrating a group](#migrating-a-group)
  - [Encrypted migrations](#encrypted-migrations)
- [Caching](#caching)
- [Events](#events)
- [Console Commands](#console-commands)
- [Stores](#stores)
  - [The database store](#the-database-store)
  - [The memory store](#the-memory-store)
  - [The Redis store](#the-redis-store)
  - [Your own store](#your-own-store)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Settings methods](#settings-methods)
  - [Migrator methods](#migrator-methods)
  - [Commands](#commands)
- [Troubleshooting](#troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Settings stores the values your application changes at runtime: a site name, a feature flag, a mail sender, an API key. You read them through a typed API, so a setting stored as a number never silently comes back as a string, and a wrong-type read fails instead of hiding behind a default.

The core pieces are:

- The **`Settings` service** (`src/settings.rs`) is what you resolve from the container. It carries the typed key-value API, groups, encryption, locking, and caching.
- **`SettingsGroup`** (`src/groups.rs`) is the trait that turns a struct into a settings group for one area of your app.
- **`SettingsMigrator`** (`src/migrator.rs`) brings stored settings in step with your code: add, rename, update, delete, encrypt.
- **`SettingsStore`** (`src/stores.rs`) is the storage trait, with database, memory, and Redis implementations.
- **`SettingsConfig`** (`src/config.rs`) is the environment section the provider reads.
- The **events** (`src/events.rs`) are `SettingsSaved`, `SettingsDeleted`, and `SettingsLoaded`.
- The **commands** (`src/commands.rs`) are `settings:list`, `settings:get`, `settings:set`, `settings:forget`, `settings:lock`, and `settings:unlock`.

This guide uses one example throughout: a site called Acme. Its name and active flag live in a `GeneralSettings` group, its mail sender in a nested struct inside that group, and its API key as an encrypted setting. Swap in your own names. The flow stays the same.

```rust
use rupirate::settings::SettingsGroup;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MailSettings {
    pub from: String,
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GeneralSettings {
    pub site_name: String,
    pub site_active: bool,
    pub mail: MailSettings,
}

impl SettingsGroup for GeneralSettings {
    fn group() -> &'static str {
        "general"
    }
}
```

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["settings"] }
```

```bash
cargo add rupirate --features settings
```

For the Redis store, enable the forwarding feature instead: `features = ["settings_redis"]`.

Or install the crate directly:

```toml
[dependencies]
rupirate-settings = "0.4.0"
```

Examples use the facade paths (`rupirate::settings::`). If you installed the crate directly, use `rupirate_settings::` instead.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::settings::SettingsServiceProvider);
});
```

The provider registers the `Settings` service as a singleton, the six console commands, and the migrations. There is no config file to publish or write. Every setting comes from an environment variable and has a default. See [Configuration](#configuration).

### Migrations

Run your application's `migrate` command once after registering the provider. The package ships two migration files:

| File | What it does |
|---|---|
| `database/migrations/2026_12_02_000000_create_settings_table.rs` | Creates the `settings` table: `id`, `key` (unique), and `value` as JSON text. |
| `database/migrations/2026_12_08_000000_add_locked_to_settings_table.rs` | Adds the `locked` boolean column, default `false`. |

The framework's migrations are forward only, so there is no down migration. The shipped migrations always create a table named `settings`. A custom `SETTINGS_TABLE` needs its own migration.

## Getting Started

Resolve `Settings` from the container and use it directly. The service is a singleton, so every handler sees the same instance and the same cache.

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn show_site(settings: Inject<Settings>) -> laravel::Result<String> {
    settings.set("general.site_name", "Acme").await?;
    settings.set("general.site_active", true).await?;
    let name = settings.get_or("general.site_name", "Untitled".into()).await?;
    Ok(name)
}
```

The calls store `"Acme"` under `general.site_name` and `true` under `general.site_active`, then read the name back as a `String`. `get_or` returns your default when the key was never set. The sections below cover reading and writing in detail, then groups, which are how you model a whole area at once.

## The Typed Key-Value API

The API lives in `src/settings.rs`. Values are any serializable type: strings, numbers, booleans, lists, structs. They are stored as JSON and decoded back into the type you ask for.

Keys are dotted paths such as `general.site_name` or `mail.from.address`. Each segment holds letters, digits, `_`, or `-`, with no empty segments, and a key is at most 255 bytes. Anything else is rejected with an invalid key error. A value is at most 1 MiB as JSON (`MAX_VALUE_BYTES`). Settings are configuration, not blob storage.

### Reading values

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn read_site(settings: Inject<Settings>) -> laravel::Result<String> {
    let name: Option<String> = settings.get("general.site_name").await?;
    let users: i64 = settings.get_or("general.users", 0).await?;
    let has_name: bool = settings.has("general.site_name").await?;
    let raw: Option<serde_json::Value> = settings.get_raw("general.site_name").await?;
    Ok(format!("{name:?} {users} {has_name} {raw:?}"))
}
```

`get` returns `None` when the key was never set. Asking for the wrong type is an error, not a silent default: storing `42` and reading it as a `String` fails. The error names the key and the type you asked for, and it never echoes the stored value.

`get_or` returns your default only when the key is missing. A wrong type still fails, so a bad stored value cannot hide behind a default. `get_raw` returns the stored JSON value itself, for code that works with JSON directly.

### Writing values

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn write_site(settings: Inject<Settings>) -> laravel::Result<()> {
    settings.set("general.site_name", "Acme").await?;
    settings.set("general.users", 42).await?;
    settings.set_many([("general.site_active", true), ("general.open", true)]).await?;
    settings.set_raw("general.site_name", serde_json::json!("Acme")).await?;
    Ok(())
}
```

`set` creates the key when it does not exist yet and overwrites it when it does. `set_many` checks every key, value size, and lock before writing anything, so a bad or locked key does not leave a half-applied batch. The writes themselves are individual, not one database transaction, so a store failure mid-batch can still leave earlier keys stored. `set_raw` stores a pre-built JSON value instead of serializing one for you.

**Warning:** Non-finite floats store as JSON null. That is `serde_json` behavior: `set("f", f64::NAN)` stores `null`, and reading it back gives `null`, not `NaN`.

### Deleting values

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn clear_site(settings: Inject<Settings>) -> laravel::Result<String> {
    let removed: bool = settings.forget("general.site_name").await?;
    let removed_count: usize = settings.forget_with_prefix("mail.").await?;
    Ok(format!("removed {removed}, then {removed_count} mail keys"))
}
```

`forget` returns whether anything was there. Deleting a locked key fails, so you unlock it first. Forgetting a key that was not set dispatches no event.

### Working with prefixes

```rust
use std::collections::HashMap;

use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn dump_site(
    settings: Inject<Settings>,
) -> laravel::Result<HashMap<String, serde_json::Value>> {
    let mail: HashMap<String, serde_json::Value> =
        settings.all_with_prefix("mail.").await?;
    let _all: HashMap<String, serde_json::Value> = settings.all().await?;
    Ok(mail)
}
```

`all` returns every setting as key to JSON value. `all_with_prefix("mail.")` returns every key under `mail.`, and `all_with_prefix("mail")` returns the exact key `mail` plus `mail.*`. A prefix without a trailing dot never crosses a segment boundary, so `forget_with_prefix("mail")` does not delete `mailbox.host`.

`forget_with_prefix` checks locks before it deletes anything. When a key under the prefix is locked, it fails and deletes nothing.

## Settings Groups

A group is a struct for one area of your app. The trait lives in `src/groups.rs`, and the load and save methods live in `src/settings.rs`. The running example's `GeneralSettings` is the group for everything under `general.`.

### Load and save a group

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn rename_site(settings: Inject<Settings>) -> laravel::Result<()> {
    let mut general = settings.load_group::<GeneralSettings>().await?;
    general.site_name = "Acme".into();
    general.site_active = true;
    settings.save_group(&general).await?;
    Ok(())
}
```

`load_group` reads every key under `general.` and builds the struct. `save_group` stores every top-level field under `general.field`. Each field becomes one row, so `site_name` lands under `general.site_name` and the nested `mail` struct under `general.mail`.

### Defaults and missing keys

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn fresh_site(settings: Inject<Settings>) -> laravel::Result<String> {
    let general = settings.load_group::<GeneralSettings>().await?;
    Ok(general.site_name)
}
```

On a fresh install this returns `""`, the `Default` value. A group works before any of its settings are stored: missing keys fall back to the struct's `Default` values. A field you add later gets its default until it is saved, so old rows never break a new field.

The struct must derive `Serialize`, `Deserialize`, and `Default`. A field renamed with `#[serde(rename)]` to something that is not a valid key fails the save, so a bad rename cannot write a row that breaks every later read.

### Nested structs

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn tune_mail(settings: Inject<Settings>) -> laravel::Result<String> {
    settings
        .set(
            "general.mail",
            MailSettings { from: "hi@acme.test".into(), host: "smtp".into() },
        )
        .await?;
    settings.set("general.mail.host", "relay").await?;
    let general = settings.load_group::<GeneralSettings>().await?;
    Ok(general.mail.host)
}
```

This returns `"relay"`. A nested struct is stored as one JSON value under its field key (`general.mail`). A single key set by hand (`general.mail.host`) overlays into the matching nested field on load. Stored keys are applied in sorted order, so a whole-field value and a leaf value combine deterministically: the leaf wins for its own path.

### Locking and group saves

A group save skips locked fields and saves the rest, keeping the stored value for the locked field. You delete a whole group with `forget_group`, which fails before deleting anything when a key in the group is locked.

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn guarded_save(settings: Inject<Settings>) -> laravel::Result<usize> {
    settings.lock("general.site_name").await?;
    let mut general = settings.load_group::<GeneralSettings>().await?;
    general.site_name = "Other".into();
    settings.save_group(&general).await?;
    settings.unlock("general.site_name").await?;
    settings.forget_group::<GeneralSettings>().await
}
```

The save stores every field except `site_name`, which keeps its stored value. The final `forget_group` runs after the unlock and returns how many keys it removed. Called while `site_name` is still locked, it fails and deletes nothing.

## Encrypted Settings

Encryption lives in `src/encrypted.rs` and the `set_encrypted` and `get_encrypted` methods in `src/settings.rs`. A secret is encrypted with the app key (`APP_KEY`, through `laravel::crypt`), so the database and the cache hold ciphertext, never plaintext.

### Storing and reading secrets

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn api_key(settings: Inject<Settings>) -> laravel::Result<Option<String>> {
    settings.set_encrypted("api.key", "sk-live-123").await?;
    let key: Option<String> = settings.get_encrypted("api.key").await?;
    assert!(settings.is_encrypted("api.key").await?);
    Ok(key)
}
```

`get` on an encrypted key fails with a type error: the stored value is a marker object, not a string. `get_raw` returns the marker object, and `all` returns it too, so plaintext never leaks through a dump. `get_encrypted` on a plain value fails, and a wrong-type encrypted read never echoes the secret.

Encryption needs an application context: a request, a command, or `app.scope`. A `Settings` service built outside the app cannot encrypt or decrypt, and those calls fail with an error instead of panicking.

**Note:** Encrypted values cannot live in groups. Loading a group whose stored field is encrypted fails, because decryption cannot run during deserialization. Keep secrets on `set_encrypted` and `get_encrypted`.

### Key rotation

Decryption tries the current key, then each key in `APP_PREVIOUS_KEYS`. You rotate by copying the current `APP_KEY` into `APP_PREVIOUS_KEYS` and generating a new one: old values stay readable until they are re-saved. A value that cannot be decrypted, because it was tampered with or encrypted with a key you no longer have, fails with an encryption error.

Encrypting the same value twice gives different ciphertexts, so the database cannot be filtered by an encrypted value.

### The marker shape

An encrypted value is stored as a one-key JSON object:

```json
{"__rupirate_encrypted": "<ciphertext>"}
```

The marker keeps ciphertext recognizable so reads never mistake it for a plain value. A plain object that happens to have exactly this one key is treated as encrypted. That shape is reserved, so do not store it by hand. The console commands print `[encrypted]` for these values instead of the value.

## Locking Settings

Locking lives in `src/settings.rs` and the `locked` column the second migration adds. You lock a key to stop accidental writes while a value must stay put.

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn lock_site_name(settings: Inject<Settings>) -> laravel::Result<()> {
    settings.set("general.site_name", "Acme").await?;
    assert!(settings.lock("general.site_name").await?);
    assert!(settings.is_locked("general.site_name").await?);
    assert!(settings.set("general.site_name", "Other").await.is_err());
    assert!(settings.forget("general.site_name").await.is_err());
    assert_eq!(settings.locked_keys().await?, vec!["general.site_name"]);
    assert!(settings.unlock("general.site_name").await?);
    Ok(())
}
```

`lock` and `unlock` return whether the key exists: a missing key cannot be locked. `set`, `set_many`, `set_encrypted`, `set_raw`, `forget`, and every migrator write refuse a locked key. `save_group` skips locked fields instead of failing. `forget_with_prefix` and `forget_group` fail before deleting anything when a key in range is locked.

**Warning:** A lock is a guard against accidental writes, not a concurrent lock. A write already in flight when you lock can still land.

## Settings Migrations

The migrator lives in `src/migrator.rs`. You use it to bring stored settings in step with the code that reads them: add a new setting with its default, rename one, rewrite values, or delete what is gone.

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn migrate_site(settings: Inject<Settings>) -> laravel::Result<()> {
    let migrator = settings.migrator();
    migrator.add("general.site_name", "Acme").await?;
    migrator.rename("general.site_name", "general.name").await?;
    migrator
        .update("general.users", |value| {
            serde_json::json!(value.as_i64().unwrap_or(0) + 1)
        })
        .await?;
    migrator.delete("general.old_flag").await?;
    Ok(())
}
```

Adding a key that already exists fails, and renaming, updating, or deleting a key that is not there fails. A migration that runs twice fails loudly instead of silently overwriting data. The full method list is in [Migrator methods](#migrator-methods).

`rename` is two writes, not one transaction: if the delete fails after the new key is written, the value exists under both keys. `update` reads the value and then saves it, so a concurrent write between the read and the save can be overwritten. Migrations run once, at deploy time, where neither happens in practice.

### Migrating a group

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn migrate_general(settings: Inject<Settings>) -> laravel::Result<()> {
    let group = settings.migrator().in_group("general")?;
    group.add("timezone", "Europe/Brussels").await?;
    group.rename("timezone", "local_timezone").await?;
    group
        .update("local_timezone", |_| serde_json::json!("America/New_York"))
        .await?;
    group.delete("local_timezone").await?;
    Ok(())
}
```

`in_group` scopes the migrator to one group: every key is prefixed with `group.` before it runs, and every migrator method has a group form. The group name is one segment of letters, digits, `_`, or `-`, with no dots.

### Encrypted migrations

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn migrate_secrets(settings: Inject<Settings>) -> laravel::Result<()> {
    let migrator = settings.migrator();
    migrator.add_encrypted("api.key", "sk-live-123").await?;
    migrator.encrypt("api.old_key").await?;
    migrator.decrypt("api.old_key").await?;
    Ok(())
}
```

`add_encrypted` stores a new secret, and `encrypt` converts an existing plain value to encrypted in place. `decrypt` converts it back. Both fail on a missing or locked key, and each refuses a value that is already in the target state. `update_encrypted` rewrites an encrypted value with a closure that sees the current typed value, and plain `update` refuses encrypted keys.

## Caching

Caching lives in `src/settings.rs`. The cache is in memory, per process, and it holds every setting as JSON.

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn cached_site(settings: Inject<Settings>) -> laravel::Result<()> {
    let _all = settings.all().await?;
    settings.set("general.site_name", "Acme").await?;
    settings.clear_cache();
    Ok(())
}
```

The first `all()` call loads the whole table, and later calls read the cache. Single-key reads hit the store directly until the cache is populated, so a lone `get` does not load the table. Writes on this process update the cache, so reads on the same instance never go stale. A write lands in the cache generation before the store write, so a load that overlaps a write reloads instead of caching a snapshot that predates it.

`SETTINGS_CACHE_TTL` sets how long the cache lives, in seconds. `0`, the default, never expires: the cache is only refreshed by writes on this process or `clear_cache()`. An expired cache is reloaded from the table on the next read. Set `SETTINGS_CACHE=false` to turn caching off entirely.

**Warning:** The cache is process-local. A write on one app instance does not clear another instance's cache. Call `clear_cache()`, set a TTL, or set `SETTINGS_CACHE=false` when settings are shared across workers.

## Events

The events live in `src/events.rs`: `SettingsSaved`, `SettingsDeleted`, and `SettingsLoaded`. You listen to them like any other framework event:

```rust
use laravel::event::Event;
use laravel::Application;
use rupirate::settings::events::SettingsSaved;

async fn log_save(event: Event<SettingsSaved>) {
    println!("setting {} was saved", event.key);
}

pub fn register_events() -> Application {
    Application::configure()
        .with_events(|events, _| {
            events.listen(log_save);
        })
        .create()
}
```

`SettingsSaved` carries the key that was stored, and `SettingsDeleted` carries the key that was removed. `SettingsLoaded` carries the group that was loaded and whether the values came from the in-memory cache (`from_cache`). Forgetting a key that was not set dispatches nothing.

Events fire only inside the application: a request, a command, or `app.scope`. A `Settings` service used outside the app skips dispatching instead of panicking, so the service stays usable there. A listener that fails makes the write fail too, with the listener's error. The setting was already stored: the failure is in the reaction to it, not the write.

## Console Commands

The commands live in `src/commands.rs`. They run against the same service the app uses:

```bash
cargo run -- settings:list
cargo run -- settings:get general.site_name
cargo run -- settings:set general.site_name Acme
cargo run -- settings:set general.users 42
cargo run -- settings:forget general.site_name
cargo run -- settings:lock general.site_name
cargo run -- settings:unlock general.site_name
```

`settings:list` prints every setting sorted by key as `key = value`. Encrypted values print as `key = [encrypted]`, and `settings:get` on an encrypted key reports that the setting is encrypted. `settings:set` parses the value as JSON when it parses, and stores it as a string otherwise, so `42` stores a number and `Acme` stores a string. Locking or unlocking a key that is not set reports that it is not set.

## Stores

The stores live in `src/stores.rs`. The service picks one from the `driver` config.

### The database store

The database store keeps one row per key in the configured table, with values as JSON text. It writes with an upsert keyed on the unique `key` column, so a `set` creates the row or overwrites its value without touching the `locked` flag.

A row with an invalid key or invalid JSON fails the read that hits it, instead of silently skipping the row. A direct database edit that writes a bad row breaks reads until the row is fixed.

The table name is restricted to a safe SQL identifier (`[A-Za-z_][A-Za-z0-9_]*`, at most 64 characters). An unsafe `SETTINGS_TABLE` fails at boot instead of reaching the query or silently using another table. An unknown `driver` fails at boot too: it is `database`, `memory`, or `redis` (with the feature), nothing else. The driver value is trimmed and lower-cased first, so `Database` works.

### The memory store

The memory store keeps everything in a `HashMap`. It is handy for tests, or for apps with no database. Nothing persists across restarts. Its `Debug` output redacts the values and shows only the count, so a debug print never leaks a secret.

```rust
use rupirate::settings::Settings;

pub async fn memory_site() -> laravel::Result<Option<String>> {
    let settings = Settings::in_memory();
    settings.set("general.site_name", "Acme").await?;
    settings.get::<String>("general.site_name").await
}
```

`SETTINGS_DRIVER=memory` gives the container service the same store.

### The Redis store

With the `redis` feature enabled, `SETTINGS_DRIVER=redis` stores values in a Redis hash and locks in a Redis set, through a named framework Redis connection. Through the facade, enable `settings_redis`; installed directly, enable the crate's `redis` feature:

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["settings_redis"] }
```

```text
SETTINGS_DRIVER=redis
SETTINGS_REDIS_CONNECTION=default
SETTINGS_REDIS_PREFIX=settings
```

Values live in the hash `{settings}:values` and locks in the set `{settings}:locked`. The braces are a cluster hash tag, so both keys land in one slot. The store needs an application context, because the connection comes from the app. Without the feature, `SETTINGS_DRIVER=redis` fails at boot instead of silently using another store.

### Your own store

You plug in your own storage by implementing `SettingsStore` and passing it to `Settings::from_store`. The service adds validation, locking checks, caching, encryption, groups, and events on top of your store. The trait methods are the raw operations: read all, read one, write one, delete, and the lock operations. Look at `MemoryStore` in `src/stores.rs` for the smallest working example.

```rust
use rupirate::settings::{MemoryStore, Settings};

pub async fn custom_store_site() -> laravel::Result<Option<String>> {
    let settings = Settings::from_store(MemoryStore::new());
    settings.set("general.site_name", "Acme").await?;
    settings.get::<String>("general.site_name").await
}
```

You can also build a service for a specific table with `Settings::on_table("settings")`, or from a config section with `Settings::new(config)`. `Settings::try_new(config)` is the fallible form, for code that would rather handle a bad driver or table name than fail at boot.

## Configuration

The config lives in `src/config.rs`. You override it in `src/config/` like any other section. Every value comes from an environment variable, with the default shown.

| Setting | Env var | Default | What it does |
|---|---|---|---|
| `table` | `SETTINGS_TABLE` | `settings` | The database table settings live in. |
| `cache` | `SETTINGS_CACHE` | `true` | Cache all settings in memory after the first read. |
| `cache_ttl` | `SETTINGS_CACHE_TTL` | `0` | How long the cache lives, in seconds. `0` never expires. |
| `driver` | `SETTINGS_DRIVER` | `database` | Where settings live: `database`, `memory`, or `redis` (with the `redis` feature). |
| `redis_connection` | `SETTINGS_REDIS_CONNECTION` | `default` | Named framework Redis connection for the redis driver. |
| `redis_prefix` | `SETTINGS_REDIS_PREFIX` | `settings` | Key prefix for the redis driver. |

## API Reference

### Settings methods

| Method | What it does |
|---|---|
| `get::<T>(key)` | The value as `T`, or `None` when unset. A wrong type is an error. |
| `get_or(key, default)` | The value, or your default when unset. |
| `get_raw(key)` | The stored JSON value, or `None` when unset. |
| `has(key)` | Whether the key is set. |
| `set(key, value)` | Store a serializable value. Refuses a locked key. |
| `set_raw(key, value)` | Store a pre-built JSON value. |
| `set_many(items)` | Store several values, checked before any write. |
| `set_encrypted(key, value)` | Store a value encrypted with the app key. |
| `get_encrypted::<T>(key)` | Read an encrypted value back as `T`. |
| `is_encrypted(key)` | Whether the stored value is an encrypted marker. |
| `forget(key)` | Delete a key. Returns whether anything was there. |
| `forget_with_prefix(prefix)` | Delete every key under a prefix. Returns the count. |
| `all()` | Every setting as key to JSON value. |
| `all_with_prefix(prefix)` | Every setting under a prefix. |
| `clear_cache()` | Drop the in-memory cache. The next read reloads. |
| `lock(key)` / `unlock(key)` | Lock or unlock a key. Returns whether the key exists. |
| `is_locked(key)` / `locked_keys()` | Lock state for one key, or every locked key. |
| `load_group::<G>()` / `save_group(&group)` | Load or save a settings group struct. |
| `forget_group::<G>()` | Delete every key in a group. Returns the count. |
| `migrator()` | The settings migrator for this service. |

Constructors: `Settings::new(config)`, `Settings::try_new(config)`, `Settings::on_table(table)`, `Settings::from_store(store)`, and `Settings::in_memory()`. `with_cache(enabled, ttl)` adjusts caching on a service you built yourself. `validate_key(key)` checks a key without touching the store, and `MAX_VALUE_BYTES` is the 1 MiB value cap.

### Migrator methods

| Method | What it does |
|---|---|
| `add(key, value)` | Stores the value, failing when the key already exists. |
| `add_encrypted(key, value)` | Stores the value encrypted, failing when the key already exists. |
| `rename(from, to)` | Moves a setting, keeping its value. Fails when `from` is not set, when `to` already exists, or when `from` is locked. |
| `update(key, closure)` | Rewrites the JSON value with a closure that sees the current value. Fails when the key is not set, is locked, or is encrypted. |
| `update_typed::<T>(key, closure)` | Rewrites a typed value with a closure that sees the current `T`. |
| `update_encrypted::<T>(key, closure)` | Rewrites an encrypted value with a closure that sees the current `T`. |
| `delete(key)` | Deletes the key. Returns whether anything was there. Fails on a locked key. |
| `encrypt(key)` | Encrypts the plain value at the key, in place. Fails when the key is not set, is already encrypted, or is locked. |
| `decrypt(key)` | Decrypts the encrypted value at the key back to plain text, in place. |
| `in_group(group)` | The same migrator, scoped to one group prefix. |

### Commands

| Command | What it does |
|---|---|
| `cargo run -- settings:list` | Print every setting sorted by key. Encrypted values print as `[encrypted]`. |
| `cargo run -- settings:get <key>` | Print one setting's value as JSON. |
| `cargo run -- settings:set <key> <value>` | Store a value, parsed as JSON when it parses, else a string. |
| `cargo run -- settings:forget <key>` | Delete one setting. |
| `cargo run -- settings:lock <key>` | Lock a setting against writes and deletes. |
| `cargo run -- settings:unlock <key>` | Unlock a locked setting. |

## Troubleshooting

**A read fails with a type error.** The stored value does not decode into the type you asked for, or the key holds an encrypted marker and you read it with `get`. Read secrets with `get_encrypted`, and check the stored shape with `settings:get`.

**Another worker does not see a new value.** The cache is process-local and never expires by default. Call `clear_cache()` on that worker, set `SETTINGS_CACHE_TTL`, or set `SETTINGS_CACHE=false`.

**Boot fails on the driver or table name.** `SETTINGS_DRIVER` must be `database`, `memory`, or `redis` with the feature enabled, and `SETTINGS_TABLE` must be a safe SQL identifier. Both fail at boot by design, instead of silently using another store or table.

**Encryption fails outside the app.** `set_encrypted` and `get_encrypted` need an application context, because the app key lives there. Run the code in a request, a command, or `app.scope`.

**A group load fails after a field was encrypted.** Encrypted values cannot live in groups. Move the secret to its own key with `set_encrypted` and delete the group field's row.

## Limitations

- The cache is process-local. A write on one app instance does not clear another instance's cache. Call `clear_cache()`, set a TTL, or disable caching when workers share the table.
- There is no auto-discovery of settings groups and no code generator. You write each group struct and its `SettingsGroup` impl by hand, and register nothing.
- Encrypted values cannot live in groups. Loading a group with an encrypted field fails. Keep secrets on `set_encrypted` and `get_encrypted`.
- The shipped migrations always create a table named `settings`. A custom `SETTINGS_TABLE` needs its own migration.
- `rename` is two writes, not one transaction, and `set_many` writes each key on its own after checking the batch.
- A lock is a guard against accidental writes, not a concurrent lock.
- Non-finite floats store as JSON null, because that is what `serde_json` does with them.
- Database behavior is verified against SQLite. Other databases are untested. The Redis store is not verified against a live Redis server in this crate's own test runs; the live test is opt-in through `SETTINGS_TEST_REDIS_URL`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-settings/LICENSE).
