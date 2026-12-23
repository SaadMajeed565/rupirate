use crate::compressor::{compressor_label, Compressor};
use crate::runner::{run_passes_to_bytes, run_passes_to_file, run_passes_to_string, Pass};
use crate::url::parse_database_url;
use crate::validate::{
    check_no_nul, check_no_nul_many, validate_name, validate_names, validate_table_selection,
};
use crate::{DbDumperError, Dumper};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// PostgreSQL
// ---------------------------------------------------------------------------

/// Dumps a PostgreSQL database with `pg_dump`.
///
/// `Debug` is implemented by hand so the password is never printed:
/// a derived `Debug` would show the cleartext password.
pub struct PostgresDumper {
    binary: String,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    password: Option<String>,
    database: String,
    extra_args: Vec<String>,
    include_tables: Vec<String>,
    exclude_tables: Vec<String>,
    use_inserts: bool,
    no_create_tables: bool,
    no_data: bool,
    compressor: Option<Arc<dyn Compressor>>,
    timeout: Option<std::time::Duration>,
}

impl Clone for PostgresDumper {
    fn clone(&self) -> Self {
        Self {
            binary: self.binary.clone(),
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            password: self.password.clone(),
            database: self.database.clone(),
            extra_args: self.extra_args.clone(),
            include_tables: self.include_tables.clone(),
            exclude_tables: self.exclude_tables.clone(),
            use_inserts: self.use_inserts,
            no_create_tables: self.no_create_tables,
            no_data: self.no_data,
            compressor: self.compressor.clone(),
            timeout: self.timeout,
        }
    }
}

impl fmt::Debug for PostgresDumper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PostgresDumper")
            .field("binary", &self.binary)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("database", &self.database)
            .field("extra_args", &self.extra_args)
            .field("include_tables", &self.include_tables)
            .field("exclude_tables", &self.exclude_tables)
            .field("use_inserts", &self.use_inserts)
            .field("no_create_tables", &self.no_create_tables)
            .field("no_data", &self.no_data)
            .field("compressor", &compressor_label(&self.compressor))
            .finish()
    }
}

impl PostgresDumper {
    /// Create a dumper for `database`.
    pub fn new(database: impl Into<String>) -> Self {
        Self {
            binary: "pg_dump".to_string(),
            host: None,
            port: None,
            username: None,
            password: None,
            database: database.into(),
            extra_args: Vec::new(),
            timeout: None,
            include_tables: Vec::new(),
            exclude_tables: Vec::new(),
            use_inserts: false,
            no_create_tables: false,
            no_data: false,
            compressor: None,
        }
    }

    /// Create a dumper with no database set yet. Call `set_db_name` before
    /// dumping; dumping without a database name is an error.
    pub fn create() -> Self {
        Self::new(String::new())
    }

    /// The database name currently set.
    pub fn database(&self) -> &str {
        &self.database
    }

    /// Set the database name, for use after `create()`.
    pub fn set_db_name(mut self, database: impl Into<String>) -> Self {
        self.database = database.into();
        self
    }

