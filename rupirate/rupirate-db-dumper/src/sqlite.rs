use crate::compressor::{compressor_label, Compressor};
use crate::runner::{
    escape_like_pattern, run_capture, run_passes_to_bytes, run_passes_to_file,
    run_passes_to_string, Pass,
};
use crate::url::percent_decode;
use crate::validate::{check_no_nul, validate_names, validate_table_selection};
use crate::{DbDumperError, Dumper};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// SQLite
// ---------------------------------------------------------------------------

/// The `.dump` argument for one table. The pattern is single-quoted
/// so table names with spaces work (unquoted, the CLI splits the
/// pattern and silently dumps nothing), LIKE-escaped so `%`/`_`
/// match literally, and embedded single quotes are doubled.
fn dump_table_arg(table: &str) -> String {
    format!(".dump '{}'", escape_like_pattern(table).replace('\'', "''"))
}

/// Dumps a SQLite database with the `sqlite3` CLI (`.dump`).
///
/// `Debug` is implemented by hand because the dumper can hold a
/// compressor, which is shown as its program and extension.
pub struct SqliteDumper {
    binary: String,
    database: PathBuf,
    extra_args: Vec<String>,
    include_tables: Vec<String>,
    exclude_tables: Vec<String>,
    compressor: Option<Arc<dyn Compressor>>,
    timeout: Option<std::time::Duration>,
}

impl Clone for SqliteDumper {
    fn clone(&self) -> Self {
        Self {
            binary: self.binary.clone(),
            database: self.database.clone(),
            extra_args: self.extra_args.clone(),
            include_tables: self.include_tables.clone(),
            exclude_tables: self.exclude_tables.clone(),
            compressor: self.compressor.clone(),
            timeout: self.timeout,
        }
    }
}

impl fmt::Debug for SqliteDumper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqliteDumper")
            .field("binary", &self.binary)
            .field("database", &self.database)
            .field("extra_args", &self.extra_args)
            .field("include_tables", &self.include_tables)
            .field("exclude_tables", &self.exclude_tables)
            .field("compressor", &compressor_label(&self.compressor))
            .finish()
    }
}

impl SqliteDumper {
    /// Create a dumper for the database file at `database`.
    pub fn new(database: impl Into<PathBuf>) -> Self {
        Self {
            binary: "sqlite3".to_string(),
            database: database.into(),
            extra_args: Vec::new(),
            timeout: None,
            include_tables: Vec::new(),
            exclude_tables: Vec::new(),
            compressor: None,
        }
    }

    /// Create a dumper with no database set yet. Call `set_db_name` before
    /// dumping; dumping without a database path is an error.
    pub fn create() -> Self {
        Self::new(PathBuf::new())
    }

    /// The database file path currently set.
    pub fn database_path(&self) -> &Path {
        &self.database
    }

    /// Set the database file path, for use after `create()`.
    pub fn set_db_name(mut self, database: impl Into<PathBuf>) -> Self {
        self.database = database.into();
        self
    }

    /// Take the database file path from a `sqlite:` URL, for example
    /// `sqlite:///tmp/shop.db` or `sqlite:shop.db`.
    pub fn set_database_url(mut self, url: &str) -> Result<Self, DbDumperError> {
        let rest = url
            .strip_prefix("sqlite:")
            .or_else(|| url.strip_prefix("sqlite3:"))
            .ok_or_else(|| {
                DbDumperError::InvalidArgument(
                    "unsupported database URL scheme; expected sqlite: or sqlite3:".to_string(),
                )
            })?;
        let path = rest.strip_prefix("//").unwrap_or(rest);
        if path.is_empty() {
            return Err(DbDumperError::InvalidArgument(
                "sqlite database URL has no file path".to_string(),
            ));
        }
        self.database = PathBuf::from(percent_decode(path)?);
        Ok(self)
    }

