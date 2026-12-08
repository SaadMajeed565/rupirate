# rupirate-settings — Features Report

Upstream: [spatie/laravel-settings](https://github.com/spatie/laravel-settings)
(v3, as documented on its README and docs). The crate ports it to Rust
on laravel-rust 0.2. This report lists every upstream feature, whether
it was built, and what was deliberately left out and why.

## Built

| Upstream feature | Rust form | Where |
|---|---|---|
| Settings classes with typed properties and `group()` | `SettingsGroup` trait (`Serialize` + `DeserializeOwned` + `Default` + `group()`), `Settings::load_group` / `save_group` / `forget_group` | `src/groups.rs`, `src/settings.rs` |
| Defaults for missing properties | Missing keys fall back to the struct's `Default` values | `src/groups.rs` (`group_object`) |
| Nested properties / DTO values | Nested structs stored as one JSON value under the field key; single leaf keys (`group.mail.host`) overlay into nested fields on load | `src/groups.rs` (`set_path`) |
| `save()` persists the class | `save_group` writes every top-level field under `group.field` | `src/settings.rs` |
| `toArray()` / `toJson()` | `all()` returns key to JSON value; group structs serialize with serde | `src/settings.rs` |
| Settings migrations (`add`, `rename`, `update`, `delete`, `inGroup`) | `SettingsMigrator` with `add`, `rename`, `update`, `update_typed`, `delete`, `in_group` returning `GroupMigrator` | `src/migrator.rs` |
| `add` fails when the setting exists | `AlreadyExists` error; `rename`/`update`/`delete` fail with `NotFound` when missing | `src/migrator.rs` |
| Locking properties (`lock()`, `getLockedProperties()`) | `lock` / `unlock` / `is_locked` / `locked_keys` on `Settings`; `locked` boolean column via a second migration; writes, deletes, and migrator operations refuse locked keys; group saves skip locked fields | `src/settings.rs`, `src/stores.rs`, `database/migrations/2026_12_08_000000_add_locked_to_settings_table.rs` |
| Encrypting properties (`encrypted()`, `#[ShouldBeEncrypted]`) | `set_encrypted` / `get_encrypted` / `is_encrypted` with `laravel::crypt` (app key, `APP_PREVIOUS_KEYS` rotation); ciphertext marker object `{"__rupirate_encrypted": "..."}`; migrator `add_encrypted`, `update_encrypted`, `encrypt`, `decrypt` | `src/encrypted.rs`, `src/settings.rs`, `src/migrator.rs` |
| Database repository | `DatabaseStore`, one row per key, values as JSON text, upsert on the unique `key` column | `src/stores.rs` |
| Settings caching (enabled, TTL, prefix) | Process-local in-memory cache, kept fresh by writes, `SETTINGS_CACHE_TTL` expiry, `clear_cache()`; no prefix (single service per app) | `src/settings.rs`, `src/config.rs` |
| Events (`SettingsLoaded`, `SettingsSaved`) | `SettingsSaved`, `SettingsDeleted` (ours, no upstream equivalent), `SettingsLoaded` with `from_cache`; dispatched only inside the app, skipped outside it | `src/events.rs` |
| Custom casts (`SettingsCast`, global casts, DateTime casts) | Serde is the cast mechanism: any `Serialize` / `DeserializeOwned` type round-trips, including chrono types with their serde feature. No separate cast trait was added. | (none needed) |
| Console commands (`settings:*`) | `settings:list`, `settings:get`, `settings:set`, `settings:forget`, plus `settings:lock` and `settings:unlock` (ours). Encrypted values print as `[encrypted]`. | `src/commands.rs` |
| Multiple repositories, per-class `repository()` | Not built as such: the service has one store from config. The `SettingsStore` trait is the seam between the two built-in stores. Documented in Limitations. | `src/stores.rs` |

## Deliberately not built

- **Redis repository.** The framework ships `laravel::redis` behind the
  `redis` Cargo feature, which this crate does not enable, and there is
  no Redis server on this VM to verify a store against. Shipping an
  untested Redis store would violate the verify-by-running rule. If a
  live Redis becomes available, enable the feature and add a
  `RedisStore` behind `SettingsStore`.
- **Auto-discovery of settings classes.** Upstream scans the app for
  settings classes with PHP reflection. Rust has no reflection, so
  groups are structs you write by hand. Nothing to discover.
- **`make:setting` / `make:settings-migration` code generators.**
  Upstream generates PHP class and migration files. Rust has no
  runtime class generation; you write the struct and its
  `SettingsGroup` impl by hand, and migrations are plain code using
  `settings.migrator()`.
- **Custom encoder/decoder.** Upstream lets you swap JSON encoding.
  This crate always stores JSON; a custom encoding has no Rust
  use case that serde does not already cover.
- **Per-repository cache stores.** Upstream can cache through a
  Laravel cache store with a prefix. This crate's cache is
  process-local memory; a shared cache store would need the
  framework cache or Redis, which is the Redis gap above.

## Design decisions (mine, not the user's)

- A locked key makes `set` / `set_many` / `set_encrypted` / `set_raw` /
  `forget` fail with a `Locked` error, instead of upstream's silent
  skip on `save()`. `save_group` keeps the silent skip for locked
  fields, matching upstream `save()` semantics.
- `forget_with_prefix` fails before deleting anything when a key
  under the prefix is locked, instead of deleting the unlocked ones.
- Encrypted values use a marker object `{"__rupirate_encrypted":
  "..."}`. A plain object with exactly that one key is treated as
  encrypted; that shape is reserved.
- Group fields cannot be encrypted: `load_group` fails on an encrypted
  field. Secrets stay on `set_encrypted` / `get_encrypted`.
- Events dispatch only inside the application. Outside it (a plain
  `Settings::in_memory()` in a bare test) they are skipped, so the
  service never panics. A failing listener fails the write with the
  listener's error; the setting was already stored.
- `rename` is two writes, not one transaction. `set_many` and
  `update` are read-modify-write, not atomic.
- Unknown `SETTINGS_DRIVER` falls back to `database`; an unsafe
  `SETTINGS_TABLE` falls back to `settings`. Both fallbacks are
  silent; they are documented, not warned about, because the service
  has no logging dependency.
- Non-finite floats store as JSON null, because that is what
  `serde_json` does with them.
- The `SettingsStore` trait is not a plug-in point for outside
  stores: the service holds one of the two built-in stores in a
  private enum.
