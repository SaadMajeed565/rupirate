use crate::compressor::{compressor_label, Compressor};
use crate::runner::{
    check_append_compressor, run_passes_to_bytes, run_passes_to_file, strip_auto_increment,
    write_bytes_to_file, Pass,
};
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
// MySQL
// ---------------------------------------------------------------------------

/// Dumps a MySQL or MariaDB database with `mysqldump`.
///
/// `Debug` is implemented by hand so the password is never printed:
/// a derived `Debug` would show the cleartext password.
pub struct MysqlDumper {
    binary: String,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    password: Option<String>,
    database: String,
    socket: Option<String>,
    extra_args: Vec<String>,
    include_tables: Vec<String>,
    exclude_tables: Vec<String>,
    exclude_tables_data: Vec<String>,
    skip_auto_increment: bool,
    include_routines: bool,
    column_statistics: bool,
    no_create_tables: bool,
    no_data: bool,
    append_mode: bool,
    single_transaction: bool,
    compressor: Option<Arc<dyn Compressor>>,
    timeout: Option<std::time::Duration>,
}

impl Clone for MysqlDumper {
    fn clone(&self) -> Self {
        Self {
            binary: self.binary.clone(),
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            password: self.password.clone(),
            database: self.database.clone(),
            socket: self.socket.clone(),
            extra_args: self.extra_args.clone(),
            include_tables: self.include_tables.clone(),
            exclude_tables: self.exclude_tables.clone(),
            exclude_tables_data: self.exclude_tables_data.clone(),
            skip_auto_increment: self.skip_auto_increment,
            include_routines: self.include_routines,
            column_statistics: self.column_statistics,
            no_create_tables: self.no_create_tables,
            no_data: self.no_data,
            append_mode: self.append_mode,
            single_transaction: self.single_transaction,
            compressor: self.compressor.clone(),
            timeout: self.timeout,
        }
    }
}

impl fmt::Debug for MysqlDumper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MysqlDumper")
            .field("binary", &self.binary)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("database", &self.database)
            .field("socket", &self.socket)
            .field("extra_args", &self.extra_args)
            .field("include_tables", &self.include_tables)
            .field("exclude_tables", &self.exclude_tables)
            .field("exclude_tables_data", &self.exclude_tables_data)
            .field("skip_auto_increment", &self.skip_auto_increment)
            .field("include_routines", &self.include_routines)
            .field("column_statistics", &self.column_statistics)
            .field("no_create_tables", &self.no_create_tables)
            .field("no_data", &self.no_data)
            .field("append_mode", &self.append_mode)
            .field("single_transaction", &self.single_transaction)
            .field("compressor", &compressor_label(&self.compressor))
            .finish()
    }
}

impl MysqlDumper {
    /// Create a dumper for `database`.
    pub fn new(database: impl Into<String>) -> Self {
        Self {
            binary: "mysqldump".to_string(),
            host: None,
            port: None,
            username: None,
            password: None,
            database: database.into(),
            socket: None,
            extra_args: Vec::new(),
            timeout: None,
            include_tables: Vec::new(),
            exclude_tables: Vec::new(),
            exclude_tables_data: Vec::new(),
            skip_auto_increment: false,
            include_routines: false,
            column_statistics: true,
            no_create_tables: false,
            no_data: false,
            append_mode: false,
            single_transaction: true,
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

    /// Override the `mysqldump` binary path.
    pub fn binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = binary.into();
        self
    }

    /// Use the `mysqldump` binary from the directory `dir`, for a binary
    /// installed in a non-default location.
    pub fn set_dump_binary_path(mut self, dir: impl AsRef<Path>) -> Self {
        self.binary = dir.as_ref().join("mysqldump").display().to_string();
        self
    }

    /// Database host.
    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    /// Database port.
    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Socket file to connect through, added as `--socket=`.
    pub fn socket(mut self, socket: impl Into<String>) -> Self {
        self.socket = Some(socket.into());
        self
    }

    /// Username to connect as.
    pub fn username(mut self, username: impl Into<String>) -> Self {
        self.username = Some(username.into());
        self
    }

    /// Password to connect with. Passed via `MYSQL_PWD` rather than the
    /// command line, so it does not show up in process listings.
    pub fn password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }

