# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-activitylog` will be documented in this file.

## 0.3.0 — 2026-12-15

- Concept classes: `ActivityLogger` is now the entry point, not
  the whole API. Querying is `ActivityQuery` (`logger.query()`,
  with subject, causer, anonymous-causer, log, event, and batch
  filters that combine, plus `count`, `first`, paging, and
  oldest-first), retention cleanup is `ActivityCleaner`
  (`logger.cleaner()`), grouping is `ActivityBatch`
  (`logger.batch()` / `logger.batch_with_id(...)`), automatic
  model-event logging is `ModelEventLogger`
  (`logger.model_events()`), and configuration is
  `ActivityLoggerBuilder` (`ActivityLogger::builder()`, plus
  `ActivityLogger::from_config(...)`). The flat list, clean, and
  `log_model_*` methods remain as deprecated shims (below).
- Hardening: entries are validated on save, after `tap()`. Log
  names, subject and causer types, events, batch ids, and
  property keys are capped at 255 characters (their string
  columns), descriptions at 10000 characters, and properties at
  4 MiB of serialized JSON. A subject or causer must be a type/id
  pair or neither, never half a pair. Binary and vector column
  values over 8192 elements are recorded by size instead of
  expanding into the audit row. `activitylog:clean` refuses a
  retention of 0 days, which deletes the whole log, unless
  `--force` is given.

- Deprecated: the flat list, clean, batch, and `log_model_*`
  methods on `ActivityLogger` are `#[deprecated]` since 0.3.0;
  each warning names its concept-class replacement. They still
  work in 0.3.0 and are slated for removal in the next major
  bump. This is the breaking-change surface of this release,
  together with the validation below: entries that previously
  stored with control characters in names, events, batch ids, or
  property keys, with a description containing escape sequences,
  or with properties nested deeper than 32 levels now reject on
  save. An empty log name still stores and reads back as before.
- Log injection: control characters (newlines and escape
  sequences above all) never store in log names, subject and
  causer types, events, batch ids, or property keys at any
  depth, and descriptions allow only tab, newline, and carriage
  return among control characters. Property nesting caps at 32
  levels and every key at 255 characters.
- Secret capture: automatic model logging now redacts
  sensitive-named attributes (`password`, `secret`, `token`,
  `api_key`, and similar) by default, storing `[redacted]`
  instead of the value. `LogOptions::redact([...])` redacts
  additional attributes; `allow_sensitive_values()` opts out.
  Manual entries still store exactly the properties passed.
- Fixed: `cleaner().older_than(0)` (and
  `activitylog:clean --days 0 --force`) now actually deletes
  entries created in the same second as the cleanup, as
  promised; previously they survived.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API); `AnyTransaction` is now `Transaction`.

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::activitylog::`); direct-install import paths are noted after Installation.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release.
- Fluent manual logging (subject, causer, properties, event, log name, batch UUID, custom `created_at`, `tap()`), change diffs in Spatie's `{"attributes", "old"}` shape, and a query API by subject, causer, log name, event, batch, and id.
- Automatic model-event logging: `LogsActivity` trait and `LogOptions` (log only/except/dirty, suppression, per-event control, custom descriptions) wired through the framework's `Created`/`Updated`/`Deleted` listeners.
- `batch_uuid` column with indexes on subject, causer, log name, event, batch, and `created_at`; `activitylog:clean` with a `--days` override; `ACTIVITYLOG_ENABLED` master switch.
