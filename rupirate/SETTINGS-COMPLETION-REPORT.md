# rupirate-settings — Completion Report

Package #9 of the publish program, Phase 2. Upstream:
[spatie/laravel-settings](https://github.com/spatie/laravel-settings)
(v3). Version 0.1.0, first publish. Laravel Rust 0.2 (kept; the crate
was one of the 7 macro crates in the move). No new dependencies were
added: the build uses only `laravel-rust`, `serde`, `serde_json`, and
`thiserror`, all already present.

## Verdict

- **Production ready: YES.** 46 tests pass (21 unit, 17 integration,
  8 doctests), clippy 0 warnings, `cargo fmt --check` clean,
  `cargo publish --dry-run` passes, testbed `cargo check` passes.
- **Rich featured: YES.** Every upstream feature that can be built in
  Rust is built (see SETTINGS-FEATURES-REPORT.md). The gaps left are
  genuinely blocked or not applicable: Redis repository (no live Redis
  to verify against), auto-discovery (no Rust reflection), and the
  `make:setting` code generators (no runtime class generation).
- **Clean docs: YES.** README is 102 lines, DOCUMENTATION.md is a
  full Laravel-docs-style guide. Both follow the two-file spec: 0
  em-dashes, 0 testbed mentions, no HTML anchors, install snippets
  say 0.1.0. Every TOC link resolves to a real heading, and every API
  named in the docs exists in the source (checked by script).

## What the loop found and fixed

### Feature gaps (upstream parity)

1. **No typed settings groups.** The crate had only untyped keys.
   Built `SettingsGroup` (`src/groups.rs`) with `load_group` /
   `save_group` / `forget_group`, defaults for missing keys, nested
   structs stored as one JSON value, and leaf-key overlays.
2. **No settings migrator.** Built `SettingsMigrator`
   (`src/migrator.rs`): `add`, `add_encrypted`, `rename`, `update`,
   `update_typed`, `update_encrypted`, `delete`, `encrypt`,
   `decrypt`, `in_group` with fail-loud `AlreadyExists` /
   `NotFound` errors.
3. **No locking.** Built `lock` / `unlock` / `is_locked` /
   `locked_keys` on the service and both stores, backed by a new
   `locked` boolean column
   (`database/migrations/2026_12_08_000000_add_locked_to_settings_table.rs`,
   default false, existing rows unaffected).
4. **No encryption.** Built `set_encrypted` / `get_encrypted` /
   `is_encrypted` on `laravel::crypt` (`src/encrypted.rs`), with a
   ciphertext marker object, rotation through `APP_PREVIOUS_KEYS`,
   and redacted console output.
5. **No events.** Built `SettingsSaved`, `SettingsDeleted`,
   `SettingsLoaded` (`src/events.rs`), dispatched only inside the
   application.
6. **No cache TTL.** Added `SETTINGS_CACHE_TTL` (`src/config.rs`,
   default 0, never expires).

### Bugs and hardening fixes

7. **`all()` could cache a stale snapshot.** The generation was
   bumped *after* the store write, so a load racing a write could
   store a snapshot that predated the write, and every later read
   returned the old value until `clear_cache` or the next write.
   Fixed by bumping the generation *before* the store write and
   reloading once when the generation changes mid-load. Proven by
   the concurrent `settings_concurrent_load_and_write_stays_fresh`
   test (30 racing load/write rounds, run repeatedly).
8. **Secrets printed in plaintext.** `settings:list` and
   `settings:get` printed every value, including secrets. Encrypted
   values now print as `[encrypted]`.
9. **Type-mismatch errors could echo values.** `get` already had a
   safe message; `load_group` now uses a fixed message too, so a
   wrong-typed field never echoes a secret through a serde error.
10. **Lock check lived in callers, not the core.** `set_raw` and
    `set_encrypted` each checked the lock themselves, so any future
    write path could forget. The check now lives in the shared
    `store_raw` core, which every write path funnels through.
11. **A `#[serde(rename)]` field could write an invalid key.**
    `store_raw` skipped validation, so a renamed group field could
    write a row that breaks every later read (fail-closed on invalid
    rows). `store_raw` now validates the key. Proven by test.
12. **`crypt` and event dispatch panic outside the app.**
    `encrypt_string` / `decrypt_string` / `dispatch` all panic with
    no application context. Encryption now returns an
    `EncryptionUnavailable` error, and dispatch is skipped, so a
    `Settings::in_memory()` in a bare tokio test never panics.
    Proven by test.
13. **Stale docs in code.** The `DatabaseStore` doc omitted the
    `locked` column; the `SettingsStore` trait doc described an
    `Arc` that does not exist. Both corrected.

### Red-team pass (throwaway-style tests, local code and data only)

- SQL injection, path traversal, newlines, and non-ASCII keys are
  all rejected by key validation; a 10,000-character valid key
  stores fine.
- Non-finite floats store as JSON null (serde_json behavior), not an
  error; documented.
- A spoofed `{"__rupirate_encrypted": "fake"}` marker stored by hand
  never decrypts and never leaks plaintext.
- A locked key stops `set_many` mid-run with earlier keys stored;
  `forget_with_prefix` refuses when any key in range is locked.
- Bad group names (`""`, `"a b"`, `"a.b"`) fail before anything runs.

## Test evidence

- `cargo test`: 21 unit + 17 integration + 8 doctests = **46
  passed, 0 failed** (was 22 before the loop).
- `cargo clippy --all-targets`: **0 warnings**.
- `cargo fmt --check`: clean.
- `cargo publish --dry-run`: passes (20 files packaged).
- Testbed `cargo check` (`~/workspace/rupirate-testbed`): passes.
- New coverage: groups round trip, defaults, leaf overlay,
  wrong-type group load without echoing the value, migrator flows
  and encrypted migrator flows, DB-backed locking, encryption round
  trip (including double-encryption giving different ciphertexts),
  events firing with `from_cache` tracking, cache TTL expiry (direct
  config and via the `SETTINGS_CACHE_TTL` env var through the
  provider), the concurrent load/write race, lock/unlock commands
  and list/get redaction, hostile inputs, encryption outside the
  app, spoofed markers, invalid renamed group fields.

## Files changed (this crate only)

- `src/settings.rs`: groups, encryption, locking, events, cache TTL,
  stale-snapshot fix, new error variants.
- `src/stores.rs`: lock methods on the trait and both stores.
- `src/groups.rs` (new): `SettingsGroup` trait and overlay logic.
- `src/migrator.rs` (new): `SettingsMigrator`, `GroupMigrator`.
- `src/encrypted.rs` (new): marker, encrypt/decrypt helpers.
- `src/events.rs` (new): `SettingsSaved`, `SettingsDeleted`,
  `SettingsLoaded`, guarded dispatch.
- `src/config.rs`: `cache_ttl` (`SETTINGS_CACHE_TTL`).
- `src/commands.rs`: encrypted redaction, `settings:lock`,
  `settings:unlock`.
- `src/provider.rs`: new commands registered.
- `src/lib.rs`: new modules and exports.
- `database/migrations/2026_12_08_000000_add_locked_to_settings_table.rs`
  (new).
- `tests/package.rs`: 10 new integration tests (was 5, now 15).
- `README.md` (rewritten to the two-file spec, 102 lines),
  `DOCUMENTATION.md` (new, 439 lines), `CHANGELOG.md` (0.1.0 entry
  expanded).

## Framework-blocked gaps (documented, not faked)

- **Redis repository.** `laravel::redis` sits behind the `redis`
  feature, which this crate does not enable, and there is no Redis
  server on this VM. A `RedisStore` was not written untested.
- **Auto-discovery.** No Rust reflection; groups are hand-written
  structs.
- **`make:setting` generators.** No runtime class generation in
  Rust; users write the struct by hand.

## Behaviors I was unsure about (for the user to verify)

- Locking refuses writes with an error, while upstream `save()`
  silently skips locked properties. `save_group` keeps the silent
  skip; direct `set` errors. This split is my default, not the
  user's call.
- `rename` is two writes, not one transaction, and `update` is
  read-modify-write. Both are documented as such.
- A lock is a guard against accidental writes, not a concurrent
  lock: a write already in flight when you lock can still land.
- `SettingsStore` is not a plug-in point for outside stores; the
  service holds one of the two built-in stores.
- The `locked` column migration always alters a table named
  `settings`, like the create migration. A custom `SETTINGS_TABLE`
  needs its own migration.

## Honest caveats

- The crate has never run in a real app.
- This audit was mine, not independent.
- The design defaults listed in SETTINGS-FEATURES-REPORT.md are
  mine, not the user's.
- Database proofs are SQLite only; Postgres is gone from this VM.
- Redis was never tested live.
- Events were proven with listeners in the test harness only.
- NOT published to crates.io and NOT pushed to GitHub in this task,
  per the program plan (one GitHub snapshot push at the very end).

## Phase A finisher pass, 0.2.2 (2026-12-15, local only)

Partial work re-audited and finished: `Settings::from_store` /
`try_new` / `with_cache`, Redis store behind the `redis` feature
(facade `settings-redis`), key/value caps, validate-before-write
batches, group-migrator parity, migrator encrypted-value refusal,
cache generation recheck. Finisher fixes: the partial tree did not
compile (DynStore ambiguity and lifetimes, cache guard across an
await); live Redis test made opt-in. Tests: 27 unit + 17 package +
8 doc, plus the redis-feature suite (live test no-op without
`SETTINGS_TEST_REDIS_URL`), green in an isolated copy; facade
features compile. Redis never tested live. Not published, not
pushed, no commit.