    /// Override the `pg_dump` binary path.
    pub fn binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = binary.into();
        self
    }

    /// Use the `pg_dump` binary from the directory `dir`, for a binary
    /// installed in a non-default location.
    pub fn set_dump_binary_path(mut self, dir: impl AsRef<Path>) -> Self {
        self.binary = dir.as_ref().join("pg_dump").display().to_string();
        self
    }

    /// Database host. Set it to a socket directory to connect through a
    /// Unix socket.
    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    /// Database port.
    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Username to connect as.
    pub fn username(mut self, username: impl Into<String>) -> Self {
        self.username = Some(username.into());
        self
    }

    /// Password to connect with. Passed via `PGPASSWORD`, so it does not
    /// show up in process listings.
    pub fn password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }

    /// Take host, port, username, password and database from a
    /// `postgres://` or `postgresql://` URL, for example
    /// `postgres://backup:s3cret@db.example.com:5432/shop`. Parts already
    /// set on the builder are replaced. A query string is refused, so connection options in it are never silently dropped.
    pub fn set_database_url(mut self, url: &str) -> Result<Self, DbDumperError> {
        let parsed = parse_database_url(url, &["postgres", "postgresql"])?;
        if let Some(host) = parsed.host {
            self.host = Some(host);
        }
        if let Some(port) = parsed.port {
            self.port = Some(port);
        }
        if let Some(username) = parsed.username {
            self.username = Some(username);
        }
        if let Some(password) = parsed.password {
            self.password = Some(password);
        }
        if let Some(database) = parsed.database {
            self.database = database;
        }
        Ok(self)
    }

    /// Extra raw argument for `pg_dump`. Arguments are passed as
    /// literal argv items, never through a shell, but they are passed
    /// through untouched, so only pass options you trust.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    /// Dump only these tables, with `--table=` per table.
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

    /// Dump every table except these, with `--exclude-table=` per table.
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

    /// Dump data as `INSERT` commands instead of `COPY`, with
    /// `--inserts`.
    pub fn use_inserts(mut self) -> Self {
        self.use_inserts = true;
        self
    }

    /// Dump data only, with `--data-only`: no `CREATE TABLE` statements.
    pub fn do_not_create_tables(mut self) -> Self {
        self.no_create_tables = true;
        self
    }

    /// Dump the schema only, with `--schema-only`: no row data.
    pub fn do_not_dump_data(mut self) -> Self {
        self.no_data = true;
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
        crate::validate::validate_binary(&self.binary)?;
        crate::validate::validate_port(self.port)?;
        validate_name(&self.database, "database name")?;
        // pg_dump reads a positional database argument containing
        // spaces/`=` as a conninfo string and `://` as a connection
        // URI: either would redirect the dump (and PGPASSWORD) to
        // another server. A database name is a name, not a DSN.
        if self.database.chars().any(|c| c.is_whitespace())
            || self.database.contains('=')
            || self.database.contains("://")
        {
            return Err(DbDumperError::InvalidArgument(format!(
                "database name {:?} must not contain whitespace, '=', or '://'; pg_dump would read it as a connection string",
                self.database
            )));
        }
        // --table values are patterns: `*`, `?` and `[...]` would
        // match tables beyond the one named.
        for table in self.include_tables.iter().chain(&self.exclude_tables) {
            if table.contains(['*', '?', '[', ']']) {
                return Err(DbDumperError::InvalidArgument(format!(
                    "table name {table:?} contains pattern characters pg_dump would treat as wildcards"
                )));
            }
        }
        check_no_nul_many([
            (self.binary.as_str(), "binary path"),
            (self.host.as_deref().unwrap_or(""), "host"),
            (self.username.as_deref().unwrap_or(""), "username"),
            (self.password.as_deref().unwrap_or(""), "password"),
        ])?;
        for arg in &self.extra_args {
            check_no_nul(arg, "extra argument")?;
        }
        validate_table_selection(&self.include_tables, &self.exclude_tables)?;
        validate_names(self.include_tables.iter().map(|s| s.as_str()), "table name")?;
        validate_names(self.exclude_tables.iter().map(|s| s.as_str()), "table name")?;
        Ok(())
    }

    fn envs(&self) -> Vec<(String, String)> {
        match &self.password {
            Some(password) => vec![("PGPASSWORD".to_string(), password.clone())],
            None => Vec::new(),
        }
    }

    fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(host) = &self.host {
            args.push(format!("--host={host}"));
        }
        if let Some(port) = self.port {
            args.push(format!("--port={port}"));
        }
        if let Some(user) = &self.username {
            args.push(format!("--username={user}"));
        }
        if self.use_inserts {
            args.push("--inserts".to_string());
        }
        if self.no_create_tables {
            args.push("--data-only".to_string());
        }
        if self.no_data {
            args.push("--schema-only".to_string());
        }
        args.extend(self.extra_args.iter().cloned());
        for table in &self.include_tables {
            args.push(format!("--table={table}"));
        }
        for table in &self.exclude_tables {
            args.push(format!("--exclude-table={table}"));
        }
        args.push(self.database.clone());
        args
    }

    fn pass(&self) -> Pass {
        Pass {
            binary: self.binary.clone(),
            args: self.args(),
            envs: self.envs(),
            timeout: self.timeout,
        }
    }

    /// Validate the settings and build the dump command without running
    /// it, for inspection or for running it yourself. The password is
    /// set on the command as the `PGPASSWORD` environment variable, never
    /// as an argument.
    pub fn dump_command(&self) -> Result<Command, DbDumperError> {
        self.validate()?;
        let pass = self.pass();
        let mut cmd = Command::new(&pass.binary);
        cmd.args(&pass.args);
        cmd.envs(pass.envs.iter().cloned());
        Ok(cmd)
    }
}

impl Dumper for PostgresDumper {
    fn command_line(&self) -> Vec<String> {
        let mut cmd = vec![self.binary.clone()];
        cmd.extend(self.args());
        cmd
    }

    fn dump_to_string(&self) -> Result<String, DbDumperError> {
        self.validate()?;
        run_passes_to_string(std::slice::from_ref(&self.pass()))
    }

    fn dump_to_bytes(&self) -> Result<Vec<u8>, DbDumperError> {
        self.validate()?;
        run_passes_to_bytes(std::slice::from_ref(&self.pass()))
    }

    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
        run_passes_to_file(
            std::slice::from_ref(&self.pass()),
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
    fn postgres_command_line_includes_options() {
        let cmd = PostgresDumper::new("app_db")
            .host("db.example.com")
            .username("postgres")
            .arg("--no-owner")
            .command_line();
        assert_eq!(cmd[0], "pg_dump");
        assert!(cmd.contains(&"--host=db.example.com".to_string()));
        assert!(cmd.contains(&"--username=postgres".to_string()));
        assert!(cmd.contains(&"--no-owner".to_string()));
        assert_eq!(cmd.last().unwrap(), "app_db");
    }

    #[test]
    fn postgres_table_selection_and_flags() {
        let cmd = PostgresDumper::new("shop")
            .include_tables(["users"])
            .use_inserts()
            .command_line();
        assert!(cmd.contains(&"--table=users".to_string()));
        assert!(cmd.contains(&"--inserts".to_string()));

        let cmd = PostgresDumper::new("shop")
            .exclude_tables(["cache"])
            .do_not_create_tables()
            .do_not_dump_data()
            .command_line();
        assert!(cmd.contains(&"--exclude-table=cache".to_string()));
        assert!(cmd.contains(&"--data-only".to_string()));
        assert!(cmd.contains(&"--schema-only".to_string()));

        let dumper = PostgresDumper::new("ignored")
            .set_database_url("postgres://pg:s3cret@db.example.com/shop")
            .unwrap();
        assert_eq!(dumper.database, "shop");
        assert_eq!(dumper.username.as_deref(), Some("pg"));
    }
}
