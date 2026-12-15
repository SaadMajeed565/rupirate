# Changelog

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
