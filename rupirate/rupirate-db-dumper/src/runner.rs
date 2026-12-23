//! Running dump tools: spawning passes, streaming output to files,
//! compression, timeouts and output-file safety.
//!
//! Safety properties held here, for every dumper:
//! - arguments are literal argv items, never a shell;
//! - password environment variables are scrubbed from children that
//!   do not need them (the compressor, and dump tools whose password
//!   was not set), so an inherited `MYSQL_PWD`/`PGPASSWORD` cannot
//!   leak sideways or be used by accident;
//! - captured stderr is capped, so a chatty or hostile tool cannot
//!   exhaust memory through its error output;
//! - a per-pass timeout, when set, kills a hung tool;
//! - dump files are written to a uniquely named temporary file
//!   created with `O_EXCL` and owner-only permissions (0600 on
//!   Unix), then renamed, so a pre-planted symlink cannot redirect
//!   the dump and the result is not world-readable.

use crate::compressor::Compressor;
use crate::DbDumperError;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// How much of a tool's stderr is kept for error reporting.
const STDERR_CAP: usize = 64 * 1024;

/// One dump-tool invocation: binary, literal arguments, extra
/// environment variables (used for passwords) and an optional
/// timeout for this pass.
pub(crate) struct Pass {
    pub(crate) binary: String,
    pub(crate) args: Vec<String>,
    pub(crate) envs: Vec<(String, String)>,
    pub(crate) timeout: Option<Duration>,
}

/// Environment variables that carry database passwords. Children
/// only receive the ones their pass explicitly sets.
const PASSWORD_ENVS: [&str; 2] = ["MYSQL_PWD", "PGPASSWORD"];

/// Inherited connection settings that could silently redirect a dump
/// tool to another server (and send it the password), or weaken TLS.
/// Children only receive connection settings this package sets.
const CONNECTION_ENVS: &[&str] = &[
    "PGHOST",
    "PGHOSTADDR",
    "PGPORT",
    "PGUSER",
    "PGDATABASE",
    "PGSERVICE",
    "PGSERVICEFILE",
    "PGPASSFILE",
    "PGSSLMODE",
    "PGSSLCERT",
    "PGSSLKEY",
    "PGSSLROOTCERT",
    "PGOPTIONS",
    "PGTARGETSESSIONATTRS",
    "PGREQUIRESSL",
    "MYSQL_HOST",
    "MYSQL_TCP_PORT",
    "MYSQL_UNIX_PORT",
];

fn scrub_password_envs(cmd: &mut Command, keep: &[(String, String)]) {
    for name in PASSWORD_ENVS.iter().chain(CONNECTION_ENVS) {
        if !keep.iter().any(|(k, _)| k == name) {
            cmd.env_remove(name);
        }
    }
}

/// Kill a child and, on Unix, its whole process group. Dump tools
/// spawn helpers; killing only the direct child leaves grandchildren
/// holding the stdout/stderr pipes, and joining the reader threads
/// then blocks forever.
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        // SAFETY: plain syscall; a group that already exited errors.
        if unsafe { kill(-(child.id() as i32), 9) } == 0 {
            let _ = child.wait();
            return;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn own_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = cmd;
}

/// Spawn a child, retrying briefly on `ExecutableFileBusy`
/// (ETXTBSY): a dump binary that was just written or replaced, or
/// whose file descriptor is briefly held open by a forking sibling
/// process, fails to exec for a few milliseconds and then works.
/// Retrying for up to about half a second turns that race into a
/// successful spawn instead of a flaky dump failure.
fn spawn_retrying(
    mut build: impl FnMut() -> Command,
    binary_name: &str,
) -> Result<Child, DbDumperError> {
    let mut attempts = 0;
    loop {
        match build().spawn() {
            Ok(child) => return Ok(child),
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 50 => {
                attempts += 1;
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                return Err(match e.kind() {
                    std::io::ErrorKind::NotFound => {
                        DbDumperError::BinaryNotFound(binary_name.to_string())
                    }
                    _ => DbDumperError::Io(e),
                });
            }
        }
    }
}

fn spawn_pass(pass: &Pass) -> Result<Child, DbDumperError> {
    spawn_retrying(
        || {
            let mut cmd = Command::new(&pass.binary);
            cmd.args(&pass.args)
                .envs(pass.envs.iter().cloned())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            scrub_password_envs(&mut cmd, &pass.envs);
            own_process_group(&mut cmd);
            cmd
        },
        &pass.binary,
    )
}

