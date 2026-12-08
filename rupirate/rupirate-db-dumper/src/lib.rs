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
//!     .sqlite_binary("sqlite3");
//! // let sql = dumper.dump_to_string().unwrap();
//! ```

use std::ffi::OsString;
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use thiserror::Error;

/// Errors that can occur while dumping a database.
#[derive(Debug, Error)]
pub enum DbDumperError {
    /// The dump binary could not be found or started.
    #[error("dump binary not found or not executable: {0}")]
    BinaryNotFound(String),
    /// The dump tool ran but exited with a non-zero status.
    #[error("dump failed with status {status}: {stderr}")]
    CommandFailed {
        /// The process exit status.
        status: std::process::ExitStatus,
        /// Anything the tool wrote to stderr.
        stderr: String,
    },
    /// A setting is invalid: an empty or option-like database or table
    /// name, a bad database URL, or two settings that conflict.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// A plain I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// A compressor the dump output is piped through before it is written to a
/// file, following the upstream design: `program` is the compression
/// executable, `args` are its literal arguments, and `extension` is the
/// file extension the compressed output uses, without the dot. The
/// extension is not added to the output path automatically.
pub trait Compressor: Send + Sync {
    /// The compression executable, for example `gzip`.
    fn program(&self) -> PathBuf;
    /// Literal arguments for the compressor. Empty by default.
    fn args(&self) -> Vec<OsString> {
        Vec::new()
    }
    /// The extension for compressed output, for example `gz`.
    fn extension(&self) -> &str;
}

/// Compress a dump with the `gzip` binary. The `gzip` executable must be
/// installed on the machine running the dump.
#[derive(Debug, Clone, Copy, Default)]
pub struct GzipCompressor;

impl Compressor for GzipCompressor {
    fn program(&self) -> PathBuf {
        "gzip".into()
    }

    fn extension(&self) -> &str {
        "gz"
    }
}

/// Compress a dump with the `bzip2` binary. The `bzip2` executable must be
/// installed on the machine running the dump.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bzip2Compressor;

impl Compressor for Bzip2Compressor {
    fn program(&self) -> PathBuf {
        "bzip2".into()
    }

    fn extension(&self) -> &str {
        "bz2"
    }
}

fn compressor_label(compressor: &Option<Arc<dyn Compressor>>) -> Option<String> {
    compressor
        .as_ref()
        .map(|c| format!("{} (. {})", c.program().display(), c.extension()))
}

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
    /// Run the dump and write its output to `path`, creating parent
    /// directories as needed. On failure no file is left behind: the dump
    /// is written to a temporary file first and renamed on success, unless
    /// append mode is on. Returns the path written to.
    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError>;
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

fn check_no_nul(value: &str, what: &str) -> Result<(), DbDumperError> {
    if value.contains('\0') {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} must not contain NUL bytes"
        )));
    }
    Ok(())
}

fn check_no_nul_many<'a>(
    values: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<(), DbDumperError> {
    for (value, what) in values {
        check_no_nul(value, what)?;
    }
    Ok(())
}

/// Validate a database or table name that is passed to a dump tool as a
/// bare positional argument. Such a name must not be empty, must not start
/// with `-` (the tool would read it as an option: a database named
/// `--all-databases` would dump every database), and must not contain
/// control characters. Spaces are allowed: arguments are passed as
/// separate argv items, never through a shell.
fn validate_name(value: &str, what: &str) -> Result<(), DbDumperError> {
    if value.is_empty() {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} must not be empty"
        )));
    }
    if value.starts_with('-') {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} {value:?} starts with '-', which the dump tool would read as an option"
        )));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(DbDumperError::InvalidArgument(format!(
            "{what} {value:?} contains control characters"
        )));
    }
    Ok(())
}

fn validate_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
    what: &str,
) -> Result<(), DbDumperError> {
    for name in names {
        validate_name(name, what)?;
    }
    Ok(())
}

