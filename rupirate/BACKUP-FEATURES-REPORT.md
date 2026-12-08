# rupirate-backup — features report

Loop worker report, 2026-12-08. Judged against Spatie `spatie/laravel-backup`
v10 (docs read live at spatie.be during the loop). Starting point: a minimal
crate (zip files + SQLite file copy, age-only cleanup, 3 commands, 11 tests,
no DOCUMENTATION.md, README saying "not on crates.io yet").

## Built in this loop

- **Database dumps for all four upstream drivers** (`src/database.rs`, new).
  SQLite keeps the file-copy path with session sanitizing; MySQL and
  PostgreSQL dump through `rupirate-db-dumper` (`mysqldump` / `pg_dump`,
  passwords via env vars, never argv); MongoDB dumps a single-file
  `--archive` via `mongodump`. Entry names: `database.sqlite`,
  `db-dumps/mysql-<db>.sql`, `db-dumps/postgres-<db>.sql`,
  `db-dumps/mongo-<db>.archive`. A dump that cannot be produced fails the
  backup; nothing is ever silently skipped. New dependency
  `rupirate-db-dumper 0.1` (path + crates.io version, same pattern as
  pdf -> browsershot).
- **Default cleanup strategy** (`src/cleanup.rs`, new). Full upstream
  `DefaultStrategy`: keep all 7 days, one daily 16 days, one weekly 8
  weeks, one monthly 4 months, one yearly 2 years, storage cap 5000 MB,
  newest backup never deleted. Runs once per destination, so copies of
  one backup on two destinations never thin each other out. `CleanupStrategy`
  trait + `Backup::clean_with` for custom strategies.
- **Health monitoring** (`src/monitor.rs`, new). `backup:monitor` command
  and `Backup::monitor` with four checks per destination: destination
  reachable/writable, newest-backup age (`BACKUP_MONITOR_MAX_AGE_DAYS`, 1),
  maximum storage (`BACKUP_MONITOR_MAX_STORAGE_MB`, 5000), minimum storage
  (`BACKUP_MONITOR_MIN_STORAGE_MB`, 0). Reports every failed check; fails
  the command when unhealthy.
- **Events** (`src/events.rs`, new). All seven upstream events:
  `BackupZipWasCreated`, `BackupWasSuccessful`, `BackupHasFailed`,
  `CleanupWasSuccessful`, `CleanupHasFailed`, `HealthyBackupWasFound`,
  `UnhealthyBackupWasFound`. Dispatched from the commands; a failing
  listener is logged, never allowed to fail a successful backup.
- **Notifications** (`src/notifications.rs`, new). Mail via
  `laravel::mail` and Slack incoming-webhook posts via reqwest (new dep,
  `rustls-tls` only). Failures and unhealthy backups always notify when a
  channel is configured; successes only with `BACKUP_NOTIFY_ON_SUCCESS`.
  Sending errors are logged, never returned. Slack URL must be `https://`;
  the webhook URL is redacted from `Notifier` debug output.
- **`backup:run` flags** (`src/commands.rs`). `--only-db`, `--only-files`,
  `--filename`, `--filename-suffix`, `--exclude` (repeatable),
  `--destination-path`, `--disable-notifications`. Backed by a `RunOptions`
  struct on `Backup::run_with`.
- **Multiple destinations** (`BACKUP_DESTINATION`, comma-separated). Archive
  written to the first, copied to the rest, every copy `0600` on Unix, copy
  failures reported after all destinations are tried.
- **Archive encryption** (AES-128/192/256, `default` = AES-256) with
  `BACKUP_ARCHIVE_PASSWORD` + `BACKUP_ENCRYPTION`, using the zip crate's
  built-in `aes-crypto` feature. Entry names stay readable (central
  directory); contents need the password (`zip_entry_bytes_decrypt`).
- **Verification** (`BACKUP_VERIFY`): re-opens the archive and reads every
  entry to validate checksums; works on encrypted archives.
- **Exclusions** (`BACKUP_EXCLUDE` + `--exclude`), compression level
  (`BACKUP_COMPRESSION_LEVEL`, default 9), temp dir (`BACKUP_TEMP_DIR`),
  unreadable skipping (`BACKUP_IGNORE_UNREADABLE_DIRS`), app name in
  filenames (`BACKUP_NAME`, default `backup`).
- **Docs to the two-file spec.** README 98 lines (crates.io install snippet
  for 0.1.0), DOCUMENTATION.md 490 lines with a shop running example.

## Security findings proven live (all fixed, with tests)

- **R1 — Same-second runs overwrote each other.** Two `run()` calls in one
  second returned the same path; the second truncated the first. Fixed:
  `unique_path` appends `-2`, `-3`, ... Test:
  `same_second_runs_get_distinct_archives`.
