# rupirate-db-dumper

[![crates.io](https://img.shields.io/crates/v/rupirate-db-dumper.svg)](https://crates.io/crates/rupirate-db-dumper)
[![downloads](https://img.shields.io/crates/d/rupirate-db-dumper.svg)](https://crates.io/crates/rupirate-db-dumper)
[![license](https://img.shields.io/crates/l/rupirate-db-dumper.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-db-dumper/LICENSE)
[![docs.rs](https://docs.rs/rupirate-db-dumper/badge.svg)](https://docs.rs/rupirate-db-dumper)

Dump MySQL, PostgreSQL, SQLite, and MongoDB databases through their native CLI tools. You build a dumper for one database, set the connection on its builder, and write the dump to a file, or get it back as bytes or a string. The crate never opens a database connection itself: it builds the tool command line, runs it, and hands you the output. You use it for nightly backups, for dumps before a migration, or for moving a database between machines.

## Features

- MySQL and MariaDB dumps with `mysqldump`, PostgreSQL with `pg_dump`, SQLite with `sqlite3`, MongoDB with `mongodump`.
- Table selection: dump only some tables, exclude some tables, or dump the structure of some tables without their data.
- Compression with the `gzip`, `bzip2`, and `zstd` binaries, or your own compressor.
- A per-pass `timeout()` that kills a hung dump tool, and `dump_to_bytes()` for exact binary dumps.
- Passwords passed by environment variable for MySQL and PostgreSQL, never on the command line.
- Database URLs: `mysql://`, `postgres://`, `sqlite:`, and `mongodb://`.
- Streaming file dumps: the dump goes to a uniquely named temporary file with owner-only permissions and is renamed on success, so a failed dump leaves no file behind and never destroys the previous dump.
- Command inspection: build the validated dump command without running it.

| Database | Dumper | Tool |
|---|---|---|
| MySQL / MariaDB | `MysqlDumper` | `mysqldump` |
| PostgreSQL | `PostgresDumper` | `pg_dump` |
| SQLite | `SqliteDumper` | `sqlite3` |
| MongoDB | `MongoDumper` | `mongodump` |

All four implement the `Dumper` trait: `command_line()`, `dump_to_string()`, `dump_to_bytes()`, and `dump_to_file()`. `MongoDumper` also has `dump_to_directory()`, which writes the native `mongodump` directory layout instead of a single archive file.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["db_dumper"] }
```

```bash
# Or with cargo:
cargo add rupirate --features db_dumper
```

Or install the crate directly:

```toml
[dependencies]
rupirate-db-dumper = "0.3.0"
```

Examples use the facade paths (`rupirate::db_dumper::...`). If you installed the crate directly, use `rupirate_db_dumper::...` instead.

The dump tools themselves are not bundled. Install `mysqldump`, `pg_dump`, `sqlite3`, or `mongodump` on the machine that runs the dump, plus `gzip`, `bzip2`, or `zstd` when you compress. There is no service provider and no config file.

## Quick Start

The nightly backup of the `shop` database, compressed with `gzip`:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, GzipCompressor, MysqlDumper};

fn nightly_backup() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .host("db.example.com")
        .username("backup")
        .password("s3cret")
        .include_routines()
        .use_compressor(GzipCompressor)
        .dump_to_file("dumps/shop.sql.gz")
}
```

The dump is written to `dumps/shop.sql.gz`, and the `dumps/` directory is created if it does not exist. The `.gz` extension is yours to add: the compressor does not add it for you.

## Configuration

This crate reads no environment variables of its own. You configure everything on the dumper builders. The builders chain, and every dumper is `Clone`.

The only environment variables involved are the ones the crate sets on the dump processes themselves: `MYSQL_PWD` for MySQL and `PGPASSWORD` for PostgreSQL, so those passwords never appear on a command line. Inherited values are scrubbed from child processes that do not need them, including compressors.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-db-dumper/DOCUMENTATION.md) for the full guide: every dumper, table selection, compression, database URLs, file safety, errors, and the API reference.

## Limitations

- The native dump binary must be installed and must match the server: `mysqldump` 8 against MySQL 5.7 needs `do_not_use_column_statistics()`, and `pg_dump` must be at or above the server major version.
- MongoDB passes its password as a `--password` argument, because `mongodump` offers no environment variable for it. It is redacted in `command_line()` and `Debug` output, but anyone who can read the process list while the dump runs can see it. Use a backup-only user.
- MySQL, PostgreSQL, and MongoDB dumps are verified against command-line checks and fake binaries. They have not been run against live MySQL, PostgreSQL, or MongoDB servers. SQLite dumps are verified against a real database.
- `dump_to_string()` converts the dump lossily to text. Use `dump_to_bytes()` or `dump_to_file()` when the bytes must be exact.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-db-dumper/LICENSE).
