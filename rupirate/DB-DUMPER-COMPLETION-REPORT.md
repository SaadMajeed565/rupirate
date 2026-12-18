# rupirate-db-dumper 0.1.0: completion report

Package: `rupirate-db-dumper`, first publish version 0.1.0. Upstream:
`spatie/db-dumper` (PHP) and its official Rust port `spatie_db_dumper`
(docs read 2026-12-08). The full gap analysis is in
`DB-DUMPER-FEATURES-REPORT.md`.

## Verdict

- Production ready: YES (evidence below).
- Rich featured: YES. Every upstream feature is built except the
  deliberate differences and the three items listed under "Not built"
  in the features report (upstream temp-credential files, MongoDB
  compressor, restore direction, timeout API).
- Clean docs: YES. README 84 lines, DOCUMENTATION.md 689 lines, both
  to the two-file spec, 0 em-dashes, 0 testbed mentions, install
  snippets say 0.1.0, all 27 TOC links verified against real heading
  slugs, no HTML anchors.

## Evidence

- Tests: 44 passed, 0 failed (25 unit, 18 integration, 1 doctest).
  Was 10 tests (5 unit, 5 integration) before this pass.
- `cargo clippy -p rupirate-db-dumper --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-db-dumper -- --check`: clean.
- `cargo publish -p rupirate-db-dumper --dry-run --allow-dirty`: passes
  (9 files packaged, 120.5 KiB, DOCUMENTATION.md included).
- `cargo doc -p rupirate-db-dumper --no-deps`: no warnings.
- Testbed (`~/workspace/rupirate-testbed`, sibling of the workspace):
  `cargo check` passes.
- `cargo check --workspace --all-targets`: passes.
- No new dependencies. The crate still depends only on `thiserror`.
  Compression shells out to the `gzip` / `bzip2` binaries like
  upstream; URL parsing is hand-rolled.

## What was built

The crate was a 440-line single file with three dumpers, no table
selection, no compression, no MongoDB, no validation, a stub README,
and no `DOCUMENTATION.md`. It is now a 2,550-line `src/lib.rs`:

- `MongoDumper` (new): `--db`, `--host`, `--port`, `--username`,
  `--password`, `--collection`, `--authenticationDatabase`, `--uri`,
  `--gzip`, `--archive` file dumps, `dump_to_directory()`.
- Table selection on MySQL, PostgreSQL and SQLite: `include_tables`
  (array or CSV), `exclude_tables` (array or CSV), and MySQL
  `exclude_tables_data` as a portable two-pass dump.
- MySQL: `include_routines()` (opt-in now), `skip_auto_increment()` /
  `do_not_skip_auto_increment()` (byte-level stripping),
  `do_not_use_column_statistics()`, `do_not_create_tables()`,
  `do_not_dump_data()`, `dont_use_single_transaction()`,
  `use_append_mode()`, `socket()`.
- PostgreSQL: `use_inserts()`, `do_not_create_tables()`
  (`--data-only`), `do_not_dump_data()` (`--schema-only`).
- SQLite: `arg()`, table selection, `set_database_url()`. Include and
  exclude run one `.dump <table>` per table with the pattern
  LIKE-escaped, because the `sqlite3` CLI runs each trailing argument
  as a separate statement and `.dump` matches with `LIKE`.
- Compressors: `Compressor` trait, `GzipCompressor`,
  `Bzip2Compressor`, `use_compressor()` on MySQL, PostgreSQL and
  SQLite. The dump is piped through the compressor binary with both
  pipes drained on threads, so neither pipe can deadlock.
- `set_database_url()` on all four dumpers, with hand-rolled
  percent-decoding, IPv6 hosts, and `Result` return like upstream.
- `set_dump_binary_path()` (directory form) on all four dumpers,
  `create()` + `set_db_name()` entry points, `binary()` alias on
  `SqliteDumper`, and `dump_command()` returning a validated
  `std::process::Command`.
- Streaming `dump_to_file()`: stdout goes straight to the file,
  parent directories are created, output goes to a temp file and is
  renamed on success, and a failed dump leaves no file and no temp
  file behind. Bytes are preserved exactly; only `dump_to_string()`
  converts lossily.
- Validation with a new `InvalidArgument` error, checked before any
  process starts: empty database names, names starting with `-`
  (a database named `--all-databases` would have dumped every
  database), control characters and NUL bytes in any field,
  `include_tables` combined with `exclude_tables`, conflicting
  MongoDB URI plus connection settings, and append mode combined
  with a compressor.

## Breaking change (unreleased crate, flagged)

`--routines` was hardcoded always-on. It is now opt-in through
`include_routines()`, matching upstream, whose default is off. This
changes dump output for anyone who relied on the old default. The
crate is at 0.1.0 and has never been published, so no version bump
was needed for the change.

## Red-team findings (all proven live, all fixed)

- R1: Database name `--all-databases` passed through as a bare
  positional arg; `mysqldump` reads it as the option and dumps every
  database. Fixed with name validation, proven by a test that
  expects `InvalidArgument` instead of a dump.
- R2: Table name `--help` in `include_tables` had the same hole.
  Fixed by the same validation.