    /// Override the `sqlite3` binary path.
    pub fn binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = binary.into();
        self
    }

    /// Override the `sqlite3` binary path. Kept for compatibility with
    /// the earlier name; `binary()` does the same thing.
    #[deprecated(since = "0.2.0", note = "use `binary()` instead")]
    pub fn sqlite_binary(self, binary: impl Into<String>) -> Self {
        self.binary(binary)
    }

    /// Use the `sqlite3` binary from the directory `dir`, for a binary
    /// installed in a non-default location.
    pub fn set_dump_binary_path(mut self, dir: impl AsRef<Path>) -> Self {
        self.binary = dir.as_ref().join("sqlite3").display().to_string();
        self
    }

    /// Extra raw option for the `sqlite3` CLI, for example `-batch`.
    /// Extra options go before the database path, as the `sqlite3` CLI
    /// requires. They are passed as literal argv items, never through a
    /// shell, but they are passed through untouched, so only pass options
    /// you trust.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    /// Dump only these tables, with `.dump <table>` per table.
    pub fn include_tables(mut self, tables: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.include_tables
            .extend(tables.into_iter().map(|t| t.into()));
        self
    }

    /// Dump only the tables in a comma-separated list, for example
    /// `"users, orders"`.
    pub fn include_tables_csv(mut self, tables: &str) -> Self {
        self.include_tables
            .extend(crate::validate::parse_csv(tables));
        self
    }

    /// Dump every table except these. This lists the tables in the
    /// database and runs one `.dump <table>` per remaining table, so
    /// internal `sqlite_%` tables are not included in the dump.
    pub fn exclude_tables(mut self, tables: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.exclude_tables
            .extend(tables.into_iter().map(|t| t.into()));
        self
    }

    /// Exclude the tables in a comma-separated list, for example
    /// `"cache, sessions"`.
    pub fn exclude_tables_csv(mut self, tables: &str) -> Self {
        self.exclude_tables
            .extend(crate::validate::parse_csv(tables));
        self
    }

    /// Kill the dump tool if a single pass runs longer than
    /// `timeout`. Without this, a hung tool hangs the dump
    /// forever. The error is [`DbDumperError::Timeout`].
    pub fn timeout(mut self, timeout: std::time::Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Pipe the dump through a compressor when writing to a file, for
    /// example `GzipCompressor`. The compressor binary must be
    /// installed. The file extension is not added automatically: pass a
    /// path ending in `.gz` or `.bz2` yourself. `dump_to_string` is not
    /// compressed.
    pub fn use_compressor(mut self, compressor: impl Compressor + 'static) -> Self {
        self.compressor = Some(Arc::new(compressor));
        self
    }

    fn validate(&self) -> Result<(), DbDumperError> {
        if self.database.as_os_str().is_empty() {
            return Err(DbDumperError::InvalidArgument(
                "database path must not be empty".to_string(),
            ));
        }
        crate::validate::validate_binary(&self.binary)?;
        // The sqlite3 CLI silently creates a missing database file
        // and dumps an empty database, so a typo'd path would
        // produce a successful empty backup. Refuse instead.
        if !self.database.is_file() {
            return Err(DbDumperError::InvalidArgument(format!(
                "sqlite database file {} does not exist",
                self.database.display()
            )));
        }
        for arg in &self.extra_args {
            check_no_nul(arg, "extra argument")?;
        }
        validate_table_selection(&self.include_tables, &self.exclude_tables)?;
        validate_names(self.include_tables.iter().map(|s| s.as_str()), "table name")?;
        validate_names(self.exclude_tables.iter().map(|s| s.as_str()), "table name")?;
        // `.dump 'a''b'` silently matches nothing in the sqlite3 CLI,
        // so a quote in a selected name would produce a partial dump
        // that looks successful. Fail closed.
        for table in self.include_tables.iter().chain(&self.exclude_tables) {
            if table.contains('\'') {
                return Err(DbDumperError::InvalidArgument(format!(
                    "table name {table:?} contains a single quote, which the sqlite3 .dump command cannot name exactly"
                )));
            }
        }
        Ok(())
    }

    /// The database path as a single argv item. A relative path starting
    /// with `-` is prefixed with `./` so the `sqlite3` CLI does not read
    /// it as an option.
    fn database_arg(&self) -> String {
        let display = self.database.display().to_string();
        // A leading `-` would be read as an option and a leading
        // `file:` as a SQLite URI (which can name another database
        // or carry mode parameters); `./` forces a literal path.
        if display.starts_with('-')
            || display.len() >= 5 && display[..5].eq_ignore_ascii_case("file:")
        {
            format!("./{display}")
        } else {
            display
        }
    }

    /// The unfiltered `.dump` command, or the first `.dump <table>`
    /// command when a table selection is set. The dump itself runs one
    /// `.dump` command per selected table; see `passes()`.
    fn args(&self) -> Vec<String> {
        let mut args = self.extra_args.clone();
        args.push(self.database_arg());
        if self.include_tables.is_empty() {
            args.push(".dump".to_string());
        } else {
            args.push(dump_table_arg(&self.include_tables[0]));
        }
        args
    }

    fn pass(&self) -> Pass {
        Pass {
            binary: self.binary.clone(),
            args: self.args(),
            envs: Vec::new(),
            timeout: self.timeout,
        }
    }

    fn list_tables(&self) -> Result<Vec<String>, DbDumperError> {
        // hex(name): a table name may contain newlines or leading
        // spaces, which line-based parsing would corrupt into fake
        // table names.
        let sql = "SELECT hex(name) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name;";
        let pass = Pass {
            binary: self.binary.clone(),
            args: vec![self.database_arg(), sql.to_string()],
            envs: Vec::new(),
            timeout: self.timeout,
        };
        let bytes = run_capture(&pass)?;
        let mut tables: Vec<String> = Vec::new();
        for line in String::from_utf8_lossy(&bytes).lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let raw: Option<Vec<u8>> = (0..line.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(line.get(i..i + 2)?, 16).ok())
                .collect();
            let name = raw
                .and_then(|raw| String::from_utf8(raw).ok())
                .ok_or_else(|| {
                    DbDumperError::InvalidArgument(
                        "database contains a table name that is not valid UTF-8".to_string(),
                    )
                })?;
            tables.push(name);
        }
        // Table names come from the database file, which may be
        // hostile: a name with control characters must never reach
        // the sqlite3 CLI as part of a dot command.
        for table in &tables {
            if table.contains('\'') {
                return Err(DbDumperError::InvalidArgument(
                    "database contains a table name with a single quote, which the sqlite3 .dump command cannot name exactly; refusing a partial dump".to_string(),
                ));
            }
            if table.chars().any(|c| c.is_control()) {
                return Err(DbDumperError::InvalidArgument(
                    "database contains a table name with control characters".to_string(),
                ));
            }
        }
        Ok(tables)
    }

    /// The passes this dump runs: one pass normally, one `.dump <table>`
    /// pass per selected table when `include_tables` or `exclude_tables`
    /// is set. A table name is passed as one `.dump <pattern>` argument:
    /// the `sqlite3` CLI runs each trailing argument as a separate
    /// statement, so a table name as its own argument would be read as
    /// SQL and fail.
    fn passes(&self) -> Result<Vec<Pass>, DbDumperError> {
        if !self.include_tables.is_empty() {
            return Ok(self
                .include_tables
                .iter()
                .map(|table| self.dump_table_pass(table))
                .collect());
        }
        if self.exclude_tables.is_empty() {
            return Ok(vec![self.pass()]);
        }
        let remaining: Vec<String> = self
            .list_tables()?
            .into_iter()
            .filter(|table| !self.exclude_tables.contains(table))
            .collect();
        if remaining.is_empty() {
            return Err(DbDumperError::InvalidArgument(
                "exclude_tables leaves no tables to dump; refusing an empty dump".to_string(),
            ));
        }
        Ok(remaining
            .iter()
            .map(|table| self.dump_table_pass(table))
            .collect())
    }

    fn dump_table_pass(&self, table: &str) -> Pass {
        let mut args = self.extra_args.clone();
        args.push(self.database_arg());
        args.push(dump_table_arg(table));
        Pass {
            binary: self.binary.clone(),
            args,
            envs: Vec::new(),
            timeout: self.timeout,
        }
    }

    /// Validate the settings and build the dump command without running
    /// it, for inspection or for running it yourself. When a table
    /// selection is set the dump runs one command per table; this returns
    /// the first one.
    pub fn dump_command(&self) -> Result<Command, DbDumperError> {
        self.validate()?;
        let pass = self.pass();
        let mut cmd = Command::new(&pass.binary);
        cmd.args(&pass.args);
        Ok(cmd)
    }
}