fn spawn_compressor(compressor: &dyn Compressor) -> Result<Child, DbDumperError> {
    let program = compressor.program();
    spawn_retrying(
        || {
            let mut cmd = Command::new(&program);
            cmd.args(compressor.args())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            // The compressor never needs database credentials.
            scrub_password_envs(&mut cmd, &[]);
            own_process_group(&mut cmd);
            cmd
        },
        &program.display().to_string(),
    )
}

/// Reject the append-mode-plus-compressor combination. Callers that
/// buffer a dump before writing (MySQL `skip_auto_increment`) call
/// this before spawning the dump tool, so the invalid combination
/// fails without running anything.
pub(crate) fn check_append_compressor(
    append: bool,
    compressor: Option<&dyn Compressor>,
) -> Result<(), DbDumperError> {
    if append && compressor.is_some() {
        return Err(DbDumperError::InvalidArgument(
            "append mode cannot be combined with a compressor: appending compressed bytes to an existing compressed file is not a valid dump"
                .to_string(),
        ));
    }
    Ok(())
}

fn command_failed(status: std::process::ExitStatus, stderr: Vec<u8>) -> DbDumperError {
    command_failed_scrubbed(status, stderr, &[])
}

/// A tool can echo its arguments or environment on failure (a MongoDB
/// URI, a password flag). Known secret values never reach the error.
fn command_failed_scrubbed(
    status: std::process::ExitStatus,
    stderr: Vec<u8>,
    secrets: &[String],
) -> DbDumperError {
    let mut text = String::from_utf8_lossy(&stderr).into_owned();
    for secret in secrets {
        if secret.len() >= 4 {
            text = text.replace(secret.as_str(), "[redacted]");
        }
    }
    DbDumperError::CommandFailed {
        status,
        stderr: text,
    }
}

fn pass_secrets(pass: &Pass) -> Vec<String> {
    let mut secrets: Vec<String> = pass.envs.iter().map(|(_, v)| v.clone()).collect();
    for arg in &pass.args {
        let lower = arg.to_ascii_lowercase();
        if lower.contains("password") || lower.contains("passwd") || lower.contains("pwd=") {
            if let Some((_, value)) = arg.split_once('=') {
                secrets.push(value.to_string());
            }
        }
        // URI userinfo password: scheme://user:pass@host
        if let Some((_, rest)) = arg.split_once("://") {
            if let Some((userinfo, _)) = rest.split_once('@') {
                if let Some((_, pass)) = userinfo.split_once(':') {
                    secrets.push(pass.to_string());
                }
            }
        }
    }
    secrets
}

/// Read a stream to the end, keeping at most `cap` bytes. The rest
/// is drained and discarded so the writer never blocks on a full
/// pipe.
fn read_capped<R: Read>(mut reader: R, cap: usize) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if kept.len() < cap {
                    let take = (cap - kept.len()).min(n);
                    kept.extend_from_slice(&buf[..take]);
                }
            }
            Err(_) => break,
        }
    }
    kept
}

/// Wait for `child`, killing it when `deadline` passes.
fn wait_with_deadline(
    child: &mut Child,
    binary: &str,
    deadline: Option<Instant>,
    timeout: Option<Duration>,
) -> Result<std::process::ExitStatus, DbDumperError> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if let Some(deadline) = deadline {
            if Instant::now() >= deadline {
                kill_tree(child);
                return Err(DbDumperError::Timeout {
                    binary: binary.to_string(),
                    timeout: timeout.unwrap_or_default(),
                });
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn deadline_for(pass: &Pass) -> Option<Instant> {
    // A huge timeout must not overflow Instant (panic = crash);
    // treat it as no deadline.
    pass.timeout.and_then(|t| Instant::now().checked_add(t))
}

/// Run one pass and capture its stdout bytes.
pub(crate) fn run_capture(pass: &Pass) -> Result<Vec<u8>, DbDumperError> {
    let mut child = spawn_pass(pass)?;
    let deadline = deadline_for(pass);
    let mut stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    let stderr_handle = thread::spawn(move || read_capped(stderr, STDERR_CAP));
    let stdout_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let status = wait_with_deadline(&mut child, &pass.binary, deadline, pass.timeout)?;
    // The child exited; grandchildren may still hold the pipes.
    kill_tree(&mut child);
    let out = stdout_handle.join().unwrap_or_default();
    let stderr_bytes = stderr_handle.join().unwrap_or_default();
    if !status.success() {
        return Err(command_failed_scrubbed(
            status,
            stderr_bytes,
            &pass_secrets(pass),
        ));
    }
    Ok(out)
}

pub(crate) fn run_passes_to_bytes(passes: &[Pass]) -> Result<Vec<u8>, DbDumperError> {
    let mut out = Vec::new();
    for pass in passes {
        out.extend(run_capture(pass)?);
    }
    Ok(out)
}

pub(crate) fn run_passes_to_string(passes: &[Pass]) -> Result<String, DbDumperError> {
    Ok(String::from_utf8_lossy(&run_passes_to_bytes(passes)?).into_owned())
}

/// A uniquely named temporary file next to `path`, created with
/// `O_EXCL` so a pre-planted symlink or file at a guessed name is
/// never followed or truncated, with owner-only permissions on
/// Unix because dumps contain the whole database.
pub(crate) fn create_temp_sibling(path: &Path) -> Result<(File, PathBuf), DbDumperError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let file_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    for _ in 0..100 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut name = file_name.clone();
        name.push(format!(".tmp-{}-{nanos}-{n}", std::process::id()));
        let tmp = path.with_file_name(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&tmp) {
            Ok(file) => return Ok((file, tmp)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(DbDumperError::Io(e)),
        }
    }
    Err(DbDumperError::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a unique temporary dump file",
    )))
}

