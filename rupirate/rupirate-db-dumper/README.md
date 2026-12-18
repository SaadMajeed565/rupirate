# rupirate-db-dumper

Dump MySQL, PostgreSQL, SQLite and MongoDB databases via their native CLI tools.

You build a dumper for one database, set the connection on the builder, and write the dump to a file or get it as a string. It is inspired by Spatie `spatie/db-dumper` for Laravel PHP and its Rust port, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel. You use it for nightly backups, for dumps before a migration, or for moving a database between machines.

## Features

- MySQL and MariaDB dumps with `mysqldump`, PostgreSQL with `pg_dump`, SQLite with `sqlite3`, MongoDB with `mongodump`.
- Table selection: dump only some tables, exclude some tables, or dump the structure of some tables without their data.
- Compression with the `gzip`, `bzip2` and `zstd` binaries, or your own compressor.
- Per-pass `timeout()` that kills a hung dump tool, and `dump_to_bytes()` for exact binary dumps.
- Passwords passed by environment variable for MySQL and PostgreSQL, never on the command line.
- Database URLs: `mysql://`, `postgres://`, `sqlite:` and `mongodb://`.
- Streaming file dumps: the dump goes to a uniquely named temporary file with owner-only permissions and is renamed on success, so a failed dump leaves no file behind and never destroys the previous dump.
- Command inspection: build the validated dump command without running it.

## Dumpers

| Database | Dumper | Tool |
| --- | --- | --- |
| MySQL / MariaDB | `MysqlDumper` | `mysqldump` |
| PostgreSQL | `PostgresDumper` | `pg_dump` |
| SQLite | `SqliteDumper` | `sqlite3` |
| MongoDB | `MongoDumper` | `mongodump` |

All four implement the `Dumper` trait: `command_line()`,
`dump_to_string()`, `dump_to_bytes()` and `dump_to_file()`. `MongoDumper` also has
`dump_to_directory()`, which writes the native `mongodump` directory
layout instead of a single archive file.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["db_dumper"] }
```

```bash
# Or with cargo:
cargo add rupirate --features db_dumper
```

Examples use the facade paths (`rupirate::db_dumper::`). If you installed the crate directly, use `rupirate_db_dumper::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-db-dumper = "0.2"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-db-dumper = { path = "../rupirate-db-dumper" }
```

The dump tools themselves are not bundled. Install `mysqldump`, `pg_dump`, `sqlite3` or `mongodump` on the machine that runs the dump.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::db_dumper::{Dumper, GzipCompressor, MysqlDumper};

let path = MysqlDumper::new("shop")
    .host("db.example.com")
    .username("backup")
    .password("s3cret")
    .include_routines()
    .use_compressor(GzipCompressor)
    .dump_to_file("dumps/shop.sql.gz")?;

println!("Wrote {}", path.display());
```

The dump is written to `dumps/shop.sql.gz`, compressed with `gzip`. The `dumps/` directory is created if it does not exist.

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything on the dumper builders. The builders chain, and every dumper is `Clone`.

The only environment variables involved are the ones the crate sets on the dump processes themselves: `MYSQL_PWD` for MySQL and `PGPASSWORD` for PostgreSQL. See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-db-dumper/DOCUMENTATION.md) for the defaults.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-db-dumper/DOCUMENTATION.md) for the full guide.

## Limitations

- The native dump binary must be installed and must match the server: `mysqldump` 8 against MySQL 5.7 needs `do_not_use_column_statistics()`, and `pg_dump` must be at or above the server major version.
- MongoDB passes its password as a `--password=` argument because `mongodump` offers no environment variable for it. It is redacted from `command_line()` and `Debug` output, but it is visible in the process list while the dump runs.
- MySQL and PostgreSQL dumps are proven only against command-line checks and fake binaries on this machine. No live MySQL or PostgreSQL server was available here, and no live MongoDB server either; only SQLite dumps ran against a real database.
- `dump_to_string()` converts the dump lossily to text. Use `dump_to_bytes()` or `dump_to_file()` when the bytes must be exact.

## License

MIT