/// `include_tables` and `exclude_tables` cannot be combined: upstream
/// refuses the combination too.
fn validate_table_selection(
    include_tables: &[String],
    exclude_tables: &[String],
) -> Result<(), DbDumperError> {
    if !include_tables.is_empty() && !exclude_tables.is_empty() {
        return Err(DbDumperError::InvalidArgument(
            "include_tables and exclude_tables cannot both be set; clear one before using the other"
                .to_string(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Database URLs
// ---------------------------------------------------------------------------

fn hex_val(byte: u8) -> Result<u8, DbDumperError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(DbDumperError::InvalidArgument(format!(
            "bad percent escape '%{}' in database URL",
            byte as char
        ))),
    }
}

fn percent_decode(input: &str) -> Result<String, DbDumperError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(DbDumperError::InvalidArgument(
                    "truncated percent escape in database URL".to_string(),
                ));
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| {
        DbDumperError::InvalidArgument(
            "database URL part is not valid UTF-8 after percent-decoding".to_string(),
        )
    })
}

struct ParsedUrl {
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    password: Option<String>,
    database: Option<String>,
}

fn parse_host_port(hostport: &str) -> Result<(Option<String>, Option<u16>), DbDumperError> {
    if hostport.is_empty() {
        return Ok((None, None));
    }
    if let Some(rest) = hostport.strip_prefix('[') {
        let (host, after) = rest.split_once(']').ok_or_else(|| {
            DbDumperError::InvalidArgument(format!("bad IPv6 host {hostport:?} in database URL"))
        })?;
        let port = match after.strip_prefix(':') {
            Some(port) => Some(parse_port(port)?),
            None => {
                if after.is_empty() {
                    None
                } else {
                    return Err(DbDumperError::InvalidArgument(format!(
                        "bad host {hostport:?} in database URL"
                    )));
                }
            }
        };
        return Ok((Some(host.to_string()), port));
    }
    match hostport.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            Ok((Some(host.to_string()), Some(parse_port(port)?)))
        }
        Some((_, port)) if !port.is_empty() => Err(DbDumperError::InvalidArgument(format!(
            "bad port {port:?} in database URL"
        ))),
        Some((host, "")) => Err(DbDumperError::InvalidArgument(format!(
            "bad host {host:?} in database URL: trailing ':' with no port"
        ))),
        _ => Ok((Some(hostport.to_string()), None)),
    }
}

fn parse_port(port: &str) -> Result<u16, DbDumperError> {
    port.parse::<u16>()
        .map_err(|_| DbDumperError::InvalidArgument(format!("bad port {port:?} in database URL")))
}

/// Parse `scheme://[user[:password]@]host[:port]/database`. A query string
/// after the database name is ignored.
fn parse_database_url(url: &str, schemes: &[&str]) -> Result<ParsedUrl, DbDumperError> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| {
        DbDumperError::InvalidArgument(format!(
            "database URL {url:?} has no '://'; expected one of {}",
            schemes.join(", ")
        ))
    })?;
    if !schemes.contains(&scheme) {
        return Err(DbDumperError::InvalidArgument(format!(
            "unsupported database URL scheme {scheme:?}; expected one of {}",
            schemes.join(", ")
        )));
    }
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, Some(path)),
        None => (rest, None),
    };
    let (userinfo, hostport) = match authority.rfind('@') {
        Some(index) => (&authority[..index], &authority[index + 1..]),
        None => ("", authority),
    };
    let (username, password) = match userinfo.split_once(':') {
        Some((user, pass)) => (Some(percent_decode(user)?), Some(percent_decode(pass)?)),
        None if userinfo.is_empty() => (None, None),
        None => (Some(percent_decode(userinfo)?), None),
    };
    let (host, port) = parse_host_port(hostport)?;
    let database = match path {
        Some(path) => {
            let name = path.split('?').next().unwrap_or("");
            if name.is_empty() {
                None
            } else {
                Some(percent_decode(name)?)
            }
        }
        None => None,
    };
    Ok(ParsedUrl {
        host,
        port,
        username,
        password,
        database,
    })
}

// ---------------------------------------------------------------------------
// Running dump tools
// ---------------------------------------------------------------------------