/// A uniquely named temporary directory next to `path`, created
/// with `create_dir` (fails if the name exists) and owner-only on
/// Unix. For tools that must create the output file themselves
/// (mongodump `--archive`): the archive path inside a private
/// directory cannot be pre-planted as a symlink, unlike a deleted
/// placeholder file whose name is then handed to the tool.
pub(crate) fn create_temp_dir_sibling(path: &Path) -> Result<PathBuf, DbDumperError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let file_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    for _ in 0..100 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut name = file_name.clone();
        name.push(format!(".tmpdir-{}-{nanos}-{n}", std::process::id()));
        let dir = path.with_file_name(name);
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                }
                return Ok(dir);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(DbDumperError::Io(e)),
        }
    }
    Err(DbDumperError::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a unique temporary dump directory",
    )))
}

/// Create parent directories of `path` when it has a non-empty
/// parent.
pub(crate) fn create_parent_dirs(path: &Path) -> Result<(), DbDumperError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

/// Pump `reader` into `writer` on a thread, enforcing `deadline`
/// for the producing child: on timeout the child is killed and a
/// `Timeout` error returned. Returns the child's exit status.
fn pump_pass_stdout(
    pass: &Pass,
    child: &mut Child,
    mut writer: impl Write,
) -> Result<std::process::ExitStatus, DbDumperError> {
    let deadline = deadline_for(pass);
    let mut stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    let stderr_handle = thread::spawn(move || read_capped(stderr, STDERR_CAP));
    // Bounded: a fast dump tool and a slow writer must apply
    // backpressure, not buffer the whole dump in memory.
    let (tx, rx) = mpsc::sync_channel::<io::Result<Vec<u8>>>(16);
    let reader_handle = thread::spawn(move || loop {
        let mut buf = vec![0u8; 64 * 1024];
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                buf.truncate(n);
                if tx.send(Ok(buf)).is_err() {
                    break;
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
                break;
            }
        }
    });
    let mut result: Result<(), DbDumperError> = Ok(());
    loop {
        let recv = match deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                rx.recv_timeout(remaining)
            }
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match recv {
            Ok(Ok(chunk)) => {
                if let Err(e) = writer.write_all(&chunk) {
                    result = Err(DbDumperError::Io(e));
                    break;
                }
            }
            Ok(Err(e)) => {
                result = Err(DbDumperError::Io(e));
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                kill_tree(child);
                // Drop the receiver so a reader blocked on the
                // bounded channel wakes with a send error.
                drop(rx);
                let _ = reader_handle.join();
                let _ = stderr_handle.join();
                return Err(DbDumperError::Timeout {
                    binary: pass.binary.clone(),
                    timeout: pass.timeout.unwrap_or_default(),
                });
            }
        }
    }
    if result.is_err() {
        kill_tree(child);
    }
    drop(rx);
    let status = wait_with_deadline(child, &pass.binary, deadline, pass.timeout)?;
    kill_tree(child);
    let _ = reader_handle.join();
    let stderr_bytes = stderr_handle.join().unwrap_or_default();
    result?;
    if !status.success() {
        return Err(command_failed_scrubbed(
            status,
            stderr_bytes,
            &pass_secrets(pass),
        ));
    }
    Ok(status)
}

