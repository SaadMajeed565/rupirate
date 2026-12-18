# rupirate-activitylog — completion report

## Verdict: clean

- **Rich featured: YES.** Every upstream Spatie feature that the framework can
  express is built (see ACTIVITYLOG-FEATURES-REPORT.md). The genuinely blocked
  items (JSON columns in automatic logging, queued-listener values, non-`i64`
  ids) and the deliberately skipped ones (logger-level `use_log()`,
  `CausesActivity`, pivot logging, `logFillable`/`logUnguarded`, dot-notation
  attributes, buffering, custom action classes) are documented, not hidden.
- **Production ready: YES.** 32 tests pass, 0 failed; clippy 0 warnings;
  `cargo fmt --check` clean; `cargo publish --dry-run` passes;
  `cargo check` in the testbed passes with the updated crate.
- **Clean docs: YES.** README 88 lines (spec: 80–150), DOCUMENTATION.md 486
  lines, 24 TOC links all verified against real headings, 0 em-dashes, 0
  testbed mentions, 0 HTML anchors, install snippets say `0.1.0` in both files.

## Tests: 6 before, 32 after

- Before: 2 unit (`diff`) + 4 integration.
- After: 12 unit + 16 integration + 4 red-team + 0 failed (3 doctests ignored,
  all marked `ignore` as before).
- New coverage: aliases and single-property merge, log/event filters, find and
  delete, batches, `tap()` + custom `created_at`, limit clamping,
  `activitylog:clean --days`, runtime toggle, `ACTIVITYLOG_ENABLED=false`,
  model-event helpers (created/updated/deleted, suppression via
  `record_events`), and the end-to-end listener test (real `create!` /
  `update!` / `delete()` on a `TestPost` model produce the three entries,
  the update diff holds only the changed title).
- Red-team suite (`tests/redteam.rs`, kept permanently): SQL metacharacters in
  every string field round-trip literally (the `query!` macro binds them) and
  the table survives; a 1 MiB property stores fine; nested objects diff
  shallowly as documented; `clean_older_than(u32::MAX)` deletes nothing
  (cutoff underflow falls back to the Unix epoch); empty strings and
  tap-cleared descriptions save; a queued listener's names-only `Changes`
  panics on value reads rather than logging nulls.

## Security findings proven live

- No injection: bound parameters everywhere; proven by the red-team test with
  `x'); DROP TABLE activity_log; --` in description, log name, subject type,
  causer type, event, and batch id.
- No unbounded-read DoS: every list query clamps its limit to 1–1000 (proven:
  `all(0)` and `all(-5)` return 1 row, `all(5000)` returns all rows present).
- `clean()` runs one `DELETE ... WHERE created_at < cutoff`, never loads the
  log into memory; `created_at` is now indexed.
- No secrets are logged by construction, but the crate cannot stop an app
  logging a secret in properties or a whitelisted attribute: the docs tell the
  reader to whitelist attributes and never log passwords, tokens, or encrypted
  payloads. Properties have no size cap (upstream has none either); a 1 MiB
  property was proven to store.
- One behavior worth knowing: `with_property()` on a non-object properties
  value keeps the caller's object and drops the single key instead of
  replacing their data. Documented in code and docs.

## What changed (summary)

- `src/model_logging.rs` (new): `LogsActivity`, `LogOptions`,
  `db_value_to_json`, `log_model_created` / `log_model_updated` /
  `log_model_updated_with_maps` / `log_model_deleted`.
- `src/logger.rs`: batch API, `with_property`, aliases, `created_at`,
  `tap` + `ActivityDraft`, `in_log` / `for_event` / `find` / `delete`,
  `clean_older_than`, `ACTIVITYLOG_ENABLED` gate + runtime toggle,
  `ActivityLogger::new` now takes `enabled` (breaking change to an
  unpublished 0.1.0 constructor).
- `src/activity.rs`: `batch_uuid` field, `property()`, `PartialEq`.
- `src/config.rs`: `enabled` (`ACTIVITYLOG_ENABLED`, default true).
- `src/commands.rs`: clap struct command with `--days`; provider registers it
  explicitly (struct commands are not discovered).