    /// Take host, port, username, password and database from a
    /// `mysql://` or `mariadb://` URL, for example
    /// `mysql://backup:s3cret@db.example.com:3306/shop`. Parts already
    /// set on the builder are replaced. A query string is refused, so connection options in it are never silently dropped.
    pub fn set_database_url(mut self, url: &str) -> Result<Self, DbDumperError> {
        let parsed = parse_database_url(url, &["mysql", "mariadb"])?;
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

    /// Extra raw argument for `mysqldump`. Arguments are passed as
    /// literal argv items, never through a shell, but they are passed
    /// through untouched, so only pass options you trust.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    /// Dump only these tables.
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

    /// Dump every table except these, using `--ignore-table`.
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

    /// Dump the structure of these tables but not their data, for
    /// example log tables. This runs two dump passes, a schema pass and
    /// a data pass, so it is not one consistent snapshot: avoid schema
    /// changes while the dump runs. It cannot be combined with
    /// `exclude_tables` entries for the same table, and when
    /// `include_tables` is set the tables must be part of it.
    pub fn exclude_tables_data(
        mut self,
        tables: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.exclude_tables_data
            .extend(tables.into_iter().map(|t| t.into()));
        self
    }

    /// Dump the structure of the tables in a comma-separated list but
    /// not their data.
    pub fn exclude_tables_data_csv(mut self, tables: &str) -> Self {
        self.exclude_tables_data
            .extend(crate::validate::parse_csv(tables));
        self
    }

    /// Remove the `AUTO_INCREMENT=<n>` table option from `CREATE TABLE`
    /// statements. Row values are left unchanged.
    pub fn skip_auto_increment(mut self) -> Self {
        self.skip_auto_increment = true;
        self
    }

    /// Keep `AUTO_INCREMENT` table options in the dump, undoing a
    /// previous `skip_auto_increment`.
    pub fn do_not_skip_auto_increment(mut self) -> Self {
        self.skip_auto_increment = false;
        self
    }

    /// Include stored procedures and functions with `--routines`.
    /// Routines are not included by default.
    pub fn include_routines(mut self) -> Self {
        self.include_routines = true;
        self
    }

    /// Pass `--column-statistics=0`, for a `mysqldump` 8 binary dumping
    /// from an older MySQL server (5.7 and below) that has no
    /// `column_statistics` table.
    pub fn do_not_use_column_statistics(mut self) -> Self {
        self.column_statistics = false;
        self
    }

    /// Do not write `CREATE TABLE` statements, with `--no-create-info`.
    pub fn do_not_create_tables(mut self) -> Self {
        self.no_create_tables = true;
        self
    }

    /// Do not write row data, with `--no-data`.
    pub fn do_not_dump_data(mut self) -> Self {
        self.no_data = true;
        self
    }

    /// Append to the dump file in `dump_to_file` instead of overwriting
    /// it. Useful for two-step dumps, for example a schema dump followed
    /// by a data-only dump of some tables. Cannot be combined with a
    /// compressor.
    pub fn use_append_mode(mut self) -> Self {
        self.append_mode = true;
        self
    }

    /// Do not wrap the dump in a single transaction: drop the default
    /// `--single-transaction` flag.
    pub fn dont_use_single_transaction(mut self) -> Self {
        self.single_transaction = false;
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
        check_no_nul_many([
            (self.binary.as_str(), "binary path"),
            (self.host.as_deref().unwrap_or(""), "host"),
            (self.username.as_deref().unwrap_or(""), "username"),
            (self.password.as_deref().unwrap_or(""), "password"),
            (self.socket.as_deref().unwrap_or(""), "socket"),
        ])?;
        for arg in &self.extra_args {
            check_no_nul(arg, "extra argument")?;
        }
        validate_table_selection(&self.include_tables, &self.exclude_tables)?;
        validate_names(self.include_tables.iter().map(|s| s.as_str()), "table name")?;
        validate_names(self.exclude_tables.iter().map(|s| s.as_str()), "table name")?;
        validate_names(
            self.exclude_tables_data.iter().map(|s| s.as_str()),
            "table name",
        )?;
        if !self.exclude_tables_data.is_empty() {
            if self
                .exclude_tables
                .iter()
                .any(|t| self.exclude_tables_data.contains(t))
            {
                return Err(DbDumperError::InvalidArgument(
                    "a table cannot be in both exclude_tables and exclude_tables_data".to_string(),
                ));
            }
            if !self.include_tables.is_empty()
                && self
                    .exclude_tables_data
                    .iter()
                    .any(|t| !self.include_tables.contains(t))
            {
                return Err(DbDumperError::InvalidArgument(
                    "exclude_tables_data entries must be part of include_tables when include_tables is set"
                        .to_string(),
                ));
            }
        }
        Ok(())
    }

    fn envs(&self) -> Vec<(String, String)> {
        match &self.password {
            Some(password) => vec![("MYSQL_PWD".to_string(), password.clone())],
            None => Vec::new(),
        }
    }

    fn base_args(
        &self,
        no_data: bool,
        no_create_info: bool,
        ignore_tables: &[String],
    ) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(host) = &self.host {
            args.push(format!("--host={host}"));
        }
        if let Some(port) = self.port {
            args.push(format!("--port={port}"));
        }
        if let Some(socket) = &self.socket {
            args.push(format!("--socket={socket}"));
        }
        if let Some(user) = &self.username {
            args.push(format!("--user={user}"));
        }
        if self.single_transaction {
            args.push("--single-transaction".to_string());
        }
        if !self.column_statistics {
            args.push("--column-statistics=0".to_string());
        }
        if no_create_info {
            args.push("--no-create-info".to_string());
        }
        if no_data {
            args.push("--no-data".to_string());
        }
        if self.include_routines {
            args.push("--routines".to_string());
        }
        args.extend(self.extra_args.iter().cloned());
        for table in ignore_tables {
            args.push(format!("--ignore-table={}.{}", self.database, table));
        }
        args.push(self.database.clone());
        args.extend(self.include_tables.iter().cloned());
        args
    }