/// One dump-tool invocation: binary, literal arguments, and extra
/// environment variables (used for passwords).
struct Pass {
    binary: String,
    args: Vec<String>,
    envs: Vec<(String, String)>,
}

fn spawn_pass(pass: &Pass) -> Result<Child, DbDumperError> {
    Command::new(&pass.binary)
        .args(&pass.args)
        .envs(pass.envs.iter().cloned())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => DbDumperError::BinaryNotFound(pass.binary.clone()),
            _ => DbDumperError::Io(e),
        })
}

fn command_failed(status: std::process::ExitStatus, stderr: Vec<u8>) -> DbDumperError {
    DbDumperError::CommandFailed {
        status,
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    }
}

/// Run one pass and capture its stdout bytes.
fn run_capture(pass: &Pass) -> Result<Vec<u8>, DbDumperError> {
    let output = Command::new(&pass.binary)
        .args(&pass.args)
        .envs(pass.envs.iter().cloned())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => DbDumperError::BinaryNotFound(pass.binary.clone()),
            _ => DbDumperError::Io(e),
        })?;
    if !output.status.success() {
        return Err(command_failed(output.status, output.stderr));
    }
    Ok(output.stdout)
}

fn run_passes_to_bytes(passes: &[Pass]) -> Result<Vec<u8>, DbDumperError> {
    let mut out = Vec::new();
    for pass in passes {
        out.extend(run_capture(pass)?);
    }
    Ok(out)
}

fn run_passes_to_string(passes: &[Pass]) -> Result<String, DbDumperError> {
    Ok(String::from_utf8_lossy(&run_passes_to_bytes(passes)?).into_owned())
}

fn temp_path_for(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(format!(".tmp-{}", std::process::id()));
    path.with_file_name(name)
}

/// Copy one pass's stdout into `writer`, draining its stderr on a thread
/// so a chatty tool cannot deadlock on a full stderr pipe.
fn run_one_pass_to_writer(pass: &Pass, writer: &mut File) -> Result<(), DbDumperError> {
    let mut child = spawn_pass(pass)?;
    let mut stdout = child.stdout.take().expect("stdout was piped");
    let mut stderr = child.stderr.take().expect("stderr was piped");
    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let copy = io::copy(&mut stdout, writer);
    if let Err(e) = copy {
        let _ = child.kill();
        let _ = child.wait();
        return Err(DbDumperError::Io(e));
    }
    let status = child.wait()?;
    let stderr_bytes = stderr_handle.join().unwrap_or_default();
    if !status.success() {
        return Err(command_failed(status, stderr_bytes));
    }
    Ok(())
}

/// Pipe every pass through one compressor process into `file`. The
/// compressor's stdout is drained on a thread while the passes feed its
/// stdin, so neither pipe can deadlock.
fn run_passes_through_compressor(
    passes: &[Pass],
    compressor: &dyn Compressor,
    mut file: File,
) -> Result<(), DbDumperError> {
    let program = compressor.program();
    let mut comp = Command::new(&program)
        .args(compressor.args())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                DbDumperError::BinaryNotFound(program.display().to_string())
            }
            _ => DbDumperError::Io(e),
        })?;
    let mut comp_stdin = comp.stdin.take().expect("stdin was piped");
    let mut comp_stdout = comp.stdout.take().expect("stdout was piped");
    let mut comp_stderr = comp.stderr.take().expect("stderr was piped");
    let result = thread::scope(|scope| {
        let comp_stderr_handle = scope.spawn(|| {
            let mut buf = Vec::new();
            let _ = comp_stderr.read_to_end(&mut buf);
            buf
        });
        let comp_stdout_handle = scope.spawn(|| io::copy(&mut comp_stdout, &mut file));
        let mut pass_result: Result<(), DbDumperError> = Ok(());
        for pass in passes {
            let mut child = match spawn_pass(pass) {
                Ok(child) => child,
                Err(e) => {
                    pass_result = Err(e);
                    break;
                }
            };
            let mut stdout = child.stdout.take().expect("stdout was piped");
            let mut stderr = child.stderr.take().expect("stderr was piped");
            let stderr_handle = scope.spawn(move || {
                let mut buf = Vec::new();
                let _ = stderr.read_to_end(&mut buf);
                buf
            });
            if let Err(e) = io::copy(&mut stdout, &mut comp_stdin) {
                let _ = child.kill();
                let _ = child.wait();
                pass_result = Err(DbDumperError::Io(e));
                break;
            }
            let status = match child.wait() {
                Ok(status) => status,
                Err(e) => {
                    pass_result = Err(DbDumperError::Io(e));
                    break;
                }
            };
            let stderr_bytes = stderr_handle.join().unwrap_or_default();
            if !status.success() {
                pass_result = Err(command_failed(status, stderr_bytes));
                break;
            }
        }
        drop(comp_stdin);
        let copy_result = comp_stdout_handle
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("compressor output thread failed")));
        let comp_stderr_bytes = comp_stderr_handle.join().unwrap_or_default();
        let comp_status = comp.wait();
        pass_result?;
        copy_result?;
        match comp_status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(command_failed(status, comp_stderr_bytes)),
            Err(e) => Err(DbDumperError::Io(e)),
        }
    });
    result
}

