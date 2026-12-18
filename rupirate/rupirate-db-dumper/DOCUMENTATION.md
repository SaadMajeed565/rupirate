# rupirate-db-dumper documentation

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
- [Error Handling](#error-handling)
- [Configuration](#configuration)
- [Limitations](#limitations)
  - [Behaviors to verify](#behaviors-to-verify)
- [License](#license)

## Introduction

All of the API in this guide lives in `src/lib.rs`. The tests in
`tests/dump.rs` show every feature running against fake dump binaries and,
for SQLite, a real database.

This crate dumps a database with its native command line tool. You pick a
dumper for your database, set the connection on its builder, and call
`dump_to_file()` or `dump_to_string()`. The crate never opens a database
connection itself: it builds the tool command line, runs it, and hands you
the output.

The ideas in this guide are:

- One dumper per database: `MysqlDumper`, `PostgresDumper`,
  `SqliteDumper`, `MongoDumper`.
- One trait for all four: `Dumper`, with `command_line()`,
  `dump_to_string()` and `dump_to_file()`.
- Builders that chain. Every setter takes the dumper and returns it.
- Arguments are passed as separate argv items, never through a shell.
- Passwords travel by environment variable where the tool allows it.

The running example in this guide is the nightly backup of a shop
database. The database is called `shop`, it runs on `db.example.com`,
and the backup user is `backup`. The backup lands in `dumps/shop.sql.gz`.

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

Or install the crate directly:

```toml
[dependencies]
rupirate-db-dumper = "0.2"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-db-dumper = { path = "../rupirate-db-dumper" }
```

The dump tools are not bundled. Install the tool for your database on the
machine that runs the dump: `mysqldump` for MySQL and MariaDB, `pg_dump`
for PostgreSQL, `sqlite3` for SQLite, `mongodump` for MongoDB. If a
compressor is used, install `gzip` or `bzip2` too.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

`src/lib.rs` holds the `Dumper` trait and all four dumpers. This dump
backs up the `shop` database to a gzip file:

```rust
use rupirate::db_dumper::{Dumper, GzipCompressor, MysqlDumper};

let path = MysqlDumper::new("shop")
    .host("db.example.com")
    .username("backup")
    .password("s3cret")
    .use_compressor(GzipCompressor)
    .dump_to_file("dumps/shop.sql.gz")?;
```

The call returns the path it wrote to. It creates the `dumps/` directory
when it does not exist. The `.gz` extension is yours to add: the
compressor does not add it for you.

To get the dump as a string instead, call `dump_to_string()`:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

let sql = MysqlDumper::new("shop")
    .host("db.example.com")
    .username("backup")
    .password("s3cret")
    .dump_to_string()?;
```

The string form converts the dump lossily to text. Use `dump_to_file()`
when the bytes must be exact.

## MySQL Dumps

`src/lib.rs` holds `MysqlDumper`. It runs `mysqldump` and works for
MySQL and MariaDB.

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

let sql = MysqlDumper::new("shop")
    .host("db.example.com")
    .port(3306)
    .username("backup")
    .password("s3cret")
    .dump_to_string()?;
```

The dump runs with `--single-transaction` by default, so InnoDB tables
dump from one consistent snapshot without locking them.

### Connection settings

`src/lib.rs` holds the connection setters on `MysqlDumper`. You set the
host, port, socket, username and password:

```rust
use rupirate::db_dumper::MysqlDumper;

let dumper = MysqlDumper::new("shop")
    .host("db.example.com")
    .port(3306)
    .socket("/var/run/mysqld/mysqld.sock")
    .username("backup")
    .password("s3cret");
```

The host and port are optional. When you leave them out, `mysqldump`
uses its own defaults. The password goes to the tool through the
`MYSQL_PWD` environment variable, so it never appears on the command
line or in a process listing. Use `binary()` to point at a `mysqldump`
in a non-default location, or `set_dump_binary_path()` to give the
directory that holds it:

```rust
use rupirate::db_dumper::MysqlDumper;

let dumper = MysqlDumper::new("shop")
    .set_dump_binary_path("/opt/mysql/bin");
```

This runs `/opt/mysql/bin/mysqldump`.

### Routines and table options

`src/lib.rs` holds the dump option setters on `MysqlDumper`. Routines
are off by default. Call `include_routines()` to add `--routines` and
dump stored procedures and functions:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

MysqlDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .include_routines()
    .dump_to_file("dumps/shop.sql")?;
```

Other options work the same way. `do_not_use_column_statistics()` adds
`--column-statistics=0`, which you need when a `mysqldump` 8 binary
dumps from a MySQL 5.7 server. `do_not_create_tables()` adds
`--no-create-info`. `do_not_dump_data()` adds `--no-data`.
`dont_use_single_transaction()` drops the default
`--single-transaction` flag. `skip_auto_increment()` strips the
`AUTO_INCREMENT=<n>` option from `CREATE TABLE` statements while row
values stay unchanged, and `do_not_skip_auto_increment()` undoes it.

You can pass any other `mysqldump` option with `arg()`. Each argument
is one literal argv item:

```rust
use rupirate::db_dumper::MysqlDumper;

let dumper = MysqlDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .arg("--skip-comments")
    .arg("--compact");
```

`arg()` passes its value through untouched, so only pass options you
trust. It is the escape hatch for options the builder does not name.

### Appending to a file

`src/lib.rs` holds `use_append_mode()` on `MysqlDumper`. It makes
`dump_to_file()` append instead of overwriting:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

let dumper = MysqlDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .use_append_mode();
dumper.dump_to_file("dumps/shop.sql")?;
dumper
    .clone()
    .do_not_dump_data()
    .dump_to_file("dumps/shop.sql")?;
```

This pattern builds a two-step dump: the first call writes the full
dump, and the second appends a schema-only pass. Append mode cannot be
combined with a compressor, and `dump_to_file()` returns an error when
you try.

## PostgreSQL Dumps

`src/lib.rs` holds `PostgresDumper`. It runs `pg_dump` and takes the
same connection setters as the MySQL dumper:

```rust
use rupirate::db_dumper::{Dumper, PostgresDumper};

let sql = PostgresDumper::new("shop")
    .host("db.example.com")
    .port(5432)
    .username("backup")
    .password("s3cret")
    .dump_to_string()?;
```

The password goes to the tool through the `PGPASSWORD` environment
variable, so it never appears on the command line or in a process
listing. Set the host to a socket directory to connect through a Unix
socket. `binary()` overrides the `pg_dump` path, and
`set_dump_binary_path()` gives the directory that holds it.

Three options are specific to PostgreSQL. `use_inserts()` adds
`--inserts` and dumps data as `INSERT` commands instead of `COPY`.
`do_not_create_tables()` adds `--data-only`. `do_not_dump_data()` adds
`--schema-only`. Any other `pg_dump` option goes through `arg()`, for
example `arg("--no-owner")`.

## SQLite Dumps

`src/lib.rs` holds `SqliteDumper`. It runs the `sqlite3` CLI with the
`.dump` command:

```rust
use rupirate::db_dumper::{Dumper, SqliteDumper};

let sql = SqliteDumper::new("/var/lib/shop/shop.db")
    .dump_to_string()?;
```

The dumper takes a file path, not a database name. There is no host,
port or password: anyone who can read the file can dump it. Use
`sqlite_binary()` or `binary()` to point at a `sqlite3` binary in a
non-default location, or `set_dump_binary_path()` to give the directory
that holds it. Extra CLI options go through `arg()` and are placed
before the database path, as the `sqlite3` CLI requires:

```rust
use rupirate::db_dumper::SqliteDumper;

let dumper = SqliteDumper::new("/var/lib/shop/shop.db").arg("-batch");
```

A relative database path that starts with `-` is prefixed with `./`,
so the CLI does not read it as an option.

## MongoDB Dumps

`src/lib.rs` holds `MongoDumper`. It runs `mongodump` and writes a
BSON archive:

```rust
use rupirate::db_dumper::{Dumper, MongoDumper};

let path = MongoDumper::new("shop")
    .host("db.example.com")
    .port(27017)
    .username("backup")
    .password("s3cret")
    .dump_to_file("dumps/shop.archive")?;
```

The archive is binary. `dump_to_string()` still works, but it returns
the archive lossily converted to text, which is not useful. Use
`dump_to_file()` for archives. `collection()` dumps one collection
only. `authentication_database()` sets `--authenticationDatabase`.
`gzip()` adds `--gzip` and compresses the archive. `binary()` overrides
the `mongodump` path, and `set_dump_binary_path()` gives the directory
that holds it.

> [!WARNING]
> `mongodump` offers no environment variable for the password, so the
> password is passed as a `--password=` argument. It is redacted from
> `command_line()` and `Debug` output, but anyone who can read the
> process list while the dump runs can see it. Use a backup-only user.

To connect with one URI instead of separate settings, use `uri()`:

```rust
use rupirate::db_dumper::MongoDumper;

let dumper = MongoDumper::create()
    .uri("mongodb://backup:s3cret@db.example.com:27017/shop");
```

A URI cannot be combined with host, port, username, password or
database settings. The crate returns an error when you try.

For the native directory layout instead of one archive file, call
`dump_to_directory()`:

```rust
use rupirate::db_dumper::MongoDumper;

let dir = MongoDumper::new("shop")
    .host("db.example.com")
    .username("backup")
    .password("s3cret")
    .dump_to_directory("dumps/shop")?;
```

`mongodump` creates the directory itself, with one `.bson` file per
collection.

## Selecting Tables

`src/lib.rs` holds the table selection setters on the MySQL,
PostgreSQL and SQLite dumpers. MongoDB uses `collection()` instead.

### Including tables

Dump only the tables you name:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

MysqlDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .include_tables(["users", "orders"])
    .dump_to_file("dumps/shop.sql")?;
```

MySQL passes the tables as positional arguments after the database
name. PostgreSQL passes one `--table=` argument per table. SQLite
runs one `.dump <table>` command per table. A comma-separated string
works too, with `include_tables_csv("users, orders")`.

### Excluding tables

Dump every table except the ones you name:

```rust
use rupirate::db_dumper::{Dumper, PostgresDumper};

PostgresDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .exclude_tables(["cache", "sessions"])
    .dump_to_file("dumps/shop.sql")?;
```

MySQL passes one `--ignore-table=shop.<table>` argument per table.
PostgreSQL passes one `--exclude-table=` argument per table. SQLite
lists the tables in the database and runs one `.dump <table>` per
remaining table. A comma-separated string works too, with
`exclude_tables_csv("cache, sessions")`.

You cannot set `include_tables` and `exclude_tables` at the same time.
The crate returns an error when you try. Clear one before using the
other.

### Excluding table data

`src/lib.rs` holds `exclude_tables_data()` on `MysqlDumper`. It dumps
the structure of the named tables but not their rows, which is what you
want for log tables:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

MysqlDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .exclude_tables(["cache"])
    .exclude_tables_data(["logs", "sessions"])
    .dump_to_file("dumps/shop.sql")?;
```

You can combine it with `exclude_tables`: some tables are left out
entirely, and others keep their structure only. When `include_tables`
is set, the data-excluded tables must be part of it.

This feature runs two dump passes: a schema pass with `--no-data` and
a data pass with `--no-create-info` that ignores the data-excluded
tables. Two passes are not one consistent snapshot, so avoid schema
changes while the dump runs. The two-pass form works on Oracle MySQL
and MariaDB alike: Oracle MySQL has no `--ignore-table-data` flag.

## Compression

`src/lib.rs` holds the `Compressor` trait and the two built-in
compressors. Compression applies to `dump_to_file()` only.
`dump_to_string()` is never compressed.

### Built-in compressors

Use `GzipCompressor` for `gzip` or `Bzip2Compressor` for `bzip2`:

```rust
use rupirate::db_dumper::{Dumper, GzipCompressor, MysqlDumper};

MysqlDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .use_compressor(GzipCompressor)
    .dump_to_file("dumps/shop.sql.gz")?;
```

The dump is piped through the compressor binary, so `gzip` or `bzip2`
must be installed on the machine that runs the dump. The file
extension is not added automatically: pass a path that ends in `.gz`
or `.bz2` yourself. When the compressor binary is missing, the dump
fails with `BinaryNotFound` and no file is left behind.

### Your own compressor

Implement the `Compressor` trait for any other tool:

```rust
use rupirate::db_dumper::Compressor;
use std::ffi::OsString;
use std::path::PathBuf;

pub struct ZstdCompressor;

impl Compressor for ZstdCompressor {
    fn program(&self) -> PathBuf {
        "zstd".into()
    }

    fn args(&self) -> Vec<OsString> {
        vec!["-q".into()]
    }

    fn extension(&self) -> &str {
        "zst"
    }
}
```

`program()` is the executable, `args()` are its literal arguments, and
`extension()` is the file extension without the dot. Pass the
compressor to `use_compressor()` the same way as the built-in ones.

## Database URLs

`src/lib.rs` holds `set_database_url()` on all four dumpers. It takes
host, port, username, password and database from one URL instead of
the separate setters:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

let path = MysqlDumper::create()
    .set_database_url("mysql://backup:s3cret@db.example.com:3306/shop")?
    .dump_to_file("dumps/shop.sql.gz")?;
```

The method returns a `Result`, so it ends with `?` in the chain. Use
`create()` first when the database name comes from the URL. Parts
already set on the builder are replaced; parts the URL leaves out stay
as they were.

| Dumper | Schemes |
| --- | --- |
| `MysqlDumper` | `mysql://`, `mariadb://` |
| `PostgresDumper` | `postgres://`, `postgresql://` |
| `SqliteDumper` | `sqlite:`, `sqlite3:` |
| `MongoDumper` | `mongodb://`, `mongodb+srv://` |

URL parts are percent-decoded, so a password of `p@ss` is written as
`p%40ss` in the URL. A query string after the database name is
ignored. For SQLite the path follows the scheme directly:
`sqlite:///var/lib/shop/shop.db` for an absolute path, or
`sqlite:shop.db` for a relative one. For MongoDB the URL is stored as
the connection URI; see the MongoDB section for the combination rules.

## Inspecting the Command

`src/lib.rs` holds `command_line()` on the `Dumper` trait and
`dump_command()` on every dumper. `command_line()` shows the command
that will run, binary first, without executing anything:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

let cmd = MysqlDumper::new("shop")
    .host("db.example.com")
    .username("backup")
    .password("s3cret")
    .command_line();
assert_eq!(cmd[0], "mysqldump");
```

Passwords never appear in the result. The MongoDB password shows as
`--password=[redacted]`. When a dump runs more than one pass,
`command_line()` shows the first pass.

`dump_command()` validates the settings first and returns a real
`std::process::Command` you can inspect or run yourself:

```rust
use rupirate::db_dumper::MysqlDumper;

let cmd = MysqlDumper::new("shop")
    .host("db.example.com")
    .username("backup")
    .password("s3cret")
    .dump_command()?;
assert_eq!(cmd.get_program(), "mysqldump");
```

The password is set on the command as the `MYSQL_PWD` or `PGPASSWORD`
environment variable, never as an argument. The returned command holds
the password in its environment, so do not print or log the command's
environment.

## Writing Dump Files

`src/lib.rs` holds the file writing code used by `dump_to_file()`.

### Streaming and file safety

`dump_to_file()` streams the dump straight from the tool into the
file. The whole dump is never held in memory, and the bytes are
written exactly as the tool produced them. Parent directories are
created when they do not exist:

```rust
use rupirate::db_dumper::{Dumper, MysqlDumper};

MysqlDumper::new("shop")
    .username("backup")
    .password("s3cret")
    .dump_to_file("dumps/nightly/shop.sql")?;
```

The dump goes to a temporary file in the same directory first and is
renamed on success. When the dump fails, the temporary file is removed
and no file is left behind. The one exception is `skip_auto_increment`
on MySQL: that path buffers the dump to strip the option, then writes
the result.

### Append mode

Append mode is a MySQL-only feature. See the MySQL section for the
two-step dump pattern. It writes straight to the target file, so there
is no temporary file and no rename, and a failed pass can leave a
partial append behind. It cannot be combined with a compressor.

## Error Handling

`src/error.rs` holds `DbDumperError`. Every dump method returns it:

| Variant | Meaning |
| --- | --- |
| `BinaryNotFound` | The dump binary, or the compressor binary, could not be found or started. |
| `CommandFailed` | The tool ran and exited with a non-zero status. The `stderr` field holds what the tool wrote to stderr. |
| `InvalidArgument` | A setting is invalid: an empty or option-like database or table name, a bad database URL, or two settings that conflict. |
| `Timeout` | The dump tool did not finish within the `timeout()` you set and was killed. |
| `Io` | A plain I/O error, for example a directory that cannot be created. |

Validation runs before any process starts. A database name of
`--all-databases` returns `InvalidArgument` instead of dumping every
database: a bare positional argument that starts with `-` is read as
an option by the dump tools. The same check applies to table names.
A database name is also required: dumping with no database set
returns `InvalidArgument`.

Match on the error to decide what to do next:

```rust
use rupirate::db_dumper::{DbDumperError, Dumper, MysqlDumper};

match MysqlDumper::new("shop").dump_to_string() {
    Ok(sql) => println!("{} bytes", sql.len()),
    Err(DbDumperError::BinaryNotFound(binary)) => {
        eprintln!("install the dump tool: {binary} is missing");
    }
    Err(DbDumperError::CommandFailed { stderr, .. }) => {
        eprintln!("dump failed: {stderr}");
    }
    Err(e) => eprintln!("dump failed: {e}"),
}
```

## Configuration

This crate has no environment variables, no config file, and no
service provider. You configure everything on the dumper builders.

The defaults are:

| Setting | Default |
| --- | --- |
| MySQL binary | `mysqldump` |
| PostgreSQL binary | `pg_dump` |
| SQLite binary | `sqlite3` |
| MongoDB binary | `mongodump` |
| Host | None; the tool uses its own default, usually `localhost` |
| Port | None; the tool uses its own default |
| Single transaction (MySQL) | On |
| Column statistics (MySQL) | On |
| Routines (MySQL) | Off |
| Skip `AUTO_INCREMENT` (MySQL) | Off |
| Compressor | None |
| Timeout | None; set with `timeout()` per dumper |
| Append mode (MySQL) | Off |

The only environment variables involved are the ones the crate sets
on the dump processes themselves: `MYSQL_PWD` for MySQL and
`PGPASSWORD` for PostgreSQL. The crate reads no environment variables
of its own, and it scrubs inherited `MYSQL_PWD`/`PGPASSWORD` values
from child processes that do not need them, including compressors.
Dump files are created with owner-only permissions (0600 on Unix)
because a dump contains the whole database.

## Limitations

- The native dump binary must be installed and must match the server.
  `mysqldump` 8 against MySQL 5.7 needs `do_not_use_column_statistics()`.
  `pg_dump` must be at or above the server major version.
- MongoDB passes its password as a `--password=` argument because
  `mongodump` offers no environment variable for it. See the MongoDB
  section for the warning.
- MySQL, PostgreSQL and MongoDB dumps are proven here only against
  command-line checks and fake binaries. No live MySQL, PostgreSQL or
  MongoDB server was available on this machine. Only SQLite dumps ran
  against a real database.
- `dump_to_string()` converts the dump lossily to text. Use
  `dump_to_bytes()` or `dump_to_file()` when the bytes must be exact.
  For MongoDB, `dump_to_bytes()` returns the exact BSON archive.
- `exclude_tables_data` on MySQL runs two dump passes, so it is not
  one consistent snapshot. Avoid schema changes while the dump runs.
- SQLite exclude-table dumps run one `.dump <table>` per remaining
  table and leave out internal `sqlite_%` tables. The unfiltered
  `.dump` path is unchanged.
- SQLite table selection matches with `LIKE`, so a table name is
  escaped and quoted before it is used as a pattern; names with
  spaces work. A name with a newline is not supported for
  exclude-table selection. The database file must exist: the crate
  refuses a missing path instead of letting `sqlite3` create an
  empty database and dump nothing.
- `skip_auto_increment` strips the literal text ` AUTO_INCREMENT=<n>`
  wherever it appears in the dump. A string value in an `INSERT` that
  happens to contain that text would be stripped too.
- There is no restore direction. This crate dumps only.
- Without a `timeout()` a dump runs until the tool exits. Set one on
  any dumper to kill a hung tool; the timeout applies per pass.

### Behaviors to verify

These behaviors were not proven live here, so check them against your
own setup before you rely on them:

- Passing `--databases` or `--all-databases` through `arg()` on MySQL.
  The crate still appends the database name as a positional argument,
  which `mysqldump` reads as another database in the list. That
  reading comes from the `mysqldump` documentation, not from a live
  run here.
- Schema-qualified table names such as `public.users` in PostgreSQL
  `include_tables`. They are passed through as `--table=` values,
  which `pg_dump` documents, but no live server was here to prove it.
- `exclude_tables_data` combined with `do_not_dump_data`. The crate
  runs only the schema pass in that case, which follows from the
  flags, but no live MySQL server was here to prove it.

## License

MIT