    /// The passes this dump runs. Normally one pass; two passes when
    /// `exclude_tables_data` is set and data is being dumped: a schema
    /// pass (`--no-data`) and a data pass (`--no-create-info`, ignoring
    /// the data-excluded tables).
    fn passes(&self) -> Vec<Pass> {
        if self.exclude_tables_data.is_empty() || self.no_data {
            return vec![Pass {
                binary: self.binary.clone(),
                args: self.base_args(self.no_data, self.no_create_tables, &self.exclude_tables),
                envs: self.envs(),
                timeout: self.timeout,
            }];
        }
        let schema = self.base_args(true, self.no_create_tables, &self.exclude_tables);
        let mut data_ignore = self.exclude_tables.clone();
        data_ignore.extend(self.exclude_tables_data.iter().cloned());
        let data = self.base_args(false, true, &data_ignore);
        vec![
            Pass {
                binary: self.binary.clone(),
                args: schema,
                envs: self.envs(),
                timeout: self.timeout,
            },
            Pass {
                binary: self.binary.clone(),
                args: data,
                envs: self.envs(),
                timeout: self.timeout,
            },
        ]
    }

    /// Validate the settings and build the dump command without running
    /// it, for inspection or for running it yourself. The password is
    /// set on the command as the `MYSQL_PWD` environment variable, never
    /// as an argument. When the dump runs two passes, this is the first
    /// (schema) pass.
    pub fn dump_command(&self) -> Result<Command, DbDumperError> {
        self.validate()?;
        let pass = &self.passes()[0];
        let mut cmd = Command::new(&pass.binary);
        cmd.args(&pass.args);
        cmd.envs(pass.envs.iter().cloned());
        Ok(cmd)
    }
}

impl Dumper for MysqlDumper {
    fn command_line(&self) -> Vec<String> {
        let mut cmd = vec![self.binary.clone()];
        cmd.extend(self.passes()[0].args.iter().cloned());
        cmd
    }