- **R2 — Cleanup thinned multi-destination copies against each other.**
  `clean()` ran one strategy over all destinations, so two copies of one
  backup counted as two same-day backups and one copy was deleted. Fixed:
  strategy runs once per destination. Test:
  `clean_keeps_copies_on_every_destination`.
- **R3 — Monitor double-counted multi-destination copies.** Totals were
  summed across destinations. Fixed: every check runs per destination.
  Test: `monitor_checks_each_destination_on_its_own`.
- **R4 — `verify` always failed on encrypted archives.** `verify_archive`
  read entries without a password. Fixed: password passed through.
  Test: `verify_works_on_an_encrypted_archive`.
- **R5 — Chrono overflow on huge retention values.** `now - Duration::days(u32::MAX)`
  panicked (`DateTime - TimeDelta overflowed`). Fixed: saturating
  `sub_days`/`sub_months` plus `saturating_mul` for MB caps. Test:
  `huge_retention_values_do_not_panic`.
- **R6 — Malformed DATABASE_URL echoed a password into the error.**
  db-dumper's "no `://`" error prints the whole URL. Fixed: backup
  rejects a URL without `://` first (SQLite bare-path form exempt) with a
  message that never repeats the URL. Test:
  `malformed_url_never_echoes_credentials`.
- **R7 — Missing SQLite file silently skipped the database.** A configured
  `DATABASE_URL` pointing at a nonexistent file produced a database-less
  backup. Fixed: fail closed. Test: `missing_sqlite_file_fails_the_backup`.
- **R8 — Destination override could back the archive into itself.**
  `skips` were built from configured destinations, not the
  `--destination-path` override. Fixed: effective destinations passed to
  `write_archive`. Test: `destination_override_inside_source_is_not_backed_up`.
- **R9 — `Notifier` Debug printed the Slack webhook URL.** Fixed: manual
  `Debug` impl redacts it.
- **R10 — Temporary dump files were world-readable under a permissive
  umask.** Sanitized SQLite copies and MySQL/Postgres/Mongo dumps now get
  `0600` (Unix), as do copies to extra destinations.

## Hypotheses tested, disproven

- Huge `BACKUP_KEEP_DAYS` panicking `clean()` via `SystemTime` underflow:
  disproven, `SystemTime` supports pre-epoch times on Linux. (The chrono
  overflow in R5 was the real variant, in the new strategy code.)

## Genuinely blocked / deliberately not built

- **Remote disks (S3 etc.).** Destinations are local directories only.
  The framework has `laravel::storage` with an `s3` feature (AWS SDK),
  but wiring a named-disk system into this crate is a larger design
  decision (disk config, credentials, feature flag) for the user, not a
  loop default. Documented in Limitations.
- **Multiple database connections in one run** (upstream `--db-name`).
  One `DATABASE_URL` only. Documented.
- **Multiple backup configurations** (upstream `--config`). The framework
  registers one config section per crate. Documented.
- **Discord notifications.** Framework exposes mail + Slack; no Discord
  channel. Documented.
- **`--timeout` / `--tries`.** PHP execution-time concepts; no Rust
  equivalent. Retries are left to the scheduler. Documented in the
  features report only (not user-facing).
- **PostgreSQL data-only table exclusion.** `rupirate-db-dumper`'s
  Postgres dumper has no `--exclude-table-data`; excluded tables are
  omitted entirely. MySQL excludes rows only; SQLite empties rows in the
  copy. Documented in code, README, and DOCUMENTATION.md.
- **MongoDB password on argv.** `mongodump` offers no env var; db-dumper
  documents this. Noted in code and docs.

## Design decisions (mine, not the user's)

- `BACKUP_KEEP_DAYS` keeps its name but now means "keep all backups for N
  days" (upstream semantics) instead of "delete everything older than N
  days"; default changed 30 -> 7 to match upstream. 0.1.0 was never
  published, so no consumer breaks.
- Failures and unhealthy backups always notify; successes only with
  `BACKUP_NOTIFY_ON_SUCCESS` (default false).
- A notification or event-listener failure never fails a backup; both are
  logged with `log::warn!`.
- `backup:monitor` fails its command (non-zero exit) when unhealthy, so
  schedulers catch a silently stopped backup run.
- Filenames are `<name>-<timestamp>.zip` with `BACKUP_NAME` defaulting to
  `backup`, so existing filenames are unchanged.
- serde_json 1.0.154 -> 1.0.157 in the workspace lock (3 new advisories,
  RUSTSEC-2026-0649/-0650/-0659; backup only constructs JSON, never parses
  untrusted input, so exposure was nil). Lock change left uncommitted;
  coordinator decides on the final push.