/// Write already-built bytes to `path`, optionally through a compressor.
/// Used when the dump was buffered first (the `skip_auto_increment` path).
fn write_bytes_to_file(
    bytes: &[u8],
    path: &Path,
    append: bool,
    compressor: Option<&dyn Compressor>,
) -> Result<(), DbDumperError> {
    if append && compressor.is_some() {
        return Err(DbDumperError::InvalidArgument(
            "append mode cannot be combined with a compressor: appending compressed bytes to an existing compressed file is not a valid dump"
                .to_string(),
        ));
    }
    let file = if append {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?
    } else {
        let tmp = temp_path_for(path);
        let result = (|| -> Result<(), DbDumperError> {
            let file = File::create(&tmp)?;
            write_bytes_to_open_file(bytes, file, compressor)?;
            std::fs::rename(&tmp, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return result;
    };
    write_bytes_to_open_file(bytes, file, compressor)
}

fn write_bytes_to_open_file(
    bytes: &[u8],
    mut file: File,
    compressor: Option<&dyn Compressor>,
) -> Result<(), DbDumperError> {
    match compressor {
        None => {
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        }
        Some(comp) => {
            let program = comp.program();
            let mut child = Command::new(&program)
                .args(comp.args())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| match e.kind() {
                    std::io::ErrorKind::NotFound => {
                        DbDumperError::BinaryNotFound(program.display().to_string())
                    }
                    _ => DbDumperError::Io(e),
                })?;
            let mut stdin = child.stdin.take().expect("stdin was piped");
            let mut stdout = child.stdout.take().expect("stdout was piped");
            let mut stderr = child.stderr.take().expect("stderr was piped");
            let stderr_handle = thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = stderr.read_to_end(&mut buf);
                buf
            });
            let copy_handle = thread::spawn(move || io::copy(&mut stdout, &mut file));
            let write_result = stdin.write_all(bytes).and_then(|()| stdin.flush());
            drop(stdin);
            let copy_result = copy_handle
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("compressor output thread failed")));
            let stderr_bytes = stderr_handle.join().unwrap_or_default();
            let status = child.wait()?;
            write_result?;
            copy_result?;
            if !status.success() {
                return Err(command_failed(status, stderr_bytes));
            }
            Ok(())
        }
    }
}

