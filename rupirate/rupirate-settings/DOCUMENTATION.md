# rupirate-settings

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Typed key-value API](#typed-key-value-api)
  - [Reading values](#reading-values)
  - [Writing values](#writing-values)
  - [Deleting values](#deleting-values)
  - [Working with prefixes](#working-with-prefixes)
- [Settings groups](#settings-groups)
  - [Load and save a group](#load-and-save-a-group)
  - [Defaults and missing keys](#defaults-and-missing-keys)
  - [Nested structs](#nested-structs)
  - [Locking and group saves](#locking-and-group-saves)
- [Encrypted settings](#encrypted-settings)
  - [Storing and reading secrets](#storing-and-reading-secrets)
  - [Key rotation](#key-rotation)
  - [The marker shape](#the-marker-shape)
- [Locking settings](#locking-settings)
- [Settings migrations](#settings-migrations)
  - [The migrator methods](#the-migrator-methods)
  - [Migrating a group](#migrating-a-group)
  - [Encrypted migrations](#encrypted-migrations)
- [Caching](#caching)
  - [Cache scope and staleness](#cache-scope-and-staleness)
  - [Cache TTL](#cache-ttl)
- [Events](#events)
  - [Listening to events](#listening-to-events)
- [Console commands](#console-commands)
- [Stores](#stores)
  - [The database store](#the-database-store)
  - [Your own store](#your-own-store)
  - [The Redis store](#the-redis-store)
  - [The memory store](#the-memory-store)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to store application settings that change at runtime: a site name, a feature flag, a mail sender, an API key. You read them through a typed API, so a setting stored as a number never silently comes back as a string.

The core pieces are:

- `Settings` in `src/settings.rs`: the service you resolve from the container, with the typed key-value API, groups, encryption, locking, and caching.
- `SettingsGroup` in `src/groups.rs`: the trait that turns a struct into a settings group.
- `SettingsMigrator` in `src/migrator.rs`: the migrator that brings stored settings in step with your code.
- `SettingsStore` in `src/stores.rs`: the storage trait, with `DatabaseStore` and `MemoryStore`.
- `SettingsConfig` in `src/config.rs`: the four settings the provider reads from the environment.
- The events in `src/events.rs`: `SettingsSaved`, `SettingsDeleted`, and `SettingsLoaded`.
- The commands in `src/commands.rs`: `settings:list`, `settings:get`, `settings:set`, `settings:forget`, `settings:lock`, and `settings:unlock`.
- The migrations in `database/migrations/`: the `settings` table and its `locked` column.

The running example in this guide configures a site called Acme. You store its name and active flag in a `GeneralSettings` group, its mail sender in a nested struct, and its API key as an encrypted setting.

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

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["settings"] }
```

```bash
# Or with cargo:
cargo add rupirate --features settings
```

Examples use the facade paths (`rupirate::settings::`). If you installed the crate directly, use `rupirate_settings::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-settings = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-settings = { path = "../rupirate-settings" }
```

You register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::settings::SettingsServiceProvider);
})
```

You run `laravel migrate` once. The package ships two migrations: one creates the `settings` table (`id`, `key` unique, `value` as JSON text), and one adds the `locked` boolean column (default `false`).

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

You resolve `Settings` from the container and use it directly. The service is a singleton, so every handler sees the same instance and the same cache.

```rust
use laravel::container::Inject;
use rupirate::settings::Settings;

pub async fn show(settings: Inject<Settings>) -> laravel::Result<String> {
    settings.set("general.site_name", "Acme").await?;
    let name = settings.get_or("general.site_name", "Untitled".into()).await?;
    Ok(name)
}
```

The call stores `"Acme"` under `general.site_name` and reads it back as a `String`. You ask for a default with `get_or` when the key was never set.

## Typed key-value API

The API lives in `src/settings.rs`. Values are any serializable type: strings, numbers, booleans, lists, structs. They are stored as JSON and decoded back into the type you ask for.

Keys are dotted paths such as `general.site_name` or `mail.from.address`. Each segment holds letters, digits, `_`, or `-`, with no empty segments, and a key is at most 255 bytes. Anything else is rejected with an invalid key error. A value is at most 1 MiB as JSON (`MAX_VALUE_BYTES`); settings are configuration, not blob storage.

### Reading values

```rust
let name: Option<String> = settings.get("general.site_name").await?;
let users: i64 = settings.get_or("general.users", 0).await?;
let has: bool = settings.has("general.site_name").await?;
let raw: Option<serde_json::Value> = settings.get_raw("general.site_name").await?;
```

`get` returns `None` when the key was never set. Asking for the wrong type is an error, not a silent default: storing `42` and reading it as a `String` fails. The error names the key and the type you asked for, and it never echoes the stored value.

`get_or` returns your default only when the key is missing. A wrong type still fails, so a bad stored value cannot hide behind a default.

### Writing values

```rust
settings.set("general.site_name", "Acme").await?;
settings.set("general.users", 42).await?;
settings.set("mail.from", MailSettings { from: "hi@acme.test".into(), host: "smtp".into() }).await?;
settings.set_many([("a", 1), ("b", 2)]).await?;
settings.set_raw("general.site_name", serde_json::json!("Acme")).await?;
```

`set` creates the key when it does not exist yet, and overwrites it when it does. `set_many` checks every key, value size, and lock before writing anything, so a bad or locked key does not leave a half-applied batch; the writes themselves are individual, not one database transaction. `set_raw` stores a pre-built JSON value instead of serializing one for you.

> [!WARNING]
> Non-finite floats store as JSON null. That is `serde_json` behavior: `set("f", f64::NAN)` stores `null`, and reading it back gives `null`, not `NaN`.

### Deleting values

```rust
let removed: bool = settings.forget("general.site_name").await?;
let removed_count: usize = settings.forget_with_prefix("mail.").await?;
```

`forget` returns whether anything was there. Deleting a locked key fails, so you unlock it first.

### Working with prefixes

```rust
let all: HashMap<String, serde_json::Value> = settings.all().await?;
let mail: HashMap<String, serde_json::Value> = settings.all_with_prefix("mail.").await?;
```

`all` returns every setting as key to JSON value. `all_with_prefix("mail.")` returns every key under `mail.`, and `all_with_prefix("mail")` returns the exact key `mail` plus `mail.*`. A prefix without a trailing dot never crosses a segment boundary, so `forget_with_prefix("mail")` does not delete `mailbox.host`.

`forget_with_prefix` checks locks before it deletes anything. When a key under the prefix is locked, it fails and deletes nothing.

## Settings groups

A group is a struct for one area of your app. The trait lives in `src/groups.rs`, and the load and save methods live in `src/settings.rs`.

### Load and save a group

```rust
let mut general = settings.load_group::<GeneralSettings>().await?;
general.site_name = "Acme".into();
general.site_active = true;
settings.save_group(&general).await?;
```

`load_group` reads every key under `general.` and builds the struct. `save_group` stores every top-level field under `general.field`. Each field becomes one row, so `site_name` lands under `general.site_name`.

### Defaults and missing keys

```rust
let general = settings.load_group::<GeneralSettings>().await?;
assert_eq!(general.site_name, "");
```

A group works before any of its settings are stored: missing keys fall back to the struct's `Default` values. A field you add later gets its default until it is saved, so old rows never break a new field.

The struct must derive `Serialize`, `Deserialize`, and `Default`. A field renamed with `#[serde(rename)]` to something that is not a valid key fails the save, so a bad rename cannot write a row that breaks every later read.

### Nested structs

```rust
settings.set("general.mail", MailSettings { from: "hi@acme.test".into(), host: "smtp".into() }).await?;
settings.set("general.mail.host", "relay").await?;
let general = settings.load_group::<GeneralSettings>().await?;
assert_eq!(general.mail.host, "relay");
```

A nested struct is stored as one JSON value under its field key (`general.mail`). A single key set by hand (`general.mail.host`) overlays into the matching nested field on load. Stored keys are applied in sorted order, so a whole-field value and a leaf value combine deterministically: the leaf wins for its own path.

### Locking and group saves

A group save skips locked fields and saves the rest, keeping the stored value for the locked field. That matches the spatie `save()` behavior for locked properties. You delete a whole group with `forget_group`, which fails before deleting anything when a key in the group is locked.

```rust
settings.lock("general.site_name").await?;
settings.save_group(&general).await?; // site_name keeps its stored value
let removed = settings.forget_group::<GeneralSettings>().await?; // fails while site_name is locked
```

## Encrypted settings

Encryption lives in `src/encrypted.rs` and the `set_encrypted` / `get_encrypted` methods in `src/settings.rs`. A secret is encrypted with the app key (`APP_KEY`, through `laravel::crypt`), so the database and the cache hold ciphertext, never plaintext.

### Storing and reading secrets

```rust
settings.set_encrypted("api.key", "sk-live-123").await?;
let key: Option<String> = settings.get_encrypted("api.key").await?;
assert!(settings.is_encrypted("api.key").await?);
```

`get` on an encrypted key fails with a type error: the stored value is a marker object, not a string. `get_raw` returns the marker object, and `all` returns it too, so plaintext never leaks through a dump. `get_encrypted` on a plain value fails, and a wrong-type encrypted read never echoes the secret.

Encryption needs an application context: a request, a command, or `app.scope`. A `Settings` service built outside the app cannot encrypt or decrypt, and those calls fail with an error instead of panicking.

### Key rotation

Decryption tries the current key, then each key in `APP_PREVIOUS_KEYS`. You rotate by copying the current `APP_KEY` into `APP_PREVIOUS_KEYS` and generating a new one: old values stay readable until they are re-saved. A value that cannot be decrypted, because it was tampered with or encrypted with a key you no longer have, fails with an encryption error.

Encrypting the same value twice gives different ciphertexts, so the database cannot be filtered by an encrypted value.

### The marker shape

An encrypted value is stored as a one-key JSON object:

```json
{"__rupirate_encrypted": "<ciphertext>"}
```

The marker keeps ciphertext recognizable so reads never mistake it for a plain value. A plain object that happens to have exactly this one key is treated as encrypted. That shape is reserved, so do not store it by hand. The console commands print `[encrypted]` for these values instead of the value.

## Locking settings

Locking lives in `src/settings.rs` and the `locked` column the second migration adds. You lock a key to stop accidental writes while a value must stay put.

```rust
settings.set("general.site_name", "Acme").await?;
assert!(settings.lock("general.site_name").await?);
assert!(settings.is_locked("general.site_name").await?);
assert!(settings.set("general.site_name", "Other").await.is_err());
assert!(settings.forget("general.site_name").await.is_err());
assert_eq!(settings.locked_keys().await?, vec!["general.site_name"]);
assert!(settings.unlock("general.site_name").await?);
```

`lock` and `unlock` return whether the key exists: a missing key cannot be locked. `set`, `set_many`, `set_encrypted`, `set_raw`, `forget`, and every migrator write refuse a locked key. `save_group` skips locked fields instead of failing. `forget_with_prefix` and `forget_group` fail before deleting anything when a key in range is locked.

> [!WARNING]
> A lock is a guard against accidental writes, not a concurrent lock. A write already in flight when you lock can still land.

## Settings migrations

The migrator lives in `src/migrator.rs`. You use it to bring stored settings in step with the code that reads them: add a new setting with its default, rename one, rewrite values, or delete what is gone.

```rust
let migrator = settings.migrator();
migrator.add("general.site_name", "Acme").await?;
migrator.rename("general.site_name", "general.name").await?;
migrator.update("general.users", |value| {
    serde_json::json!(value.as_i64().unwrap_or(0) + 1)
}).await?;
migrator.delete("general.old_flag").await?;
```

### The migrator methods

| Method | What it does |
|---|---|
| `add(key, value)` | Stores the value, failing when the key already exists. |
| `add_encrypted(key, value)` | Stores the value encrypted, failing when the key already exists. |
| `rename(from, to)` | Moves a setting, keeping its value. Fails when `from` is not set, when `to` already exists, or when `from` is locked. |
| `update(key, closure)` | Rewrites the JSON value with a closure that sees the current value. Fails when the key is not set, is locked, or is encrypted (use `update_encrypted`). |
| `update_typed::<T>(key, closure)` | Rewrites a typed value with a closure that sees the current `T`. |
| `update_encrypted::<T>(key, closure)` | Rewrites an encrypted value with a closure that sees the current `T`. |
| `delete(key)` | Deletes the key. Returns whether anything was there. Fails on a locked key. |
| `encrypt(key)` | Encrypts the plain value at the key, in place. Fails when the key is not set, is already encrypted, or is locked. |
| `decrypt(key)` | Decrypts the encrypted value at the key back to plain text, in place. |

Adding a key that already exists fails, and renaming, updating, or deleting a key that is not there fails. A migration that runs twice fails loudly instead of silently overwriting data.

`rename` is two writes, not one transaction: if the delete fails after the new key is written, the value exists under both keys. `update` reads the value and then saves it, so a concurrent write between the read and the save can be overwritten. Migrations run once, at deploy time, where neither happens in practice.

### Migrating a group

```rust
let group = migrator.in_group("general")?;
group.add("timezone", "Europe/Brussels").await?;
group.rename("timezone", "local_timezone").await?;
group.update("local_timezone", |_| serde_json::json!("America/New_York")).await?;
group.delete("local_timezone").await?;
```

`in_group` scopes the migrator to one group: every key is prefixed with `group.` before it runs, and every migrator method has a group form. The group name is one segment of letters, digits, `_`, or `-`, with no dots.

### Encrypted migrations

```rust
migrator.add_encrypted("api.key", "sk-live-123").await?;
migrator.encrypt("api.old_key").await?;
migrator.decrypt("api.old_key").await?;
```

`add_encrypted` stores a new secret, and `encrypt` converts an existing plain value to encrypted in place. `decrypt` converts it back. Both fail on a missing or locked key, and each refuses a value that is already in the target state.

## Caching

Caching lives in `src/settings.rs`. The cache is in memory, per process, and it holds every setting as JSON.

### Cache scope and staleness

```rust
let all = settings.all().await?; // first call loads the whole table
settings.set("general.site_name", "Acme").await?; // the cache is updated
settings.clear_cache(); // next read loads the table again
```

The first `all()` call loads the whole table, and later calls read the cache. Single-key reads hit the store directly until the cache is populated, so a lone `get` does not load the table. Writes on this process update the cache, so reads on the same instance never go stale. A write lands in the cache generation before the store write, so a load that overlaps a write reloads instead of caching a snapshot that predates it.

> [!WARNING]
> The cache is process-local. A write on one app instance does not clear another instance's cache. Call `clear_cache()` (or set `SETTINGS_CACHE=false`) when settings are shared across workers.

### Cache TTL

```rust
// SETTINGS_CACHE_TTL=3600
```

`SETTINGS_CACHE_TTL` sets how long the cache lives, in seconds. `0` (the default) never expires: the cache is only refreshed by writes on this process or `clear_cache()`. An expired cache is reloaded from the table on the next read.

## Events

The events live in `src/events.rs`: `SettingsSaved`, `SettingsDeleted`, and `SettingsLoaded`.

### Listening to events

```rust
use laravel::Application;
use laravel::event::Event;
use rupirate::settings::events::SettingsSaved;

async fn log_save(event: Event<SettingsSaved>) {
    println!("setting {} was saved", event.key);
}

let _app = Application::configure()
    .with_events(|events, _| {
        events.listen(log_save);
    })
    .create();
```

`SettingsSaved` carries the key that was stored, and `SettingsDeleted` carries the key that was removed. `SettingsLoaded` carries the group that was loaded and whether the values came from the in-memory cache (`from_cache`). Forgetting a key that was not set dispatches nothing.

Events fire only inside the application: a request, a command, or `app.scope`. A `Settings` service used outside the app skips dispatching instead of panicking, so the service stays usable there. A listener that fails makes the write fail too, with the listener's error. The setting was already stored: the failure is in the reaction to it, not the write.

## Console commands

The commands live in `src/commands.rs`. They run against the same service the app uses.

```bash
laravel settings:list
laravel settings:get general.site_name
laravel settings:set general.site_name Acme        # JSON when it parses, else a string
laravel settings:set general.users 42
laravel settings:forget general.site_name
laravel settings:lock general.site_name
laravel settings:unlock general.site_name
```

`settings:list` prints every setting sorted by key as `key = value`. Encrypted values print as `key = [encrypted]`, and `settings:get` on an encrypted key reports that the setting is encrypted. `settings:set` parses the value as JSON when it parses, and stores it as a string otherwise. Locking or unlocking a key that is not set reports that it is not set.

## Stores

The stores live in `src/stores.rs`. The service picks one from the `driver` config.

### The database store

The database store keeps one row per key in the configured table, with values as JSON text. It writes with an upsert keyed on the unique `key` column, so a `set` creates the row or overwrites its value without touching the `locked` flag.

A row with an invalid key or invalid JSON fails the read that hits it, instead of silently skipping the row. A direct database edit that writes a bad row breaks reads until the row is fixed.

The table name is restricted to a safe SQL identifier (`[A-Za-z_][A-Za-z0-9_]*`, at most 64 characters). An unsafe `SETTINGS_TABLE` fails at boot instead of reaching the query or silently using another table. An unknown `driver` fails at boot too: it is `database`, `memory`, or `redis` (with the feature), nothing else. The driver value is trimmed and lower-cased first, so `Database` works.

### Your own store

You plug in your own storage by implementing `SettingsStore` and passing it to `Settings::from_store`. The service adds validation, locking checks, caching, encryption, groups, and events on top of your store.

```rust
let settings = Settings::from_store(MyStore::new());
```

### The Redis store

With the crate's `redis` feature enabled, `SETTINGS_DRIVER=redis` stores values in a Redis hash and locks in a Redis set, through a named framework Redis connection:

```toml
rupirate = { version = "0.4", features = ["settings_redis"] }
```

```console
SETTINGS_DRIVER=redis
SETTINGS_REDIS_CONNECTION=default
SETTINGS_REDIS_PREFIX=settings
```

Values live in the hash `{settings}:values` and locks in the set `{settings}:locked`; the braces are a cluster hash tag, so both keys land in one slot. The store needs an application context, because the connection comes from the app. Without the feature, `SETTINGS_DRIVER=redis` fails at boot instead of silently using another store.

### The memory store

The memory store keeps everything in a `HashMap` and is handy for tests or for apps with no database. Nothing persists across restarts. Its `Debug` output redacts the values and shows only the count, so a debug print never leaks a secret.

## Configuration

The config lives in `src/config.rs`. You override it in `src/config/` like any other section, or build a service directly with `Settings::on_table("settings")` or `Settings::in_memory()`.

| Setting | Env | Default | What it does |
|---|---|---|---|
| `table` | `SETTINGS_TABLE` | `settings` | The database table settings live in. |
| `cache` | `SETTINGS_CACHE` | `true` | Cache all settings in memory after the first read. |
| `cache_ttl` | `SETTINGS_CACHE_TTL` | `0` | How long the cache lives, in seconds. `0` never expires. |
| `driver` | `SETTINGS_DRIVER` | `database` | Where settings live: `database`, `memory`, or `redis` (with the `redis` feature). |
| `redis_connection` | `SETTINGS_REDIS_CONNECTION` | `default` | Named Redis connection for the redis driver. |
| `redis_prefix` | `SETTINGS_REDIS_PREFIX` | `settings` | Key prefix for the redis driver. |

## Limitations

- The cache is process-local. A write on one app instance does not clear another instance's cache.
- No auto-discovery of settings classes. Rust has no reflection, so you write each group struct by hand and register nothing.
- No `make:setting` code generator. You write the struct and its `SettingsGroup` impl by hand.
- Encrypted values cannot live in groups: loading a group with an encrypted field fails. Keep secrets on `set_encrypted` / `get_encrypted`.
- The shipped migrations always create a table named `settings`. A custom `SETTINGS_TABLE` needs its own migration.
- `rename` is two writes, not one transaction. `set_many` checks locks and sizes first, then writes each key on its own.
- A lock is a guard against accidental writes, not a concurrent lock.
- Non-finite floats store as JSON null, because that is what `serde_json` does with them.
- Database behavior is verified against SQLite only. The crate uses the framework query builder, so other databases should work, but they are not proven here.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-settings/LICENSE).
