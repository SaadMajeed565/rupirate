# Changelog

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- **Breaking:** database URLs with a query string or fragment are refused instead of silently ignoring connection options such as `sslmode=require`.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## [0.2.0] - 2026-12-15

- Security: a MongoDB connection URI password no longer leaks through `Debug` or `command_line()` (both redact it), and database-URL parse errors no longer echo the URL with its password.
- Security: dump files are written to a uniquely named `O_EXCL` temporary file with owner-only permissions (0600 on Unix) and renamed on success; a pre-planted symlink cannot redirect a dump, concurrent dumps to the same path no longer collide, and a failed MongoDB dump no longer deletes a pre-existing file at the target. Inherited `MYSQL_PWD`/`PGPASSWORD` are scrubbed from child processes that do not need them, including compressors. Captured tool stderr is capped at 64 KiB. Spawning retries briefly on `ExecutableFileBusy` (ETXTBSY), and the append-mode-plus-compressor combination is rejected before the dump tool runs.
- Fixed: SQLite table names with spaces or quotes now dump (the `.dump` pattern is quoted; before, such a table silently dumped nothing); a missing SQLite database file is an error instead of a successful empty dump that creates the file; table names read from a hostile database file are rejected when they contain control characters; `skip_auto_increment` file dumps create parent directories like every other path; empty binary names and port 0 are rejected.
- Added: `timeout()` on every dumper (kills a hung tool, new `DbDumperError::Timeout`), `dump_to_bytes()` on the `Dumper` trait with exact-byte overrides, `ZstdCompressor`, and `database()` / `database_path()` getters.
- Breaking: `DbDumperError` is now `#[non_exhaustive]`; `SqliteDumper::sqlite_binary` is deprecated in favour of `binary()`. The single-file crate is split by concept (`mysql`, `postgres`, `sqlite`, `mongo`, `runner`, `url`, `validate`, `compressor`, `error`); the public API is unchanged apart from the items above.
- Docs: README documentation links fixed (they pointed at a non-existent `rupirate/rupirate-db-dumper/` path).

## [0.1.5] - 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

All notable changes to `rupirate-db-dumper` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::db_dumper::`); direct-install import paths are noted after Installation.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-02

- Initial release: MySQL, PostgreSQL, SQLite and MongoDB dumpers with
  table selection, compression, database URLs, streaming file dumps,
  and full documentation.