    fn dump_to_string(&self) -> Result<String, DbDumperError> {
        self.validate()?;
        let bytes = run_passes_to_bytes(&self.passes())?;
        let bytes = if self.skip_auto_increment {
            strip_auto_increment(&bytes)
        } else {
            bytes
        };
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn dump_to_bytes(&self) -> Result<Vec<u8>, DbDumperError> {
        self.validate()?;
        let bytes = run_passes_to_bytes(&self.passes())?;
        Ok(if self.skip_auto_increment {
            strip_auto_increment(&bytes)
        } else {
            bytes
        })
    }

    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
        // Reject append+compressor before spawning anything: the
        // buffered path below would otherwise run the dump first.
        check_append_compressor(self.append_mode, self.compressor.as_deref())?;
        let path = path.as_ref();
        if self.skip_auto_increment {
            let bytes = strip_auto_increment(&run_passes_to_bytes(&self.passes())?);
            write_bytes_to_file(&bytes, path, self.append_mode, self.compressor.as_deref())?;
            return Ok(path.to_path_buf());
        }
        run_passes_to_file(
            &self.passes(),
            path,
            self.append_mode,
            self.compressor.as_deref(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MongoDumper, PostgresDumper, SqliteDumper};

    #[test]
    fn mysql_command_line_includes_options() {
        let cmd = MysqlDumper::new("app_db")
            .host("db.example.com")
            .port(3307)
            .username("root")
            .command_line();
        assert_eq!(cmd[0], "mysqldump");
        assert!(cmd.contains(&"--host=db.example.com".to_string()));
        assert!(cmd.contains(&"--port=3307".to_string()));
        assert!(cmd.contains(&"--user=root".to_string()));
        assert!(cmd.contains(&"--single-transaction".to_string()));
        assert_eq!(cmd.last().unwrap(), "app_db");
        assert!(!cmd.iter().any(|a| a.contains("secret")));
    }

    #[test]
    fn mysql_routines_are_opt_in() {
        let plain = MysqlDumper::new("app_db").command_line();
        assert!(!plain.contains(&"--routines".to_string()));
        let with_routines = MysqlDumper::new("app_db").include_routines().command_line();
        assert!(with_routines.contains(&"--routines".to_string()));
    }

    #[test]
    fn mysql_table_selection_args() {
        let included = MysqlDumper::new("shop")
            .include_tables(["users", "orders"])
            .command_line();
        assert_eq!(included.last().unwrap(), "orders");
        assert!(included.contains(&"shop".to_string()));
        assert!(included.contains(&"users".to_string()));

        let excluded = MysqlDumper::new("shop")
            .exclude_tables(["cache", "sessions"])
            .command_line();
        assert!(excluded.contains(&"--ignore-table=shop.cache".to_string()));
        assert!(excluded.contains(&"--ignore-table=shop.sessions".to_string()));
        assert_eq!(excluded.last().unwrap(), "shop");

        let csv = MysqlDumper::new("shop")
            .include_tables_csv("users, orders ,")
            .command_line();
        assert!(csv.contains(&"users".to_string()));
        assert!(csv.contains(&"orders".to_string()));
    }

    #[test]
    fn mysql_exclude_tables_data_uses_two_passes() {
        let dumper = MysqlDumper::new("shop").exclude_tables_data(["logs"]);
        let passes = dumper.passes();
        assert_eq!(passes.len(), 2);
        assert!(passes[0].args.contains(&"--no-data".to_string()));
        assert!(!passes[0]
            .args
            .contains(&"--ignore-table=shop.logs".to_string()));
        assert!(passes[1].args.contains(&"--no-create-info".to_string()));
        assert!(passes[1]
            .args
            .contains(&"--ignore-table=shop.logs".to_string()));
        // The first pass is what command_line shows.
        assert!(dumper.command_line().contains(&"--no-data".to_string()));
    }

    #[test]
    fn mysql_flag_options() {
        let cmd = MysqlDumper::new("shop")
            .do_not_use_column_statistics()
            .do_not_create_tables()
            .do_not_dump_data()
            .dont_use_single_transaction()
            .socket("/var/run/mysqld/mysqld.sock")
            .command_line();
        assert!(cmd.contains(&"--column-statistics=0".to_string()));
        assert!(cmd.contains(&"--no-create-info".to_string()));
        assert!(cmd.contains(&"--no-data".to_string()));
        assert!(!cmd.contains(&"--single-transaction".to_string()));
        assert!(cmd.contains(&"--socket=/var/run/mysqld/mysqld.sock".to_string()));
    }

    #[test]
    fn mysql_database_url_parsing() {
        let dumper = MysqlDumper::new("ignored")
            .set_database_url("mysql://backup:p%40ss@db.example.com:3307/shop")
            .unwrap();
        assert_eq!(dumper.host.as_deref(), Some("db.example.com"));
        assert_eq!(dumper.port, Some(3307));
        assert_eq!(dumper.username.as_deref(), Some("backup"));
        assert_eq!(dumper.password.as_deref(), Some("p@ss"));
        assert_eq!(dumper.database, "shop");
        let cmd = dumper.command_line();
        assert!(cmd.contains(&"--host=db.example.com".to_string()));
        assert!(!cmd.iter().any(|a| a.contains("p@ss")));
    }

    #[test]
    fn database_url_errors() {
        assert!(MysqlDumper::new("x")
            .set_database_url("postgres://u:p@h/db")
            .is_err());
        assert!(MysqlDumper::new("x").set_database_url("not-a-url").is_err());
        assert!(MysqlDumper::new("x")
            .set_database_url("mysql://u:p@h:99999/db")
            .is_err());
        assert!(MysqlDumper::new("x")
            .set_database_url("mysql://u:p%zz@h/db")
            .is_err());
    }

    #[test]
    fn validation_rejects_option_like_names() {
        let err = MysqlDumper::new("--all-databases")
            .binary("no-such-binary")
            .dump_to_string()
            .unwrap_err();
        assert!(
            matches!(err, DbDumperError::InvalidArgument(_)),
            "expected InvalidArgument, got {err:?}"
        );
        let err = MysqlDumper::new("shop")
            .include_tables(["--help"])
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let err = PostgresDumper::new("").dump_to_string().unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
    }

    #[test]
    fn validation_rejects_nul_bytes() {
        let err = MysqlDumper::new("sh\0op").dump_to_string().unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let err = MysqlDumper::new("shop")
            .password("a\0b")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let err = MysqlDumper::new("shop")
            .arg("a\0b")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let err = MysqlDumper::new("shop")
            .binary("my\0sql")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
    }

    #[test]
    fn validation_rejects_conflicting_table_selection() {
        let err = MysqlDumper::new("shop")
            .include_tables(["users"])
            .exclude_tables(["logs"])
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let err = MysqlDumper::new("shop")
            .exclude_tables(["logs"])
            .exclude_tables_data(["logs"])
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let err = MysqlDumper::new("shop")
            .include_tables(["users"])
            .exclude_tables_data(["logs"])
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
    }

    #[test]
    fn dump_command_validates_before_running() {
        let cmd = MysqlDumper::new("shop")
            .host("db.example.com")
            .password("hunter2")
            .dump_command()
            .unwrap();
        assert_eq!(cmd.get_program(), "mysqldump");
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"--host=db.example.com".to_string()));
        assert!(!args.iter().any(|a| a.contains("hunter2")));
        assert_eq!(
            cmd.get_envs().find(|(k, _)| *k == "MYSQL_PWD").unwrap().1,
            Some(std::ffi::OsStr::new("hunter2"))
        );
        assert!(MysqlDumper::new("--all-databases").dump_command().is_err());
    }

