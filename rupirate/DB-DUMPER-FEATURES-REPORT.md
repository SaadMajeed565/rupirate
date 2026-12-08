# rupirate-db-dumper 0.1.0: features report

Package: `rupirate-db-dumper`, first publish version 0.1.0.
Upstream: `spatie/db-dumper` (PHP) and its official Rust port
`spatie_db_dumper` (docs at <https://spatie.be/docs/db-dumper-rust/v1/usage>,
read 2026-12-08). The crate is a framework-agnostic plain Rust library:
no Laravel Rust dependency, no service provider, no config, no migrations.

## Starting point

The crate was a 440-line single file with three dumpers
(`MysqlDumper`, `PostgresDumper`, `SqliteDumper`), 10 tests, a stub README,
and no `DOCUMENTATION.md`. What it already did right: passwords passed via
`MYSQL_PWD` / `PGPASSWORD` env vars (never on the command line), manual
`Debug` impls that redact passwords, args passed as separate argv items
(no shell), and a `BinaryNotFound` error for missing tools.

## Gaps found against upstream (all built unless noted)

| # | Upstream feature | State before | Built now |
|---|---|---|---|
| 1 | MongoDB dumper (`mongodump`) | Missing entirely | `MongoDumper`: `--db`, `--host`, `--port`, `--username`, `--password`, `--collection`, `--authenticationDatabase`, `--uri`, `--gzip`, `--archive` for file dumps, `--out` directory dumps via `dump_to_directory` |
| 2 | `include_tables` / `exclude_tables` | Missing on all drivers | MySQL (positional tables / `--ignore-table`), PostgreSQL (`--table` / `--exclude-table`), SQLite (`.dump <tables>` / per-table dumps) |
| 3 | `exclude_tables_data` (MySQL/MariaDB) | Missing | Two-pass dump: schema pass (`--no-data`) then data pass (`--no-create-info` + `--ignore-table` for data-excluded tables). Portable across Oracle MySQL and MariaDB; upstream Go notes Oracle MySQL has no `--ignore-table-data` flag, so the single-flag form was deliberately not used |
| 4 | `skip_auto_increment` / `do_not_skip_auto_increment` (MySQL) | Missing | Byte-level post-processing that strips ` AUTO_INCREMENT=<digits>` from the dump; works on raw bytes so non-UTF8 dump content is not corrupted |
| 5 | `do_not_use_column_statistics` (MySQL) | Missing | `--column-statistics=0` |
| 6 | `include_routines` (MySQL) | Worse than missing: `--routines` was hardcoded always-on, diverging from upstream default off | Opt-in `include_routines()`; default dump has no `--routines`. Behaviour change in an unreleased 0.1.0 crate, flagged in the completion report |
| 7 | `do_not_create_tables` | Missing | MySQL `--no-create-info`, PostgreSQL `--data-only` |
| 8 | `do_not_dump_data` | Missing | MySQL `--no-data`, PostgreSQL `--schema-only` |
| 9 | `use_append_mode` (MySQL) | Missing | `dump_to_file` appends instead of truncating; refused together with a compressor (appending compressed bytes to a gzip file is not a valid dump) |
| 10 | Compressors (`GzipCompressor`, `Bzip2Compressor`, custom `Compressor` trait) | Missing | `Compressor` trait (`program`, `args`, `extension`), `GzipCompressor`, `Bzip2Compressor`, `use_compressor()` on MySQL/PostgreSQL/SQLite. The dump is piped through the compressor binary; the extension is not added automatically, matching upstream |
| 11 | `set_database_url` | Missing | `mysql://`, `mariadb://`, `postgres://`, `postgresql://`, `sqlite:` / `sqlite3:` URLs, plus `mongodb://` / `mongodb+srv://` on `MongoDumper`. Hand-rolled percent-decoding, no new dependency. Returns `Result` like upstream |
| 12 | `set_dump_binary_path` (directory form) | Only `binary()` (full path form) existed, and `SqliteDumper` used a differently named `sqlite_binary()` | `set_dump_binary_path(dir)` on all four dumpers; `binary()` added as an alias on `SqliteDumper`; `sqlite_binary()` kept |
| 13 | `set_socket` (MySQL) | Missing | `socket()` adds `--socket=` |
| 14 | `use_inserts` (PostgreSQL) | Missing | `use_inserts()` adds `--inserts` |
| 15 | `get_dump_command()` (inspect a validated command without running it) | Only `command_line()` (unvalidated strings) | `dump_command()` on all four dumpers returns a validated `std::process::Command` with the password env var set. `command_line()` kept for compatibility |
| 16 | `create()` + `set_db_name()` entry point | Only `new(database)` | `create()` and `set_db_name()` added on all four dumpers |
| 17 | Extra options on SQLite | `SqliteDumper` had no `arg()` method | `arg()` added; extra args go before the database path, as the `sqlite3` CLI requires |
| 18 | Streaming file dumps | `dump_to_file` loaded the whole dump into memory as a lossy `String`, then wrote it | `dump_to_file` streams dump stdout straight to the file (through the compressor when set), preserving bytes exactly; only the `skip_auto_increment` path buffers |
| 19 | Output file safety | Partial file left behind on failure; no parent directory creation | `dump_to_file` creates parent directories, writes to a temp file in the same directory and renames on success, and removes the temp file on failure, so a failed dump leaves no file |
| 20 | Input validation | None: a database name of `--all-databases` was passed through as a bare positional arg, and `mysqldump` parses it as the option, dumping every database | `InvalidArgument` errors for empty database names, names starting with `-`, names with control characters, NUL bytes in any string field, `include_tables` combined with `exclude_tables`, and conflicting MongoDB `--uri` plus connection options. Validation runs before any process is spawned |
| 21 | Single-transaction toggle (MySQL) | `--single-transaction` hardcoded | `dont_use_single_transaction()`; default stays on |

