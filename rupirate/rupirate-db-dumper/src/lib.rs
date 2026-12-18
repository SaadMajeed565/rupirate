//! Dump MySQL, PostgreSQL, SQLite and MongoDB databases via their CLI tools.
//!
//! Each dumper builds the right command line for its database's native
//! tool (`mysqldump`, `pg_dump`, `sqlite3`, `mongodump`), with configurable
//! binary paths, table selection, and optional compression, and either
//! returns the dump as a string or writes it to a file. The tools themselves
//! are not bundled: they must be installed on the machine running the dump,
//! exactly like Spatie's DB Dumper package, which this crate is inspired by.
//! It is not affiliated with Spatie or Laravel.
//!
//! Passwords are never passed on the command line for MySQL and PostgreSQL:
//! they go through the `MYSQL_PWD` and `PGPASSWORD` environment variables,
//! so they do not show up in process listings. MongoDB's `mongodump` offers
//! no environment variable for the password, so it is passed as
//! `--password=` and is redacted from `command_line()` and `Debug` output.
//!
//! ```rust
//! use rupirate_db_dumper::{SqliteDumper, Dumper};
//!
//! let dumper = SqliteDumper::new("/tmp/example.db")
//!     .binary("sqlite3");
//! // let sql = dumper.dump_to_string().unwrap();
//! ```

mod compressor;
mod error;
mod mongo;
mod mysql;
mod postgres;
mod runner;
mod sqlite;
mod url;
mod validate;

pub use compressor::{Bzip2Compressor, Compressor, GzipCompressor, ZstdCompressor};
pub use error::DbDumperError;
pub use mongo::MongoDumper;
pub use mysql::MysqlDumper;
pub use postgres::PostgresDumper;
pub use sqlite::SqliteDumper;

use std::path::{Path, PathBuf};

/// Common behaviour of all database dumpers.
pub trait Dumper {
    /// The command line of the first pass that will run (binary first),
    /// for inspection and testing. It never executes anything. When a dump
    /// runs more than one pass, only the first pass is shown. Passwords
    /// are never included.
    fn command_line(&self) -> Vec<String>;
    /// Run the dump and return its output as a string. Non-UTF8 bytes in
    /// the dump are replaced, as a dump returned as a `String` cannot hold
    /// them; use `dump_to_file` when the bytes must be exact.
    fn dump_to_string(&self) -> Result<String, DbDumperError>;
    /// Run the dump and return its exact bytes. This is the right
    /// method for binary dumps (the MongoDB BSON archive); for the
    /// SQL dumpers it returns the same bytes `dump_to_string`
    /// converts lossily. The default implementation goes through
    /// `dump_to_string`; every dumper in this crate overrides it
    /// with the exact bytes.
    fn dump_to_bytes(&self) -> Result<Vec<u8>, DbDumperError> {
        Ok(self.dump_to_string()?.into_bytes())
    }
    /// Run the dump and write its output to `path`, creating parent
    /// directories as needed. On failure no file is left behind: the dump
    /// is written to a temporary file first and renamed on success, unless
    /// append mode is on. Returns the path written to.
    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError>;
}