    #[test]
    fn missing_binary_reports_binary_not_found() {
        let err = MysqlDumper::new("db")
            .binary("definitely-not-mysqldump-xyz")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::BinaryNotFound(_)));
        let err = PostgresDumper::new("db")
            .binary("definitely-not-pg-dump-xyz")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::BinaryNotFound(_)));
        let err = MongoDumper::new("db")
            .binary("definitely-not-mongodump-xyz")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::BinaryNotFound(_)));
    }

    #[test]
    fn debug_output_redacts_passwords() {
        let mysql = MysqlDumper::new("app").password("hunter2").username("root");
        let debug = format!("{mysql:?}");
        assert!(
            !debug.contains("hunter2"),
            "MysqlDumper Debug leaked: {debug}"
        );
        let pg = PostgresDumper::new("app").password("hunter2");
        let debug = format!("{pg:?}");
        assert!(
            !debug.contains("hunter2"),
            "PostgresDumper Debug leaked: {debug}"
        );
        let mongo = MongoDumper::new("app").password("hunter2");
        let debug = format!("{mongo:?}");
        assert!(
            !debug.contains("hunter2"),
            "MongoDumper Debug leaked: {debug}"
        );
    }

    #[test]
    fn set_dump_binary_path_joins_the_tool_name() {
        let mysql = MysqlDumper::new("shop").set_dump_binary_path("/opt/mysql/bin");
        assert_eq!(mysql.binary, "/opt/mysql/bin/mysqldump");
        let pg = PostgresDumper::new("shop").set_dump_binary_path("/opt/pg/bin");
        assert_eq!(pg.command_line()[0], "/opt/pg/bin/pg_dump");
        let sqlite = SqliteDumper::new("/tmp/x.db").set_dump_binary_path("/opt/bin");
        assert_eq!(sqlite.command_line()[0], "/opt/bin/sqlite3");
        let mongo = MongoDumper::new("shop").set_dump_binary_path("/opt/bin");
        assert_eq!(mongo.command_line()[0], "/opt/bin/mongodump");
    }
}