/// Copy one pass's stdout into `writer`.
fn run_one_pass_to_writer(pass: &Pass, writer: &mut File) -> Result<(), DbDumperError> {
    let mut child = spawn_pass(pass)?;
    pump_pass_stdout(pass, &mut child, &mut *writer)?;
    Ok(())
}

/// Pipe every pass through one compressor process into `file`.
fn run_passes_through_compressor(
    passes: &[Pass],
    compressor: &dyn Compressor,
    mut file: File,
) -> Result<(), DbDumperError> {
    let mut comp = spawn_compressor(compressor)?;
    let comp_stdin = comp.stdin.take().expect("stdin was piped");
    let mut comp_stdout = comp.stdout.take().expect("stdout was piped");
    let comp_stderr = comp.stderr.take().expect("stderr was piped");
    let comp_stderr_handle = thread::spawn(move || read_capped(comp_stderr, STDERR_CAP));
    let comp_stdout_handle = thread::spawn(move || {
        let copied = io::copy(&mut comp_stdout, &mut file)?;
        // Sync before the caller renames the temp file over the
        // destination: a crash must not leave a truncated dump
        // under the final name.
        file.sync_all()?;
        Ok::<u64, io::Error>(copied)
    });
    // Feed passes into the compressor stdin through a shared writer
    // handle; each pass enforces its own timeout.
    let mut stdin_writer = comp_stdin;
    let mut pass_result: Result<(), DbDumperError> = Ok(());
    for pass in passes {
        let mut child = match spawn_pass(pass) {
            Ok(child) => child,
            Err(e) => {
                pass_result = Err(e);
                break;
            }
        };
        if let Err(e) = pump_pass_stdout(pass, &mut child, &mut stdin_writer) {
            pass_result = Err(e);
            break;
        }
    }
    drop(stdin_writer);
    // A hung compressor must not hang the dump forever: bound its
    // wait by the largest pass timeout when one is set.
    let comp_timeout = passes.iter().filter_map(|p| p.timeout).max();
    let comp_deadline = comp_timeout.and_then(|t| Instant::now().checked_add(t));
    let comp_status = loop {
        match comp.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if let Some(deadline) = comp_deadline {
                    if Instant::now() >= deadline {
                        kill_tree(&mut comp);
                        break Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "compressor timed out",
                        ));
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(e) => break Err(e),
        }
    };
    kill_tree(&mut comp);
    let copy_result = comp_stdout_handle
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("compressor output thread failed")));
    let comp_stderr_bytes = comp_stderr_handle.join().unwrap_or_default();
    pass_result?;
    copy_result?;
    match comp_status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(command_failed(status, comp_stderr_bytes)),
        Err(e) => Err(DbDumperError::Io(e)),
    }
}

/// Write already-built bytes to `path`, optionally through a
/// compressor. Used when the dump was buffered first (the
/// `skip_auto_increment` path).
pub(crate) fn write_bytes_to_file(
    bytes: &[u8],
    path: &Path,
    append: bool,
    compressor: Option<&dyn Compressor>,
) -> Result<(), DbDumperError> {
    create_parent_dirs(path)?;
    check_append_compressor(append, compressor)?;
    if append {
        let file = open_append(path)?;
        return write_bytes_to_open_file(bytes, file, compressor);
    }
    let (file, tmp) = create_temp_sibling(path)?;
    let result = write_bytes_to_open_file(bytes, file, compressor)
        .and_then(|()| std::fs::rename(&tmp, path).map_err(DbDumperError::Io));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Open `path` for appending, creating it owner-only on Unix when
/// it does not exist yet.
fn open_append(path: &Path) -> Result<File, DbDumperError> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        // Never append a database dump through a planted symlink.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NOFOLLOW: i32 = 0o400000;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        const O_NOFOLLOW: i32 = 0x0100;
        options.custom_flags(O_NOFOLLOW);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(DbDumperError::InvalidArgument(format!(
            "dump output {} is not a regular file",
            path.display()
        )));
    }
    // An existing file keeps its old permissions; a dump holds the
    // whole database, so tighten to owner-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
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
            let mut child = spawn_compressor(comp)?;
            let mut stdin = child.stdin.take().expect("stdin was piped");
            let mut stdout = child.stdout.take().expect("stdout was piped");
            let stderr = child.stderr.take().expect("stderr was piped");
            let stderr_handle = thread::spawn(move || read_capped(stderr, STDERR_CAP));
            let copy_handle = thread::spawn(move || {
                let copied = io::copy(&mut stdout, &mut file)?;
                file.sync_all()?;
                Ok::<u64, io::Error>(copied)
            });
            let write_result = stdin.write_all(bytes).and_then(|()| stdin.flush());
            drop(stdin);
            let copy_result = copy_handle
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("compressor output thread failed")));
            let stderr_bytes = stderr_handle.join().unwrap_or_default();
            let status = child.wait()?;
            kill_tree(&mut child);
            write_result?;
            copy_result?;
            if !status.success() {
                return Err(command_failed(status, stderr_bytes));
            }
            Ok(())
        }
    }
}

