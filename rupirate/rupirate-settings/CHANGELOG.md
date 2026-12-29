# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.3.0 — 2026-12-15

- Breaking (pre-ship semver pass, hence 0.3.0 not 0.2.2): `SettingsConfig` gained fields, `SettingsError` gained `InvalidConfiguration`, and the `encrypted` marker helpers are no longer public.
- Added `Settings::from_store` so a custom `SettingsStore` implementation can actually plug in, and `MAX_VALUE_BYTES`.
- Hardening: an unknown `SETTINGS_DRIVER` and an unsafe `SETTINGS_TABLE` fail at boot instead of silently using another store or table; keys are capped at 255 bytes and values at 1 MiB of JSON; `set_many` validates every key before writing; group names are validated on load/save/forget and a group default that does not serialize to an object is an error, not a panic; `locked_keys` is sorted; lock/unlock report key existence consistently across stores; cached single-key reads no longer clone the whole table; added a Redis store behind the `redis` feature (`SETTINGS_DRIVER=redis`), `Settings::try_new` and `Settings::with_cache`, and group-migrator parity (`update_typed` / `update_encrypted` / `decrypt`); `set_many` and `save_group` check locks, keys, and sizes before writing anything; the migrator's plain `update` refuses encrypted values; store-level writes validate keys and sizes, and oversized stored rows are refused on read; the doubled `rupirate/` segment in the documentation URLs is fixed; the cache load rechecks its generation under the write lock so a concurrent write cannot be overwritten by a stale snapshot; value-size checks count serialized bytes without copying the value; invalid-key errors echo at most 64 characters; store-level `get`/`forget`/`lock`/`unlock`/`is_locked` validate keys like writes do; the migrator's `update_typed` refuses encrypted values; the driver name is trimmed and lower-cased; the facade gained a `settings-redis` feature forwarding to this crate's `redis` feature. Note: `SettingsConfig` gained `redis_connection` and `redis_prefix` fields (add `..Default::default()` to struct literals), `SettingsError` gained `InvalidConfiguration`, and the `encrypted` module's marker helpers are no longer public.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API, `AnyTransaction` renamed to `Transaction`.

## 0.1.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::settings::`); the import-path note now says direct installs use `rupirate_settings::`.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README. The direct install snippets now say 0.1.2.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release.
- Typed key-value settings (`get` / `get_or` / `set` / `set_many` /
  `set_raw` / `has` / `forget` / `forget_with_prefix` / `all` /
  `all_with_prefix`) over any serializable type, stored as JSON.
- Typed settings groups (`SettingsGroup` trait with `load_group` /
  `save_group` / `forget_group`): one struct per area, defaults for
  missing keys, nested structs, leaf-key overlays.
- Encrypted settings (`set_encrypted` / `get_encrypted` /
  `is_encrypted`) with the app key, key rotation via
  `APP_PREVIOUS_KEYS`, ciphertext marker storage, redacted console
  output.
- Locking (`lock` / `unlock` / `is_locked` / `locked_keys`) backed by
  a `locked` column; writes, deletes, and migrator operations refuse
  locked keys, group saves skip them.
- Settings migrator (`add` / `add_encrypted` / `rename` / `update` /
  `update_typed` / `update_encrypted` / `delete` / `encrypt` /
  `decrypt` / `in_group`) with fail-loud already-exists and
  not-found errors.
- Events (`SettingsSaved` / `SettingsDeleted` / `SettingsLoaded`)
  dispatched inside the application, skipped outside it.
- In-memory cache, kept fresh by writes, with a `SETTINGS_CACHE_TTL`
  expiry and `clear_cache`; a write racing a load can no longer leave
  a stale snapshot cached.
- Database-backed store with shipped `settings` migrations, plus an
  in-memory store (`SETTINGS_DRIVER=memory`).
- Dotted-path key validation; type-mismatch and group-load errors
  never echo the stored value.
- Console commands: `settings:list`, `settings:get`, `settings:set`,
  `settings:forget`, `settings:lock`, `settings:unlock`.