- Migration: `batch_uuid` column + `event` / `batch_uuid` / `created_at` indexes.
- `Cargo.toml`: `uuid 1` (feature `v4`) added; `DOCUMENTATION.md` added to the
  include list.
- Docs: README rewritten (88 lines), DOCUMENTATION.md written (486 lines),
  CHANGELOG expanded. Install snippets say `0.1.0`. Version NOT bumped: the
  coordinator publishes at `0.1.0`.

## Design decisions (mine, not the user's)

- Manual `save()` fails with an error while logging is disabled, so a disabled
  logger never silently drops a manual entry; automatic helpers return
  `Ok(None)` instead, matching upstream's silent skip for automatic logging.
- Batches are caller-managed (`start_batch()` returns a UUID v4 string) because
  the logger keeps no request scope.
- JSON columns in automatic logging convert to `null` (framework-opaque value);
  the escape hatches are a serde override of `activity_attributes()` or
  `log_model_updated_with_maps()`.
- Decimals convert to exact strings, never floats; dates/timestamps convert to
  ISO strings; binary and vectors convert to JSON arrays.
- `log_all()` clears earlier `log_only` and `log_except` lists.
- The `#[model]` test structs in tests use `__connection: Default::default()`
  in struct literals; the end-to-end test's table is created by raw DDL inside
  the test, not by a shipped migration.

## Honest caveats

- The crate has never run in a real app. This audit was mine, not independent.
- The design defaults above are mine, not the user's.
- Database proofs are SQLite only; Postgres is gone from this VM.
- Redis is never tested live (this crate does not use Redis).
- The necessity review called activitylog the "softest necessity": the raw
  change data already exists in the framework as model `Updated` events. The
  crate's added value is the persistent, queryable audit store, the fluent
  logger, batching, cleanup, and the `LogsActivity` wiring. That is a real gap
  the framework does not cover, so it stays a necessity package, but it is the
  thinnest one in the set.

## Not done by this worker (coordinator's job)

- No publish to crates.io and no push to GitHub, per the task. The coordinator
  publishes at `0.1.0` and handles the final GitHub snapshot push.

## Local commit

- `4d0b972` — rupirate-activitylog 0.1.0: full loop (crate + both reports).
  Cargo.lock left uncommitted (pre-existing dirty state, not this crate's).
- Follow-up commit (this SHA record): see `git log`.

## Phase A quality sweep addendum (2026-12-15)

State found: previous worker had bumped to 0.3.0 and added concept
classes (`ActivityQuery`, `ActivityCleaner`, `ActivityBatch`,
`ModelEventLogger`, `ActivityLoggerBuilder`) but left the flat API
merely "supported", docs with a doubled
`rupirate/rupirate-activitylog` URL segment, a `tests/dx.rs` that did
not compile (missing `MakesConsoleRequests` import), and no
verification.

Finished: 13 flat methods are `#[deprecated(since = "0.3.0")]` with
warnings naming the concept-class replacement. Hostile pass added:
log-injection validation (control characters rejected in log names,
subject/causer types, events, batch ids, and property keys at every
depth; descriptions allow only tab/newline/carriage-return;
property nesting capped at 32; an empty log name still stores as
before); sensitive-named attributes redacted by default in
automatic model logging, with `LogOptions::redact([...])` and
`allow_sensitive_values()`. Fixed `older_than(0)` /
`activitylog:clean --days 0 --force` not deleting same-second
entries. Docs rewritten concept-class-first, facade-first, with
single-segment absolute URLs.

Verified in the workspace (warm shared target, offline):
lib 13, dx 5, package 16, redteam 4, doctests 0 passed (3 ignored);
clippy --all-targets clean; cargo fmt clean; facade
`cargo check -p rupirate --features activitylog,medialibrary`
clean. Facade constraint `rupirate-activitylog = "0.3"` was already
present; not edited by this worker.

Caveats unchanged: JSON columns read as null in automatic logging,
queued Updated listeners hold column names only, non-i64
subject/causer ids unsupported, manual entries store exactly the
properties passed, SQLite-only DB proof, never run in a real app,
own audit not independent. Nothing published, pushed, or committed.

`cargo publish --dry-run --allow-dirty` passes from an isolated
copy of the crate (workspace resolution is currently broken by
another worker's facade excel constraint, unrelated to this crate).