impl Dumper for SqliteDumper {
    fn command_line(&self) -> Vec<String> {
        let mut cmd = vec![self.binary.clone()];
        cmd.extend(self.args());
        cmd
    }

    fn dump_to_string(&self) -> Result<String, DbDumperError> {
        self.validate()?;
        run_passes_to_string(&self.passes()?)
    }

    fn dump_to_bytes(&self) -> Result<Vec<u8>, DbDumperError> {
        self.validate()?;
        run_passes_to_bytes(&self.passes()?)
    }

    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
        run_passes_to_file(
            &self.passes()?,
            path.as_ref(),
            false,
            self.compressor.as_deref(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_command_line_is_dump_command() {
        let cmd = SqliteDumper::new("/tmp/test.db").command_line();
        assert_eq!(
            cmd,
            vec![
                "sqlite3".to_string(),
                "/tmp/test.db".to_string(),
                ".dump".to_string()
            ]
        );
    }

    #[test]
    fn sqlite_table_selection() {
        let cmd = SqliteDumper::new("/tmp/test.db")
            .include_tables(["users", "orders"])
            .command_line();
        assert_eq!(cmd[2], ".dump 'users'");
        let dumper = SqliteDumper::new("/tmp/ignored.db")
            .set_database_url("sqlite:///tmp/shop.db")
            .unwrap();
        assert_eq!(dumper.database, PathBuf::from("/tmp/shop.db"));
        let relative = SqliteDumper::new("/tmp/ignored.db")
            .set_database_url("sqlite:shop.db")
            .unwrap();
        assert_eq!(relative.database, PathBuf::from("shop.db"));
    }

    #[test]
    fn sqlite_like_pattern_escaping() {
        assert_eq!(escape_like_pattern("user_data"), "user\\_data");
        assert_eq!(escape_like_pattern("100%"), "100\\%");
        assert_eq!(escape_like_pattern("a\\b"), "a\\\\b");
        assert_eq!(escape_like_pattern("plain"), "plain");
    }

    #[test]
    fn sqlite_dash_path_is_not_read_as_option() {
        let cmd = SqliteDumper::new("-weird.db").command_line();
        assert_eq!(cmd[1], "./-weird.db");
    }

    #[test]
    fn sqlite_dump_of_a_real_database() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-db-dumper-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.db");
        let status = Command::new("sqlite3")
            .arg(&db)
            .arg("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO users VALUES (1, 'Ada');")
            .status();
        if status.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let sql = SqliteDumper::new(&db).dump_to_string().unwrap();
        assert!(sql.contains("CREATE TABLE users"));
        assert!(sql.contains("Ada"));

        let out = dir.join("dump.sql");
        SqliteDumper::new(&db).dump_to_file(&out).unwrap();
        assert!(std::fs::read_to_string(&out).unwrap().contains("Ada"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_sqlite_quote_and_newline_table_names_fail_closed() {
        let dir = std::env::temp_dir().join("rupirate-db-dumper-sqlite-hostile-names");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.db");
        let status = Command::new("sqlite3").arg(&db)
            .arg("CREATE TABLE \"a'b\" (id INTEGER); INSERT INTO \"a'b\" VALUES (1); CREATE TABLE ok (id INTEGER);")
            .status();
        if status.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        // Including a quote-named table silently dumped nothing before.
        assert!(SqliteDumper::new(&db)
            .include_tables(vec!["a'b".to_string()])
            .dump_to_string()
            .is_err());
        // Excluding the only other table must not silently drop a'b either.
        assert!(SqliteDumper::new(&db)
            .exclude_tables(vec!["ok".to_string()])
            .dump_to_string()
            .is_err());
        // Excluding everything is an error, not an empty successful dump.
        let db2 = dir.join("test2.db");
        let _ = Command::new("sqlite3")
            .arg(&db2)
            .arg("CREATE TABLE only (id INTEGER);")
            .status();
        assert!(SqliteDumper::new(&db2)
            .exclude_tables(vec!["only".to_string()])
            .dump_to_string()
            .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_sqlite_file_uri_path_is_treated_as_literal() {
        let dumper = SqliteDumper::new("file:victim.db?mode=rw");
        assert_eq!(dumper.database_arg(), "./file:victim.db?mode=rw");
    }
}