/// Run every pass, streaming stdout straight to `path`. Parent
/// directories are created. Unless `append` is set, the dump goes
/// to a temporary file in the same directory and is renamed on
/// success, so a failed dump leaves no file behind and never
/// destroys a pre-existing file at `path`.
pub(crate) fn run_passes_to_file(
    passes: &[Pass],
    path: &Path,
    append: bool,
    compressor: Option<&dyn Compressor>,
) -> Result<PathBuf, DbDumperError> {
    create_parent_dirs(path)?;
    check_append_compressor(append, compressor)?;
    if append {
        let file = open_append(path)?;
        return run_passes_to_open_file(passes, file, compressor).map(|()| path.to_path_buf());
    }
    let (file, tmp) = create_temp_sibling(path)?;
    let result = run_passes_to_open_file(passes, file, compressor)
        .and_then(|()| std::fs::rename(&tmp, path).map_err(DbDumperError::Io));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map(|()| path.to_path_buf())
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

/// Escape a table name for use as a `.dump` pattern: the `sqlite3`
/// CLI matches the argument with `LIKE`, so `%`, `_` and `\` in a
/// name would otherwise match other tables.
pub(crate) fn escape_like_pattern(table: &str) -> String {
    let mut out = String::with_capacity(table.len());
    for c in table.chars() {
        if c == '%' || c == '_' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Remove ` AUTO_INCREMENT=<digits>` table options from a dump, at
/// the byte level so non-UTF8 dump content is left untouched.
pub(crate) fn strip_auto_increment(bytes: &[u8]) -> Vec<u8> {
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
#[cfg(test)]
mod tests {
    use super::*;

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

    fn security_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn security_append_refuses_symlink_and_tightens_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = security_dir("rupirate-db-dumper-append-symlink");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep").unwrap();
        let link = dir.join("dump.sql");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        assert!(
            open_append(&link).is_err(),
            "append must not follow a symlink"
        );
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        let existing = dir.join("existing.sql");
        std::fs::write(&existing, b"old").unwrap();
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o644)).unwrap();
        drop(open_append(&existing).unwrap());
        assert_eq!(
            std::fs::metadata(&existing).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_huge_timeout_does_not_panic() {
        let pass = Pass {
            binary: "true".into(),
            args: vec![],
            envs: vec![],
            timeout: Some(Duration::MAX),
        };
        // Overflow of Instant + Duration must not panic (1% crash rule).
        let _ = deadline_for(&pass);
    }

    #[cfg(unix)]
    #[test]
    fn security_timeout_kills_grandchildren_holding_pipes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = security_dir("rupirate-db-dumper-grandchild");
        let script = dir.join("fake-dump.sh");
        std::fs::write(&script, "#!/bin/sh\nsleep 30 &\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let pass = Pass {
                binary: script.display().to_string(),
                args: vec![],
                envs: vec![],
                timeout: Some(Duration::from_millis(300)),
            };
            let _ = tx.send(run_capture(&pass).map(|_| ()).map_err(|e| e.to_string()));
        });
        // The direct child exits at once; the grandchild holding
        // the pipes must not block the reader-thread joins.
        let _result = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("must return promptly even when a grandchild holds the pipes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn security_tool_stderr_does_not_leak_password() {
        use std::os::unix::fs::PermissionsExt;
        let dir = security_dir("rupirate-db-dumper-stderr-secret");
        let script = dir.join("fake-dump.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\necho \"auth failed password=hunter2secret $PGPASSWORD\" >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let pass = Pass {
            binary: script.display().to_string(),
            args: vec!["--password=hunter2secret".into()],
            envs: vec![("PGPASSWORD".into(), "hunter2secret".into())],
            timeout: None,
        };
        let err = run_capture(&pass).unwrap_err().to_string();
        assert!(
            !err.contains("hunter2secret"),
            "secret leaked in error: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
