# Changelog

All notable changes to `rupirate-activitylog` will be documented in this file.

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
