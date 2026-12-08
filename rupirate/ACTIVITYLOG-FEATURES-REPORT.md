# rupirate-activitylog — features report

Upstream: Spatie `spatie/laravel-activitylog` v4/v5 (docs verified live 2026-12-08
against spatie.be and the v5 usage guides). The crate was re-read line by line
twice; the starting point was the 2026-12-02 build (6 tests) plus the
laravel-rust 0.2 move.

## What the crate had (starting point)

- Fluent manual logging: `log()` / `performed_on()` / `caused_by()` /
  `with_properties()` / `with_changes()` / `event()` / `save()`.
- `diff()` in Spatie's `{"attributes", "old"}` shape.
- Queries: `all()`, `activities_for()`, `activities_by()`.
- `activitylog:clean` with configured retention, `clean()` service method.
- Config: `ACTIVITYLOG_DEFAULT_LOG`, `ACTIVITYLOG_RETENTION_DAYS`.
- Migration for the `activity_log` table with subject/causer/log_name indexes.

## Gaps found and built

1. **Batch UUIDs.** No `batch_uuid` column, no grouping API. Built: nullable
   `batch_uuid` column + index, `ActivityLogger::start_batch()` (UUID v4),
   `LogEntry::in_batch()`, `activities_in_batch()`, `batch_uuid` on `Activity`.
   Upstream batches are request-scoped; this logger keeps no request scope, so
   the batch id is caller-managed and the docs say so.
2. **Single-property writes.** No `withProperty()`. Built: `LogEntry::with_property()`
   merges one key into the properties built so far, plus `Activity::property(key)`
   (upstream `getExtraProperty`). A non-object set by `with_properties()` is kept
   and the single key dropped rather than silently replacing the caller's data.
3. **Aliases.** Built: `on()` / `by()` and `caused_by_anonymous()` / `by_anonymous()`.
4. **Custom created date.** Built: `LogEntry::created_at()` (upstream `createdAt()`);
   `updated_at` stays now.
5. **Tap.** Built: `LogEntry::tap()` with a public `ActivityDraft` carrying every
   field including `created_at` (found in the second re-read: the first draft of
   `tap()` could not touch `created_at`).
6. **Query API.** Built: `in_log()`, `for_event()`, `find(id)`, `delete(id)`.
   `Activity` also gained `PartialEq`.
7. **Automatic model-event logging (the headline upstream feature, entirely
   absent).** Built: `LogsActivity` trait + `LogOptions` + `log_model_created` /
   `log_model_updated` / `log_model_deleted` / `log_model_updated_with_maps`
   (`src/model_logging.rs`). The trait defaults suit a plain `#[model]` struct:
   subject type from `Model::META.morph`, attributes from `Model::META.columns`
   (relation fields are never columns, so they are never logged), options from
   `LogOptions::defaults()`. `LogOptions` covers `log_only` (+ `"*"`),
   `log_all`, `log_except`, `log_only_dirty`, `dont_log_if_attributes_changed_only`,
   `dont_submit_empty_logs`, `use_log_name`, `record_events`,
   `do_not_record_events`, `set_description_for_event`. End-to-end proven live
   in `tests/package.rs`: a `TestPost` model, three listeners registered with
   `with_events`, real `create!` / `update!` / `delete()` calls produce created /
   updated (diff holds only the changed title) / deleted entries.
8. **Cleanup override.** Built: `activitylog:clean --days N` (clap struct command;
   registered explicitly with `app.commands().add()` because struct commands are
   not discovered) and `clean_older_than(days)`.
9. **Master switch.** Built: `ACTIVITYLOG_ENABLED` config (default true) plus a
   runtime `set_logging_enabled()` / `logging_enabled()` toggle on the logger.
   Manual saves fail while off; automatic logging skips silently (`Ok(None)`),
   matching upstream's `disableLogging()` semantics for the automatic path.
10. **Migration gaps.** Added the `batch_uuid` column and indexes on `event`,
    `batch_uuid`, and `created_at` (cleanup deletes by `created_at`; the old
    migration had no index for it). The crate is unpublished, so the original
    migration file was edited in place.
11. **Docs.** README rewritten to the two-file spec (88 lines, crates.io install
    snippet `0.1.0`); `DOCUMENTATION.md` written from scratch (486 lines,
    24 TOC links, all verified to match real headings); `DOCUMENTATION.md`
    added to the Cargo.toml include list (it was missing); CHANGELOG expanded.

## New dependency

- `uuid 1` with feature `v4`, for batch ids. Same version and feature set as
  `rupirate-medialibrary` already uses. No other new dependency.

## Deliberately not built

- **Logger-level `use_log()`.** Upstream lets one logger instance switch its
  default log. This logger is a shared singleton, so a mutable default would
  race between requests. Name the log per entry (`in_log()`) or per model
  (`LogOptions::use_log_name()`). Documented in Limitations.
- **`CausesActivity` trait.** Upstream's trait gives a causer model an `actions`
  relationship. The query side already exists (`activities_by()`); a Rust trait
  would add no behavior beyond it.
- **Pivot-model logging, `logFillable` / `logUnguarded`.** Laravel Rust has no
  `$fillable` / `$guarded` mass-assignment lists, so there is nothing for these
  options to read. `log_only` with explicit names is the equivalent.
- **Dot-notation related attributes (`user.name`) and JSON sub-keys
  (`preferences->hero_url`).** The framework's `Changes` carries column values
  only, not loaded relations. Out of scope; documented.
- **Activity buffering (Octane/queue batching).** No Octane equivalent in
  Laravel Rust; each save is one insert plus one re-select.
- **Custom action classes (`LogActivityAction`, `CleanActivityLogAction`).**
  Upstream's extension points for overriding save/clean behavior. The Rust
  equivalents are the public `save()` / `clean_older_than()` methods and the
  `tap()` callback; no class-override mechanism was added.

## Genuinely blocked

- **JSON columns in automatic logging read as `null`.** The framework's
  `db::Value::Json` wraps `EncodedJson`, whose payload field is `pub(crate)` to
  the database crate, so no consumer can read a JSON column's content out of a
  `Changes` entry. Verified by reading
  `laravel-rust-database-0.2.0/src/db/neutral/value.rs`. Escape hatches shipped:
  override `LogsActivity::activity_attributes()` with a serde-based map, or call
  `log_model_updated_with_maps()` with hand-built maps. Documented in code,
  README, and DOCUMENTATION.md. (Manual logging via `with_changes()` with serde
  maps is unaffected.)
- **Queued `Updated` listeners hold only column names.** The framework stores a
  queued `Updated` event's changes as names, and `Changes::iter()` panics on
  value reads there. `log_model_updated` documents the panic and the red-team
  test proves it panics rather than silently logging nulls.
- **Non-`i64` subject/causer ids.** The table stores both ids as big integers,
  matching upstream's default morph ids; models with UUID keys cannot be
  automatic subjects.