/// Run every pass, streaming stdout straight to `path`. Parent directories
/// are created. Unless `append` is set, the dump goes to a temporary file
/// in the same directory and is renamed on success, so a failed dump
/// leaves no file behind.
fn run_passes_to_file(
    passes: &[Pass],
    path: &Path,
    append: bool,
    compressor: Option<&dyn Compressor>,
) -> Result<PathBuf, DbDumperError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if append && compressor.is_some() {
        return Err(DbDumperError::InvalidArgument(
            "append mode cannot be combined with a compressor: appending compressed bytes to an existing compressed file is not a valid dump"
                .to_string(),
        ));
    }
    if append {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        return run_passes_to_open_file(passes, file, compressor).map(|()| path.to_path_buf());
    }
    let tmp = temp_path_for(path);
    let result = run_passes_to_open_file(passes, File::create(&tmp)?, compressor);
    match result {
        Ok(()) => {
            std::fs::rename(&tmp, path)?;
            Ok(path.to_path_buf())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn run_passes_to_open_file(
    passes: &[Pass],
    mut file: File,
    compressor: Option<&dyn Compressor>,
) -> Result<(), DbDumperError> {
    match compressor {
        None => {
            for pass in passes {
                run_one_pass_to_writer(pass, &mut file)?;
            }
            file.sync_all()?;
            Ok(())
        }
        Some(comp) => run_passes_through_compressor(passes, comp, file),
    }
}

/// Escape a table name for use as a `.dump` pattern: the `sqlite3` CLI
/// matches the argument with `LIKE`, so `%`, `_` and `\` in a name would
/// otherwise match other tables.
fn escape_like_pattern(table: &str) -> String {
    let mut out = String::with_capacity(table.len());
    for c in table.chars() {
        if c == '%' || c == '_' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Remove ` AUTO_INCREMENT=<digits>` table options from a dump, at the
/// byte level so non-UTF8 dump content is left untouched.
fn strip_auto_increment(bytes: &[u8]) -> Vec<u8> {
    const NEEDLE: &[u8] = b" AUTO_INCREMENT=";
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(NEEDLE) {
            let mut j = i + NEEDLE.len();
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + NEEDLE.len() {
                i = j;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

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
    /// set on the builder are replaced. A query string is ignored.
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
        self.include_tables.extend(
            tables
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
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
        self.exclude_tables.extend(
            tables
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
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
        self.exclude_tables_data.extend(
            tables
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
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
            },
            Pass {
                binary: self.binary.clone(),
                args: data,
                envs: self.envs(),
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

    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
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
    /// set on the builder are replaced. A query string is ignored.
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
        self.include_tables.extend(
            tables
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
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
        self.exclude_tables.extend(
            tables
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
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
        validate_name(&self.database, "database name")?;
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

// ---------------------------------------------------------------------------
// SQLite
// ---------------------------------------------------------------------------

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
                DbDumperError::InvalidArgument(format!(
                    "unsupported database URL scheme in {url:?}; expected sqlite: or sqlite3:"
                ))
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
        self.include_tables.extend(
            tables
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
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
        self.exclude_tables.extend(
            tables
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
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
        check_no_nul(&self.binary, "binary path")?;
        for arg in &self.extra_args {
            check_no_nul(arg, "extra argument")?;
        }
        validate_table_selection(&self.include_tables, &self.exclude_tables)?;
        validate_names(self.include_tables.iter().map(|s| s.as_str()), "table name")?;
        validate_names(self.exclude_tables.iter().map(|s| s.as_str()), "table name")?;
        Ok(())
    }

    /// The database path as a single argv item. A relative path starting
    /// with `-` is prefixed with `./` so the `sqlite3` CLI does not read
    /// it as an option.
    fn database_arg(&self) -> String {
        let display = self.database.display().to_string();
        if display.starts_with('-') {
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
            args.push(format!(
                ".dump {}",
                escape_like_pattern(&self.include_tables[0])
            ));
        }
        args
    }

    fn pass(&self) -> Pass {
        Pass {
            binary: self.binary.clone(),
            args: self.args(),
            envs: Vec::new(),
        }
    }

    fn list_tables(&self) -> Result<Vec<String>, DbDumperError> {
        let sql = "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name;";
        let pass = Pass {
            binary: self.binary.clone(),
            args: vec![self.database_arg(), sql.to_string()],
            envs: Vec::new(),
        };
        let bytes = run_capture(&pass)?;
        Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect())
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
        Ok(remaining
            .iter()
            .map(|table| self.dump_table_pass(table))
            .collect())
    }

    fn dump_table_pass(&self, table: &str) -> Pass {
        let mut args = self.extra_args.clone();
        args.push(self.database_arg());
        args.push(format!(".dump {}", escape_like_pattern(table)));
        Pass {
            binary: self.binary.clone(),
            args,
            envs: Vec::new(),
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

// ---------------------------------------------------------------------------
// MongoDB
// ---------------------------------------------------------------------------

/// Dumps a MongoDB database with `mongodump`.
///
/// `Debug` is implemented by hand so the password is never printed:
/// a derived `Debug` would show the cleartext password.
///
/// `mongodump` offers no environment variable for the password, so the
/// password is passed as a `--password=` argument. It is redacted from
/// `command_line()` and `Debug` output, but it is visible to anyone who
/// can read the process list while the dump runs. Prefer a connection
/// URI with credentials only on a machine you trust, or a user whose
/// password is only used for backups.
#[derive(Clone)]
pub struct MongoDumper {
    binary: String,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    password: Option<String>,
    database: String,
    collection: Option<String>,
    authentication_database: Option<String>,
    uri: Option<String>,
    gzip: bool,
    extra_args: Vec<String>,
}

impl fmt::Debug for MongoDumper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MongoDumper")
            .field("binary", &self.binary)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("database", &self.database)
            .field("collection", &self.collection)
            .field("authentication_database", &self.authentication_database)
            .field("uri", &self.uri)
            .field("gzip", &self.gzip)
            .field("extra_args", &self.extra_args)
            .finish()
    }
}

impl MongoDumper {
    /// Create a dumper for `database`.
    pub fn new(database: impl Into<String>) -> Self {
        Self {
            binary: "mongodump".to_string(),
            host: None,
            port: None,
            username: None,
            password: None,
            database: database.into(),
            collection: None,
            authentication_database: None,
            uri: None,
            gzip: false,
            extra_args: Vec::new(),
        }
    }

    /// Create a dumper with no database set yet. Call `set_db_name` before
    /// dumping; dumping without a database name is an error, unless a
    /// connection URI is set.
    pub fn create() -> Self {
        Self::new(String::new())
    }

    /// Set the database name, for use after `create()`.
    pub fn set_db_name(mut self, database: impl Into<String>) -> Self {
        self.database = database.into();
        self
    }

    /// Override the `mongodump` binary path.
    pub fn binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = binary.into();
        self
    }

    /// Use the `mongodump` binary from the directory `dir`, for a binary
    /// installed in a non-default location.
    pub fn set_dump_binary_path(mut self, dir: impl AsRef<Path>) -> Self {
        self.binary = dir.as_ref().join("mongodump").display().to_string();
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

    /// Username to connect as.
    pub fn username(mut self, username: impl Into<String>) -> Self {
        self.username = Some(username.into());
        self
    }

    /// Password to connect with. Passed as `--password=` because
    /// `mongodump` offers no environment variable for it; see the struct
    /// documentation for the process-list warning.
    pub fn password(mut self, password: impl Into<String>) -> Self {
        self.password = Some(password.into());
        self
    }

    /// Dump only this collection.
    pub fn collection(mut self, collection: impl Into<String>) -> Self {
        self.collection = Some(collection.into());
        self
    }

    /// Database to authenticate against, with
    /// `--authenticationDatabase=`.
    pub fn authentication_database(mut self, database: impl Into<String>) -> Self {
        self.authentication_database = Some(database.into());
        self
    }

    /// Connect with a full `mongodb://` or `mongodb+srv://` URI instead
    /// of the separate host, port, username, password and database
    /// settings. When a URI is set, those settings must not be set too:
    /// `mongodump` rejects the combination, and so does this crate.
    pub fn uri(mut self, uri: impl Into<String>) -> Self {
        self.uri = Some(uri.into());
        self
    }

    /// Take the connection URI from a `mongodb://` or `mongodb+srv://`
    /// URL. Same as `uri()`, but it validates the scheme.
    pub fn set_database_url(mut self, url: &str) -> Result<Self, DbDumperError> {
        if !(url.starts_with("mongodb://") || url.starts_with("mongodb+srv://")) {
            return Err(DbDumperError::InvalidArgument(format!(
                "unsupported database URL scheme in {url:?}; expected mongodb:// or mongodb+srv://"
            )));
        }
        self.uri = Some(url.to_string());
        Ok(self)
    }

    /// Compress the archive with `--gzip`.
    pub fn gzip(mut self) -> Self {
        self.gzip = true;
        self
    }

    /// Extra raw argument for `mongodump`. Arguments are passed as
    /// literal argv items, never through a shell, but they are passed
    /// through untouched, so only pass options you trust.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    fn validate(&self) -> Result<(), DbDumperError> {
        check_no_nul_many([
            (self.binary.as_str(), "binary path"),
            (self.host.as_deref().unwrap_or(""), "host"),
            (self.username.as_deref().unwrap_or(""), "username"),
            (self.password.as_deref().unwrap_or(""), "password"),
            (self.collection.as_deref().unwrap_or(""), "collection"),
            (
                self.authentication_database.as_deref().unwrap_or(""),
                "authentication database",
            ),
            (self.uri.as_deref().unwrap_or(""), "URI"),
        ])?;
        for arg in &self.extra_args {
            check_no_nul(arg, "extra argument")?;
        }
        if let Some(_uri) = &self.uri {
            if self.host.is_some()
                || self.port.is_some()
                || self.username.is_some()
                || self.password.is_some()
                || !self.database.is_empty()
            {
                return Err(DbDumperError::InvalidArgument(
                    "a connection URI cannot be combined with host, port, username, password or database settings"
                        .to_string(),
                ));
            }
            Ok(())
        } else {
            validate_name(&self.database, "database name")
        }
    }

    /// The `mongodump` arguments. `archive` is `Some(path)` for a file
    /// dump (`--archive=<path>`), `None` for a stdout dump (`--archive`
    /// with no value). When `redact` is set the password argument shows
    /// `[redacted]` instead of the real password.
    fn args(&self, archive: Option<&str>, redact: bool) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(uri) = &self.uri {
            args.push(format!("--uri={uri}"));
        } else {
            if let Some(host) = &self.host {
                args.push(format!("--host={host}"));
            }
            if let Some(port) = self.port {
                args.push(format!("--port={port}"));
            }
            if let Some(user) = &self.username {
                args.push(format!("--username={user}"));
            }
            if let Some(password) = &self.password {
                if redact {
                    args.push("--password=[redacted]".to_string());
                } else {
                    args.push(format!("--password={password}"));
                }
            }
            args.push(format!("--db={}", self.database));
        }
        if let Some(collection) = &self.collection {
            args.push(format!("--collection={collection}"));
        }
        if let Some(auth_db) = &self.authentication_database {
            args.push(format!("--authenticationDatabase={auth_db}"));
        }
        if self.gzip {
            args.push("--gzip".to_string());
        }
        args.extend(self.extra_args.iter().cloned());
        match archive {
            Some(path) => args.push(format!("--archive={path}")),
            None => args.push("--archive".to_string()),
        }
        args
    }

    fn pass(&self, archive: Option<&str>) -> Pass {
        Pass {
            binary: self.binary.clone(),
            args: self.args(archive, false),
            envs: Vec::new(),
        }
    }

    /// Validate the settings and build the dump command without running
    /// it, for inspection or for running it yourself. The password is
    /// shown as `[redacted]`; the returned command holds the real one.
    pub fn dump_command(&self) -> Result<Command, DbDumperError> {
        self.validate()?;
        let pass = self.pass(None);
        let mut cmd = Command::new(&pass.binary);
        cmd.args(&pass.args);
        Ok(cmd)
    }

    /// Run the dump and write the BSON archive to a directory in
    /// `mongodump`'s native `--out` layout (one `.bson` file per
    /// collection), instead of a single archive file. Returns the
    /// directory path. The directory is created by `mongodump` itself.
    pub fn dump_to_directory(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut args = self.args(None, false);
        args.pop();
        args.push("--out".to_string());
        args.push(path.display().to_string());
        let pass = Pass {
            binary: self.binary.clone(),
            args,
            envs: Vec::new(),
        };
        run_capture(&pass)?;
        Ok(path.to_path_buf())
    }
}

impl Dumper for MongoDumper {
    fn command_line(&self) -> Vec<String> {
        let mut cmd = vec![self.binary.clone()];
        cmd.extend(self.args(None, true));
        cmd
    }

    fn dump_to_string(&self) -> Result<String, DbDumperError> {
        self.validate()?;
        let bytes = run_capture(&self.pass(None))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn dump_to_file(&self, path: impl AsRef<Path>) -> Result<PathBuf, DbDumperError> {
        self.validate()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let path_string = path.display().to_string();
        let result = run_capture(&self.pass(Some(&path_string)));
        if let Err(e) = result {
            let _ = std::fs::remove_file(path);
            return Err(e);
        }
        Ok(path.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(cmd[2], ".dump users");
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
    fn mongo_command_line_redacts_password() {
        let cmd = MongoDumper::new("shop")
            .host("db.example.com")
            .port(27017)
            .username("backup")
            .password("hunter2")
            .collection("users")
            .authentication_database("admin")
            .gzip()
            .command_line();
        assert_eq!(cmd[0], "mongodump");
        assert!(cmd.contains(&"--host=db.example.com".to_string()));
        assert!(cmd.contains(&"--port=27017".to_string()));
        assert!(cmd.contains(&"--db=shop".to_string()));
        assert!(cmd.contains(&"--collection=users".to_string()));
        assert!(cmd.contains(&"--authenticationDatabase=admin".to_string()));
        assert!(cmd.contains(&"--gzip".to_string()));
        assert!(cmd.contains(&"--password=[redacted]".to_string()));
        assert!(!cmd.iter().any(|a| a.contains("hunter2")));
    }

    #[test]
    fn mongo_uri_conflicts_with_connection_settings() {
        let err = MongoDumper::new("shop")
            .uri("mongodb://backup:hunter2@db.example.com:27017/shop")
            .dump_to_string()
            .unwrap_err();
        assert!(matches!(err, DbDumperError::InvalidArgument(_)));
        let ok = MongoDumper::create()
            .uri("mongodb://backup:hunter2@db.example.com:27017/shop")
            .dump_command();
        assert!(ok.is_ok());
        assert!(MongoDumper::new("x")
            .set_database_url("mysql://u:p@h/db")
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
    fn strip_auto_increment_removes_only_the_option() {
        let input = b"CREATE TABLE `t` (id INT) ENGINE=InnoDB AUTO_INCREMENT=42 DEFAULT CHARSET=utf8;\nINSERT INTO t VALUES (1);\n";
        let stripped = strip_auto_increment(input);
        assert_eq!(
            String::from_utf8_lossy(&stripped),
            "CREATE TABLE `t` (id INT) ENGINE=InnoDB DEFAULT CHARSET=utf8;\nINSERT INTO t VALUES (1);\n"
        );
        assert_eq!(strip_auto_increment(b"no option here"), b"no option here");
        assert_eq!(strip_auto_increment(b"AUTO_INCREMENT="), b"AUTO_INCREMENT=");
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
    fn compressor_extensions() {
        assert_eq!(GzipCompressor.extension(), "gz");
        assert_eq!(GzipCompressor.program(), PathBuf::from("gzip"));
        assert_eq!(Bzip2Compressor.extension(), "bz2");
        assert_eq!(Bzip2Compressor.program(), PathBuf::from("bzip2"));
    }

    #[test]
    fn set_dump_binary_path_joins_the_tool_name() {
        let mysql = MysqlDumper::new("shop").set_dump_binary_path("/opt/mysql/bin");
        assert_eq!(mysql.binary, "/opt/mysql/bin/mysqldump");
        let pg = PostgresDumper::new("shop").set_dump_binary_path("/opt/pg/bin");
        assert_eq!(pg.binary, "/opt/pg/bin/pg_dump");
        let sqlite = SqliteDumper::new("/tmp/x.db").set_dump_binary_path("/opt/bin");
        assert_eq!(sqlite.binary, "/opt/bin/sqlite3");
        let mongo = MongoDumper::new("shop").set_dump_binary_path("/opt/bin");
        assert_eq!(mongo.binary, "/opt/bin/mongodump");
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
}
