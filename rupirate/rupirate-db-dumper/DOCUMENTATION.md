# rupirate-db-dumper

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [MySQL Dumps](#mysql-dumps)
  - [Connection settings](#connection-settings)
  - [Routines and table options](#routines-and-table-options)
  - [Appending to a file](#appending-to-a-file)
- [PostgreSQL Dumps](#postgresql-dumps)
- [SQLite Dumps](#sqlite-dumps)
- [MongoDB Dumps](#mongodb-dumps)
- [Selecting Tables](#selecting-tables)
  - [Including tables](#including-tables)
  - [Excluding tables](#excluding-tables)
  - [Excluding table data](#excluding-table-data)
- [Compression](#compression)
  - [Built-in compressors](#built-in-compressors)
  - [Your own compressor](#your-own-compressor)
- [Database URLs](#database-urls)
- [Inspecting the Command](#inspecting-the-command)
- [Writing Dump Files](#writing-dump-files)
  - [Streaming and file safety](#streaming-and-file-safety)
  - [Append mode](#append-mode)
- [Timeouts](#timeouts)
- [Error Handling](#error-handling)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [The Dumper trait](#the-dumper-trait)
  - [Dumpers](#dumpers)
  - [Compressors and errors](#compressors-and-errors)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-db-dumper` dumps a database with its native command line tool. You pick a dumper for your database, set the connection on its builder, and call `dump_to_file()`, `dump_to_bytes()`, or `dump_to_string()`. The crate never opens a database connection itself: it builds the tool command line, runs it, and hands you the output.

The core pieces are:

- One dumper per database: `MysqlDumper` in `src/mysql.rs`, `PostgresDumper` in `src/postgres.rs`, `SqliteDumper` in `src/sqlite.rs`, and `MongoDumper` in `src/mongo.rs`.
- One trait for all four: `Dumper` in `src/lib.rs`, with `command_line()`, `dump_to_string()`, `dump_to_bytes()`, and `dump_to_file()`.
- Builders that chain. Every setter takes the dumper and returns it, and every dumper is `Clone`.
- Arguments passed as separate argv items, never through a shell, so a database name cannot become shell syntax.
- Passwords that travel by environment variable where the tool allows it, and stay out of `command_line()` and `Debug` output everywhere.

This guide uses one example throughout: the nightly backup of a shop database. The database is called `shop`, it runs on `db.example.com`, the backup user is `backup`, and the backup lands in `dumps/shop.sql.gz`. Swap in your own connection. The flow stays the same.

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

Examples in this guide use the facade paths (`rupirate::db_dumper::...`). If you installed the crate directly, use `rupirate_db_dumper::...` instead. Everything else is identical.

The dump tools are not bundled. Install the tool for your database on the machine that runs the dump: `mysqldump` for MySQL and MariaDB, `pg_dump` for PostgreSQL, `sqlite3` for SQLite, `mongodump` for MongoDB. If a compressor is used, install `gzip`, `bzip2`, or `zstd` too. There is no service provider, no migrations, and no config file.

## Getting Started

This dump backs up the `shop` database to a gzip file:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, GzipCompressor, MysqlDumper};

fn nightly_backup() -> Result<PathBuf, DbDumperError> {
    let path = MysqlDumper::new("shop")
        .host("db.example.com")
        .username("backup")
        .password("s3cret")
        .use_compressor(GzipCompressor)
        .dump_to_file("dumps/shop.sql.gz")?;

    println!("wrote {}", path.display());
    Ok(path)
}
```

The call returns the path it wrote to. It creates the `dumps/` directory when it does not exist. The `.gz` extension is yours to add: the compressor does not add it for you.

To get the dump back in memory instead, call `dump_to_string()` for text or `dump_to_bytes()` for exact bytes:

```rust
use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn shop_sql() -> Result<String, DbDumperError> {
    MysqlDumper::new("shop")
        .host("db.example.com")
        .username("backup")
        .password("s3cret")
        .dump_to_string()
}
```

The string form converts the dump lossily to text. Use `dump_to_bytes()` or `dump_to_file()` when the bytes must be exact, which is always the case for a MongoDB archive.

## MySQL Dumps

`MysqlDumper` runs `mysqldump` and works for MySQL and MariaDB:

```rust
use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn shop_sql() -> Result<String, DbDumperError> {
    MysqlDumper::new("shop")
        .host("db.example.com")
        .port(3306)
        .username("backup")
        .password("s3cret")
        .dump_to_string()
}
```

The dump runs with `--single-transaction` by default, so InnoDB tables dump from one consistent snapshot without locking them.

### Connection settings

You set the host, port, socket, username, and password on the builder:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

fn shop_dumper() -> MysqlDumper {
    MysqlDumper::new("shop")
        .host("db.example.com")
        .port(3306)
        .socket("/var/run/mysqld/mysqld.sock")
        .username("backup")
        .password("s3cret")
}

fn check_command() {
    let cmd = shop_dumper().command_line();
    assert_eq!(cmd[0], "mysqldump");
    assert!(!cmd.iter().any(|arg| arg.contains("s3cret")));
}
```

The host and port are optional. When you leave them out, `mysqldump` uses its own defaults. The password goes to the tool through the `MYSQL_PWD` environment variable, so it never appears on the command line or in a process listing.

Use `binary()` to point at a `mysqldump` in a non-default location, or `set_dump_binary_path()` to give the directory that holds it:

```rust
use rupirate::db_dumper::MysqlDumper;

fn custom_binary() -> MysqlDumper {
    // Runs /opt/mysql/bin/mysqldump.
    MysqlDumper::new("shop").set_dump_binary_path("/opt/mysql/bin")
}
```

`MysqlDumper::create()` starts with no database set, for when the name comes from a database URL, and `set_db_name()` sets or replaces it. `dumper.database()` reads the current name back.

### Routines and table options

Routines are off by default. Call `include_routines()` to add `--routines` and dump stored procedures and functions:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn shop_with_routines() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .host("db.example.com")
        .username("backup")
        .password("s3cret")
        .include_routines()
        .dump_to_file("dumps/shop.sql")
}
```

The other MySQL options work the same way:

| Method | What it does |
|---|---|
| `do_not_use_column_statistics()` | Adds `--column-statistics=0`. You need it when a `mysqldump` 8 binary dumps from a MySQL 5.7 server. |
| `do_not_create_tables()` | Adds `--no-create-info`: data only, no `CREATE TABLE`. |
| `do_not_dump_data()` | Adds `--no-data`: structure only, no rows. |
| `dont_use_single_transaction()` | Drops the default `--single-transaction` flag. |
| `skip_auto_increment()` | Strips the `AUTO_INCREMENT` table option from `CREATE TABLE` statements. Row values stay unchanged. |
| `do_not_skip_auto_increment()` | Undoes `skip_auto_increment()`. |

You can pass any other `mysqldump` option with `arg()`. Each argument is one literal argv item:

```rust
use rupirate::db_dumper::MysqlDumper;

fn compact_shop() -> MysqlDumper {
    MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .arg("--skip-comments")
        .arg("--compact")
}
```

`arg()` passes its value through untouched, so only pass options you trust. It is the escape hatch for options the builder does not name.

### Appending to a file

`use_append_mode()` makes `dump_to_file()` append instead of overwriting:

```rust
use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn two_step_dump() -> Result<(), DbDumperError> {
    let dumper = MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .use_append_mode();

    dumper.dump_to_file("dumps/shop.sql")?;
    dumper
        .clone()
        .do_not_dump_data()
        .dump_to_file("dumps/shop.sql")?;
    Ok(())
}
```

This builds a two-step dump: the first call writes the full dump, and the second appends a schema-only pass. Append mode cannot be combined with a compressor, and `dump_to_file()` returns an error when you try. See [Append mode](#append-mode) for the file safety trade-off.

## PostgreSQL Dumps

`PostgresDumper` runs `pg_dump` and takes the same connection setters as the MySQL dumper:

```rust
use rupirate::db_dumper::{DbDumperError, Dumper, PostgresDumper};

fn shop_sql() -> Result<String, DbDumperError> {
    PostgresDumper::new("shop")
        .host("db.example.com")
        .port(5432)
        .username("backup")
        .password("s3cret")
        .dump_to_string()
}
```

The password goes to the tool through the `PGPASSWORD` environment variable, so it never appears on the command line or in a process listing. Set the host to a socket directory to connect through a Unix socket. `binary()` overrides the `pg_dump` path, and `set_dump_binary_path()` gives the directory that holds it. `PostgresDumper::create()` and `set_db_name()` work as they do on the MySQL dumper.

Three options are specific to PostgreSQL:

| Method | What it does |
|---|---|
| `use_inserts()` | Adds `--inserts`: data as `INSERT` commands instead of `COPY`. |
| `do_not_create_tables()` | Adds `--data-only`. |
| `do_not_dump_data()` | Adds `--schema-only`. |

Any other `pg_dump` option goes through `arg()`, for example `arg("--no-owner")`.

**Note:** `pg_dump` must be at or above the server major version. An older `pg_dump` refuses to dump a newer server.

## SQLite Dumps

`SqliteDumper` runs the `sqlite3` CLI with the `.dump` command:

```rust
use rupirate::db_dumper::{DbDumperError, Dumper, SqliteDumper};

fn shop_sql() -> Result<String, DbDumperError> {
    SqliteDumper::new("/var/lib/shop/shop.db").dump_to_string()
}
```

The dumper takes a file path, not a database name. There is no host, port, or password: anyone who can read the file can dump it. The database file must exist. The crate refuses a missing path instead of letting `sqlite3` create an empty database and dump nothing.

Use `sqlite_binary()` or `binary()` to point at a `sqlite3` binary in a non-default location, or `set_dump_binary_path()` to give the directory that holds it. Extra CLI options go through `arg()` and are placed before the database path, as the `sqlite3` CLI requires:

```rust
use rupirate::db_dumper::SqliteDumper;

fn batch_shop() -> SqliteDumper {
    SqliteDumper::new("/var/lib/shop/shop.db").arg("-batch")
}
```

A relative database path that starts with `-` is prefixed with `./`, so the CLI does not read it as an option. `SqliteDumper::create()`, `set_db_name()`, and `database_path()` mirror the other dumpers.

## MongoDB Dumps

`MongoDumper` runs `mongodump` and writes a BSON archive:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, MongoDumper};

fn shop_archive() -> Result<PathBuf, DbDumperError> {
    MongoDumper::new("shop")
        .host("db.example.com")
        .port(27017)
        .username("backup")
        .password("s3cret")
        .dump_to_file("dumps/shop.archive")
}
```

The archive is binary. `dump_to_bytes()` returns it exactly, and `dump_to_file()` writes it exactly. `dump_to_string()` still works, but it returns the archive lossily converted to text, which is not useful.

| Method | What it does |
|---|---|
| `collection(name)` | Dump one collection only. |
| `authentication_database(name)` | Set `--authenticationDatabase`. |
| `gzip()` | Add `--gzip` and compress the archive. This is `mongodump` compression, separate from `use_compressor`, which MongoDB does not take. |
| `binary(path)` / `set_dump_binary_path(dir)` | Locate the `mongodump` binary. |
| `arg(value)` | Pass one extra `mongodump` option through. |

**Warning:** `mongodump` offers no environment variable for the password, so the password is passed as a `--password` argument with the value attached. It is redacted in `command_line()` and `Debug` output, but anyone who can read the process list while the dump runs can see it. Use a backup-only user.

To connect with one URI instead of separate settings, use `uri()`:

```rust
use rupirate::db_dumper::MongoDumper;

fn shop_by_uri() -> MongoDumper {
    MongoDumper::create()
        .uri("mongodb://backup:s3cret@db.example.com:27017/shop")
}
```

A URI cannot be combined with host, port, username, password, or database settings. The crate returns an error when you try. The URI is redacted in `Debug` output.

For the native directory layout instead of one archive file, call `dump_to_directory()`:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, MongoDumper};

fn shop_directory() -> Result<PathBuf, DbDumperError> {
    MongoDumper::new("shop")
        .host("db.example.com")
        .username("backup")
        .password("s3cret")
        .dump_to_directory("dumps/shop")
}
```

`mongodump` creates the directory itself, with one `.bson` file per collection.

## Selecting Tables

Table selection lives on the MySQL, PostgreSQL, and SQLite dumpers. MongoDB uses `collection()` instead.

### Including tables

Dump only the tables you name:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn shop_orders() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .include_tables(["users", "orders"])
        .dump_to_file("dumps/shop.sql")
}
```

MySQL passes the tables as positional arguments after the database name. PostgreSQL passes one `--table=` argument per table. SQLite runs one `.dump <table>` command per table. A comma-separated string works too, with `include_tables_csv("users, orders")`.

### Excluding tables

Dump every table except the ones you name:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, PostgresDumper};

fn shop_without_cache() -> Result<PathBuf, DbDumperError> {
    PostgresDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .exclude_tables(["cache", "sessions"])
        .dump_to_file("dumps/shop.sql")
}
```

MySQL passes one `--ignore-table=shop.<table>` argument per table. PostgreSQL passes one `--exclude-table=` argument per table. SQLite lists the tables in the database and runs one `.dump <table>` per remaining table, leaving out internal `sqlite_%` tables. A comma-separated string works too, with `exclude_tables_csv("cache, sessions")`.

You cannot set `include_tables` and `exclude_tables` at the same time. The crate returns an error when you try. Clear one before using the other.

### Excluding table data

`exclude_tables_data()` on `MysqlDumper` dumps the structure of the named tables but not their rows, which is what you want for log tables:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn shop_without_log_rows() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .exclude_tables(["cache"])
        .exclude_tables_data(["logs", "sessions"])
        .dump_to_file("dumps/shop.sql")
}
```

You can combine it with `exclude_tables`: some tables are left out entirely, and others keep their structure only. When `include_tables` is set, the data-excluded tables must be part of it. A comma-separated string works too, with `exclude_tables_data_csv`.

This feature runs two dump passes: a schema pass with `--no-data` and a data pass with `--no-create-info` that ignores the data-excluded tables. Two passes are not one consistent snapshot, so avoid schema changes while the dump runs.

## Compression

The `Compressor` trait and the built-in compressors live in `src/compressor.rs`. Compression applies to `dump_to_file()` only. `dump_to_string()` and `dump_to_bytes()` are never compressed, and `MongoDumper` takes no compressor: use its `gzip()` instead.

### Built-in compressors

Use `GzipCompressor` for `gzip`, `Bzip2Compressor` for `bzip2`, or `ZstdCompressor` for `zstd`:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper, ZstdCompressor};

fn shop_zstd() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .use_compressor(ZstdCompressor)
        .dump_to_file("dumps/shop.sql.zst")
}
```

The dump is piped through the compressor binary, so the binary must be installed on the machine that runs the dump. The file extension is not added automatically: pass a path that ends in `.gz`, `.bz2`, or `.zst` yourself. When the compressor binary is missing, the dump fails with `BinaryNotFound` and no file is left behind.

### Your own compressor

Implement the `Compressor` trait for any other tool:

```rust
use std::ffi::OsString;
use std::path::PathBuf;

use rupirate::db_dumper::{Compressor, DbDumperError, Dumper, MysqlDumper};

struct XzCompressor;

impl Compressor for XzCompressor {
    fn program(&self) -> PathBuf {
        "xz".into()
    }

    fn args(&self) -> Vec<OsString> {
        vec!["-c".into(), "-q".into()]
    }

    fn extension(&self) -> &str {
        "xz"
    }
}

fn shop_xz() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .use_compressor(XzCompressor)
        .dump_to_file("dumps/shop.sql.xz")
}
```

`program()` is the executable, `args()` are its literal arguments (empty by default), and `extension()` is the file extension without the dot. Pass the compressor to `use_compressor()` the same way as the built-in ones.

## Database URLs

`set_database_url()` on all four dumpers takes host, port, username, password, and database from one URL instead of the separate setters:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, GzipCompressor, MysqlDumper};

fn shop_from_url() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::create()
        .set_database_url("mysql://backup:s3cret@db.example.com:3306/shop")?
        .use_compressor(GzipCompressor)
        .dump_to_file("dumps/shop.sql.gz")
}
```

The method returns a `Result`, so it ends with `?` in the chain. Use `create()` first when the database name comes from the URL. Parts already set on the builder are replaced. Parts the URL leaves out stay as they were.

| Dumper | Schemes |
|---|---|
| `MysqlDumper` | `mysql://`, `mariadb://` |
| `PostgresDumper` | `postgres://`, `postgresql://` |
| `SqliteDumper` | `sqlite:`, `sqlite3:` |
| `MongoDumper` | `mongodb://`, `mongodb+srv://` |

URL parts are percent-decoded, so a password of `p@ss` is written as `p%40ss` in the URL. A query string after the database name is refused, so options like `sslmode=require` are never silently dropped. For SQLite the path follows the scheme directly: `sqlite:///var/lib/shop/shop.db` for an absolute path, or `sqlite:shop.db` for a relative one. For MongoDB the URL is stored as the connection URI. See [MongoDB Dumps](#mongodb-dumps) for the combination rules.

## Inspecting the Command

`command_line()` on the `Dumper` trait shows the command that will run, binary first, without executing anything:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

fn inspect_shop() {
    let cmd = MysqlDumper::new("shop")
        .host("db.example.com")
        .username("backup")
        .password("s3cret")
        .command_line();

    assert_eq!(cmd[0], "mysqldump");
    assert!(!cmd.iter().any(|arg| arg.contains("s3cret")));
}
```

Passwords never appear in the result. The MongoDB password shows redacted. When a dump runs more than one pass, `command_line()` shows the first pass.

`dump_command()` on every dumper validates the settings first and returns a real `std::process::Command` you can inspect or run yourself:

```rust
use rupirate::db_dumper::{DbDumperError, MysqlDumper};

fn shop_command() -> Result<(), DbDumperError> {
    let cmd = MysqlDumper::new("shop")
        .host("db.example.com")
        .username("backup")
        .password("s3cret")
        .dump_command()?;

    assert_eq!(cmd.get_program(), "mysqldump");
    Ok(())
}
```

For MySQL and PostgreSQL the password is set on the command as the `MYSQL_PWD` or `PGPASSWORD` environment variable, never as an argument. The returned command holds the password in its environment, so do not print or log the command's environment.

## Writing Dump Files

### Streaming and file safety

`dump_to_file()` streams the dump straight from the tool into the file. The whole dump is never held in memory, and the bytes are written exactly as the tool produced them. Parent directories are created when they do not exist:

```rust
use std::path::PathBuf;

use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn nightly_shop() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .dump_to_file("dumps/nightly/shop.sql")
}
```

The dump goes to a uniquely named temporary file in the same directory first, with owner-only permissions (0600 on Unix, because a dump contains the whole database), and is renamed on success. When the dump fails, the temporary file is removed, no file is left behind, and the previous dump at the target path is untouched. The one exception is `skip_auto_increment` on MySQL: that path buffers the dump to strip the option, then writes the result.

### Append mode

Append mode is a MySQL-only feature. See [Appending to a file](#appending-to-a-file) for the two-step dump pattern. It writes straight to the target file, so there is no temporary file and no rename, and a failed pass can leave a partial append behind. It cannot be combined with a compressor.

## Timeouts

Without a timeout, a dump runs until the tool exits. Set one on any dumper to kill a hung tool:

```rust
use std::path::PathBuf;
use std::time::Duration;

use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn bounded_backup() -> Result<PathBuf, DbDumperError> {
    MysqlDumper::new("shop")
        .username("backup")
        .password("s3cret")
        .timeout(Duration::from_secs(600))
        .dump_to_file("dumps/shop.sql")
}
```

The timeout applies per pass, so a two-pass dump gets the full timeout on each pass. A tool that exceeds it is killed and the dump fails with `DbDumperError::Timeout`.

## Error Handling

`DbDumperError` in `src/error.rs` is the error every dump method returns:

| Variant | Meaning |
|---|---|
| `BinaryNotFound` | The dump binary, or the compressor binary, could not be found or started. |
| `CommandFailed` | The tool ran and exited with a non-zero status. The `stderr` field holds what the tool wrote to stderr. |
| `InvalidArgument` | A setting is invalid: an empty or option-like database or table name, a bad database URL, or two settings that conflict. |
| `Timeout` | The dump tool did not finish within the `timeout()` you set and was killed. |
| `Io` | A plain I/O error, for example a directory that cannot be created. |

Validation runs before any process starts. A database name of `--all-databases` returns `InvalidArgument` instead of dumping every database: a bare positional argument that starts with `-` is read as an option by the dump tools. The same check applies to table names. A database name is also required: dumping with no database set returns `InvalidArgument`.

Match on the error to decide what to do next:

```rust
use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

fn report_shop_dump() {
    match MysqlDumper::new("shop").dump_to_string() {
        Ok(sql) => println!("{} bytes", sql.len()),
        Err(DbDumperError::BinaryNotFound(binary)) => {
            eprintln!("install the dump tool: {binary} is missing");
        }
        Err(DbDumperError::CommandFailed { stderr, .. }) => {
            eprintln!("dump failed: {stderr}");
        }
        Err(error) => eprintln!("dump failed: {error}"),
    }
}
```

## Configuration

This crate reads no environment variables of its own, and it has no config file and no service provider. You configure everything on the dumper builders. The defaults are:

| Setting | Default |
|---|---|
| MySQL binary | `mysqldump` |
| PostgreSQL binary | `pg_dump` |
| SQLite binary | `sqlite3` |
| MongoDB binary | `mongodump` |
| Host | None. The tool uses its own default, usually `localhost`. |
| Port | None. The tool uses its own default. |
| Single transaction (MySQL) | On |
| Column statistics (MySQL) | On |
| Routines (MySQL) | Off |
| Skip `AUTO_INCREMENT` (MySQL) | Off |
| Compressor | None |
| Timeout | None. Set with `timeout()` per dumper. |
| Append mode (MySQL) | Off |

The only environment variables involved are the ones the crate sets on the dump processes themselves: `MYSQL_PWD` for MySQL and `PGPASSWORD` for PostgreSQL. Inherited `MYSQL_PWD` and `PGPASSWORD` values are scrubbed from child processes that do not need them, including compressors, so a password from your shell cannot leak into a compressor process. Dump files are created with owner-only permissions (0600 on Unix).

## API Reference

### The Dumper trait

`Dumper` lives in `src/lib.rs`. All four dumpers implement it.

| Method | What it does |
|---|---|
| `command_line()` | The first pass command line, binary first, passwords redacted. Executes nothing. |
| `dump_to_string()` | Run the dump and return it as text, lossily converted. |
| `dump_to_bytes()` | Run the dump and return its exact bytes. |
| `dump_to_file(path)` | Stream the dump to a file, creating parent directories. Returns the path written. |

### Dumpers

Every dumper has `new(database)`, `create()` with no database set, `set_db_name()`, `binary()`, `set_dump_binary_path()`, `arg()`, `set_database_url()`, `timeout()`, and `dump_command()`. The differences:

| Dumper | Connection setters | Extra options |
|---|---|---|
| `MysqlDumper` | `host`, `port`, `socket`, `username`, `password` | `include_routines`, `do_not_use_column_statistics`, `do_not_create_tables`, `do_not_dump_data`, `dont_use_single_transaction`, `skip_auto_increment`, `do_not_skip_auto_increment`, `use_append_mode`, table selection, `exclude_tables_data`, `use_compressor` |
| `PostgresDumper` | `host`, `port`, `username`, `password` | `use_inserts`, `do_not_create_tables`, `do_not_dump_data`, table selection, `use_compressor` |
| `SqliteDumper` | A file path, plus `sqlite_binary` | Table selection, `use_compressor` |
| `MongoDumper` | `host`, `port`, `username`, `password`, `uri` | `collection`, `authentication_database`, `gzip`, `dump_to_directory` |

Table selection on the first three: `include_tables`, `include_tables_csv`, `exclude_tables`, and `exclude_tables_csv`.

### Compressors and errors

| Type | What it is |
|---|---|
| `Compressor` | The compression trait: `program()`, `args()`, and `extension()`. |
| `GzipCompressor` / `Bzip2Compressor` / `ZstdCompressor` | The built-in compressors, through the `gzip`, `bzip2`, and `zstd` binaries. |
| `DbDumperError` | The typed error. See [Error Handling](#error-handling). |

## Limitations

- The native dump binary must be installed and must match the server. `mysqldump` 8 against MySQL 5.7 needs `do_not_use_column_statistics()`. `pg_dump` must be at or above the server major version.
- MongoDB passes its password as a `--password` argument, because `mongodump` offers no environment variable for it. See the warning in [MongoDB Dumps](#mongodb-dumps).
- MySQL, PostgreSQL, and MongoDB dumps are verified against command-line checks and fake binaries. They have not been run against live MySQL, PostgreSQL, or MongoDB servers, so check server-specific flags against your own setup before you rely on them. SQLite dumps are verified against a real database.
- `dump_to_string()` converts the dump lossily to text. Use `dump_to_bytes()` or `dump_to_file()` when the bytes must be exact. For MongoDB, `dump_to_bytes()` returns the exact BSON archive.
- `exclude_tables_data` on MySQL runs two dump passes, so it is not one consistent snapshot. Avoid schema changes while the dump runs.
- SQLite exclude-table dumps run one `.dump <table>` per remaining table and leave out internal `sqlite_%` tables. The unfiltered `.dump` path is unchanged.
- SQLite table selection matches with `LIKE`, so a table name is escaped and quoted before it is used as a pattern. Names with spaces work. A name with a newline is not supported for exclude-table selection.
- `skip_auto_increment` strips the literal `AUTO_INCREMENT` table option text wherever it appears in the dump. A string value in an `INSERT` that happens to contain that text would be stripped too.
- There is no restore direction. This crate dumps only.
- Without a `timeout()` a dump runs until the tool exits. Set one on any dumper to kill a hung tool. The timeout applies per pass.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-db-dumper/LICENSE).