- R3: SQLite `.dump` plus a table name as separate argv items made
  `sqlite3` try to run the table name as SQL and fail. Fixed by
  passing one `.dump <table>` argument per table, proven live.
- R4: SQLite `.dump user_data` matches `userXdata` too, because the
  argument is a `LIKE` pattern. Fixed by escaping `%`, `_` and `\`,
  proven live against both tables.
- R5: Append mode plus a compressor was rejected on the streaming
  path but not on the buffered `skip_auto_increment` path, which
  would have appended compressed bytes to a gzip file. Fixed by
  moving the check into the shared writer, proven by a test on both
  paths.
- R6: A relative SQLite path starting with `-` would be read as a
  CLI option. Fixed by prefixing `./`, proven by a test.
- R7: NUL bytes in a builder string would make `std::process::Command`
  panic at spawn time. Fixed with validation, proven by tests on the
  database name, password, extra argument and binary path.

## What was verified live, and what was not

- SQLite: real dumps against a real database file built with the
  installed `sqlite3` 3.45.1, including include/exclude table
  selection and the LIKE-escape case.
- MySQL and PostgreSQL: `mysqldump` 8.0.46 and `pg_dump` 16.16
  binaries are installed, but no server runs on this machine, so
  dumps were proven against fake binaries (shell scripts that log
  their argv and print fixed SQL). The two-pass
  `exclude_tables_data` flow, `skip_auto_increment` stripping,
  gzip/bzip2 round trips, append mode, failure cleanup, and exact
  byte preservation were all proven this way.
- MongoDB: `mongodump` is not installed here. Command lines,
  password redaction, URI conflict validation and
  `BinaryNotFound` were proven; no live MongoDB dump ran.
- The one transient failure: during this pass a single integration
  test failed once in one run and passed on every rerun (6
  consecutive full-suite runs green, single-threaded included).
  The cause was not identified; it did not reproduce.

## Design decisions (mine, not the user's)

- `--routines` is opt-in now, matching upstream. The old always-on
  behaviour is gone.
- `exclude_tables_data` uses two dump passes instead of
  `--ignore-table-data`, because the installed `mysqldump` 8.0.46
  (Oracle MySQL) rejects that flag. Two passes are not one
  consistent snapshot; the docs say so.
- Passwords for MySQL and PostgreSQL go by `MYSQL_PWD` /
  `PGPASSWORD` env vars, not upstream's temporary credential files.
  MongoDB has no env-var mechanism, so its password goes on the
  command line and is redacted only from `command_line()` and
  `Debug`; the docs carry the process-list warning.
- `command_line()` shows the first pass when a dump runs more than
  one pass. It never executes anything.
- SQLite exclude-table dumps run one `.dump <table>` per remaining
  table and omit internal `sqlite_%` tables. The unfiltered `.dump`
  path is unchanged.
- No new dependencies. Compression shells out to the `gzip` /
  `bzip2` binaries like upstream; URL parsing is hand-rolled.

## Caveats (honest)

- The crate has never run in a real app. The audit was mine, not
  independent. The design decisions above were mine, not the user's.
- Database proofs are SQLite only on this VM. MySQL and PostgreSQL
  proofs are against fake binaries; MongoDB has no live proof at
  all. Redis was never involved and never tested.
- Open questions are listed under "Behaviors to verify" in
  `DOCUMENTATION.md`: `--databases` / `--all-databases` through
  `arg()`, schema-qualified PostgreSQL table names, and
  `exclude_tables_data` combined with `do_not_dump_data`.

## Files changed (local commit only, no publish, no push)

- `rupirate-db-dumper/src/lib.rs` (rewritten, 2,551 lines)
- `rupirate-db-dumper/tests/dump.rs` (rewritten, 460 lines)
- `rupirate-db-dumper/README.md` (84 lines, two-file spec)
- `rupirate-db-dumper/DOCUMENTATION.md` (new, 689 lines)
- `rupirate-db-dumper/Cargo.toml` (description now names MongoDB;
  `DOCUMENTATION.md` added to the published include list)
- `rupirate-db-dumper/CHANGELOG.md` (0.1.0 entry describes the
  feature set)
- `DB-DUMPER-FEATURES-REPORT.md` (gap analysis, this pass)
- `DB-DUMPER-COMPLETION-REPORT.md` (this file)

## Phase A quality sweep (batch F1, 2026-12-15) — 0.2.0 prepared, not published

Split the single-file crate by concept (error, compressor, validate, url, runner, mysql, postgres, sqlite, mongo). Mongo URI passwords redacted in `Debug`/`command_line()`, URL errors no longer echo passwords, secure unique `O_EXCL` 0600 temp files with rename-on-success (failed dumps preserve existing targets, including Mongo), stderr capped, password env scrubbed from children that do not need it, `timeout()` on all dumpers with `DbDumperError::Timeout`, `dump_to_bytes()`, `ZstdCompressor`, getters, `sqlite_binary` deprecated for `binary()`, SQLite quoted `.dump` patterns (space/quote table names), missing SQLite file is an error, empty binary/port 0 rejected, docs link fixed. Facade and `rupirate-backup` sibling constraints moved to 0.2. Caveats: the Mongo password still travels on the spawned command line; MySQL/Postgres/Mongo not proven against live servers on this VM (SQLite proven live).