## Deliberate differences from upstream (not gaps)

- Credential files: upstream Rust `get_dump_command()` prepares temporary
  credential files. This crate passes passwords via `MYSQL_PWD` /
  `PGPASSWORD` env vars instead, which needs no temp files and no cleanup.
  MongoDB has no env-var password mechanism in `mongodump`, so its
  password is passed as `--password=` and is redacted from `command_line()`
  and `Debug`; see Limitations in the docs.
- `use_compressor` is not offered on `MongoDumper`: `mongodump` already
  compresses archives natively with `--gzip`, exposed as `gzip()`.
- `dump_to_string()` on `MongoDumper` returns the BSON archive lossily
  converted to text. A BSON archive is binary; the method exists only
  because the `Dumper` trait requires it. Use `dump_to_file()`.

## Not built

- No timeout or deadline API. The upstream Rust docs mention deadlines in
  a linked safety page, but the usage docs expose no timeout method, so
  there was nothing concrete to port. Open question for the user, listed
  in the completion report.
- No restore/import direction. Upstream is dump-only; restore is out of
  scope for this crate.
- No `no_owner()` / `no_privileges()` helpers for PostgreSQL. They are
  one-line `arg("--no-owner")` calls and the docs show that form.

## Design decisions (mine, not the user's)

- `--routines` is opt-in now, matching upstream. The old always-on
  behaviour is gone.
- `exclude_tables_data` uses two dump passes instead of
  `--ignore-table-data`, because the installed `mysqldump` 8.0.46
  (Oracle MySQL) rejects that flag. Two passes are not one consistent
  snapshot; the docs say so.
- `command_line()` shows the first pass when a dump runs more than one
  pass. It never executes anything.
- SQLite exclude-table dumps run one `sqlite3 .dump <table>` per
  remaining table and omit internal `sqlite_%` tables. The unfiltered
  `.dump` path is unchanged.
- No new dependencies. Compression shells out to the `gzip` / `bzip2`
  binaries like upstream; URL parsing is hand-rolled.
