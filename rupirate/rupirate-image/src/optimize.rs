//! File optimization via CLI tools (jpegoptim, pngquant, optipng,
//! svgo, gifsicle, cwebp, avifenc), behind the `optimize` feature.
//!
//! This is the former `rupirate-image-optimizer` crate, folded in
//! as a feature module: same tools, defaults, report shape, and
//! failure modes, on the one [`Format`] / [`ImageError`]
//! vocabulary. The chain is file-based — it never decodes a pixel
//! — so it handles formats manipulation cannot touch (SVG, AVIF,
//! animated GIF) and an optimize-only install
//! (`default-features = false, features = ["optimize"]`) carries
//! no codec stack.
//!
//! [`OptimizerChain::new`] builds the default chain with all seven
//! tools, using the same default options as Spatie's
//! image-optimizer package. The chain detects the image format
//! from the file contents (SVG falls back to the extension), runs
//! the tools that handle that format, and reports what ran, what
//! was skipped because its binary is missing, and what failed. By
//! default a failure is logged and the chain continues with the
//! next optimizer; call [`OptimizerChain::throws`] to abort on the
//! first failure instead, or [`OptimizerChain::on_error`] to
//! decide per failure.
//!
//! ```rust
//! use rupirate_image::optimize::OptimizerChain;
//!
//! // Optimize a file in place; tools that are not installed are
//! // listed in `report.skipped` instead of failing the run.
//! let report = OptimizerChain::new().optimize("/tmp/photo.jpg");
//! if let Ok(report) = report {
//!     println!("saved {} bytes", report.bytes_saved());
//! }
//! ```
//!
//! To keep the original, use [`OptimizerChain::optimize_to`]. To
//! publish only a smaller, error-free result, enable
//! [`OptimizerChain::safe_output`]: the chain optimizes a working
//! copy and replaces the destination only when the candidate is
//! smaller and every optimizer succeeded.
//!
//! Quality defaults differ by stage on purpose: encoding a JPEG
//! defaults to quality 90 ([`Format::Jpeg`]), while the optimizer
//! tools keep their upstream defaults (JPEG 85, PNG 85, WebP 90,
//! AVIF cq-level 23). [`OptimizerChain::with_quality`] rewrites
//! the tool arguments.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::{Format, ImageError};

/// Whether two formats are the same kind, ignoring JPEG quality.
fn same_format(a: Format, b: Format) -> bool {
    match (a, b) {
        (Format::Jpeg { .. }, Format::Jpeg { .. }) => true,
        _ => a == b,
    }
}

/// The optimizable format for a lower-case file extension, or
/// `None` for formats with no optimizer tool (BMP, TIFF, ICO) and
/// unknown extensions. This allowlist is narrower than
/// [`Format::from_name`] on purpose: routing by extension must not
/// claim a file the chain cannot optimize.
fn optimizable_format_from_extension(extension: &str) -> Option<Format> {
    match extension {
        "jpg" | "jpeg" => Some(Format::Jpeg { quality: 90 }),
        "png" => Some(Format::Png),
        "gif" => Some(Format::Gif),
        "svg" => Some(Format::Svg),
        "webp" => Some(Format::WebP),
        "avif" => Some(Format::Avif),
        _ => None,
    }
}

/// Whether the outcome of an optimization run was published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputStatus {
    /// The optimized result was written (in place or to the output path).
    /// In direct mode this is always the outcome, even when the result is
    /// larger than the original.
    #[default]
    Written,
    /// Safe output was on and the candidate was not smaller than the
    /// original (or no optimizer ran), so the original was kept. For
    /// [`OptimizerChain::optimize_to`] the output holds a copy of the
    /// source.
    KeptOriginal,
    /// Safe output was on and at least one optimizer failed, so the
    /// candidate was discarded and the destination was left untouched.
    Discarded,
}

/// One optimizer that ran and failed. Failures do not abort the run by
/// default; see [`OptimizerChain::throws`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizerFailure {
    /// The name of the optimizer that failed.
    pub optimizer: String,
    /// The failure, as a display string.
    pub error: String,
}

/// The outcome of optimizing one file.
#[derive(Debug, Clone, Default)]
pub struct OptimizationReport {
    /// The input file that was optimized.
    pub path: PathBuf,
    /// Where the result was written. Equals `path` for in-place runs.
    pub output_path: PathBuf,
    /// `true` if at least one optimizer ran on the file.
    pub optimized: bool,
    /// Optimizer names that were skipped because their binary is missing.
    pub skipped: Vec<String>,
    /// Optimizers that ran and failed. Empty when everything that ran
    /// succeeded (or was skipped).
    pub failed: Vec<OptimizerFailure>,
    /// Size in bytes before optimization.
    pub size_before: u64,
    /// Size in bytes after optimization. For [`OutputStatus::KeptOriginal`]
    /// and [`OutputStatus::Discarded`] this is the size of the file that
    /// was kept, which is the original size for in-place runs.
    pub size_after: u64,
    /// Whether the result was published. See [`OutputStatus`].
    pub status: OutputStatus,
    /// Wall-clock time the whole run took.
    pub elapsed: Duration,
}

impl OptimizationReport {
    /// Bytes saved (0 if the file grew or nothing ran).
    pub fn bytes_saved(&self) -> u64 {
        self.size_before.saturating_sub(self.size_after)
    }
}

/// How the image path is passed to the optimizer binary. Most tools take
/// the path as the last argument; the rest have their own shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PathPlacement {
    /// `binary <args> <path>` (jpegoptim, optipng, gifsicle).
    #[default]
    Append,
    /// `binary <args> --output=<path> <path>` (pngquant).
    OutputSameAsInput,
    /// `binary <args> --input=<path> --output=<path>` (svgo).
    InputOutput,
    /// `binary <args> <path> -o <path>` (cwebp).
    OutputAfter,
    /// Two steps: `avifdec <path> <tmp>.png`, then
    /// `avifenc <args> <tmp>.png <path>` (avifenc).
    DecodeEncode,
}

/// One optimizer tool: a binary plus the arguments it needs.
#[derive(Debug, Clone)]
pub struct Optimizer {
    /// The tool's display name, e.g. `"jpegoptim"`.
    pub name: String,
    /// The binary path.
    pub binary: PathBuf,
    /// Arguments passed to the binary. Each element is one literal
    /// argument: never pass `"--quality 85"` as a single string, it is
    /// not split.
    pub args: Vec<String>,
    /// The formats this optimizer handles. An optimizer with no formats
    /// never runs.
    pub formats: Vec<Format>,
    /// The decoder binary for two-step optimizers (avifenc uses avifdec).
    pub decode_binary: Option<PathBuf>,
    placement: PathPlacement,
    /// `true` when the arguments were set by the caller rather than taken
    /// from the tool defaults. [`OptimizerChain::with_quality`] only
    /// rewrites default arguments.
    custom_options: bool,
}

impl Optimizer {
    /// Build a custom optimizer for a command-line tool. The tool must
    /// accept the image path as its final argument (like jpegoptim,
    /// optipng, and gifsicle); use [`Tool::optimizer`] for the built-in
    /// tools, whose CLIs take other shapes. Call
    /// [`Optimizer::for_formats`] to say which formats it handles, and
    /// [`OptimizerChain::add_optimizer`] to add it to a chain.
    pub fn new(name: impl Into<String>, binary: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            binary: binary.into(),
            args: Vec::new(),
            formats: Vec::new(),
            decode_binary: None,
            placement: PathPlacement::Append,
            custom_options: true,
        }
    }

    /// Set the arguments passed to the binary.
    pub fn with_args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    /// Set the formats this optimizer handles.
    pub fn for_formats(mut self, formats: impl IntoIterator<Item = Format>) -> Self {
        self.formats = formats.into_iter().collect();
        self
    }

    /// Set the decoder binary for a two-step optimizer: the chain first
    /// runs `decoder <path> <tmp>.png`, then this optimizer as
    /// `binary <args> <tmp>.png <path>`. This is how avifenc works.
    pub fn with_decode_binary(mut self, binary: impl Into<PathBuf>) -> Self {
        self.decode_binary = Some(binary.into());
        self.placement = PathPlacement::DecodeEncode;
        self
    }

    /// Whether this optimizer handles `format`. JPEG quality is
    /// ignored: an optimizer registered for any
    /// `Format::Jpeg { .. }` handles every JPEG.
    pub fn can_handle(&self, format: Format) -> bool {
        self.formats.iter().any(|&f| same_format(f, format))
    }

    /// Rewrite the quality-dependent arguments for `quality` (0..=100),
    /// following the upstream factory: jpegoptim `-m`, pngquant
    /// `--quality`, cwebp `-q`, avifenc `cq-level`. Only applies when the
    /// arguments are still the tool defaults.
    fn apply_quality(&mut self, quality: u8) {
        if self.custom_options {
            return;
        }
        match self.name.as_str() {
            "jpegoptim" => {
                if let Some(arg) = self.args.iter_mut().find(|a| a.starts_with("-m")) {
                    *arg = format!("-m{quality}");
                }
            }
            "pngquant" => {
                if let Some(arg) = self.args.iter_mut().find(|a| a.starts_with("--quality=")) {
                    *arg = format!("--quality={quality}");
                }
            }
            "cwebp" => {
                if let Some(pos) = self.args.iter().position(|a| a == "-q") {
                    if let Some(value) = self.args.get_mut(pos + 1) {
                        *value = quality.to_string();
                    }
                }
            }
            "avifenc" => {
                let cq = (63.0 - f64::from(quality) * 0.63).round() as u8;
                // Find the `-a` whose value is the cq-level, not the
                // first `-a` (which is `end-usage=q`).
                if let Some(pos) = self
                    .args
                    .windows(2)
                    .position(|w| w[0] == "-a" && w[1].starts_with("cq-level="))
                {
                    if let Some(value) = self.args.get_mut(pos + 1) {
                        *value = format!("cq-level={cq}");
                    }
                }
            }
            _ => {}
        }
    }
}

/// The outcome of running one optimizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunOutcome {
    /// The optimizer ran (successfully).
    Ran,
    /// The optimizer was skipped because its binary is missing.
    Skipped,
}

impl Optimizer {
    fn run(&self, path: &Path, timeout: Duration) -> Result<RunOutcome, ImageError> {
        let deadline = if timeout.is_zero() {
            None
        } else {
            Some(Instant::now() + timeout)
        };
        // Resolve bare names against PATH ourselves (skipping
        // empty entries, which execvp reads as the current
        // directory) and run the resolved path, so a planted
        // ./avifenc is never the tool that executes.
        let Some(binary) = resolve_binary(&self.binary) else {
            log::info!(
                "skipping optimizer {}: binary {} not found",
                self.name,
                self.binary.display()
            );
            return Ok(RunOutcome::Skipped);
        };
        let decode_binary = match &self.decode_binary {
            Some(decode_binary) => match resolve_binary(decode_binary) {
                Some(resolved) => Some(resolved),
                None => {
                    log::info!(
                        "skipping optimizer {}: decoder binary {} not found",
                        self.name,
                        decode_binary.display()
                    );
                    return Ok(RunOutcome::Skipped);
                }
            },
            None => None,
        };
        if self.placement == PathPlacement::DecodeEncode {
            return self.run_decode_encode(
                path,
                deadline,
                timeout,
                &binary,
                decode_binary.as_deref(),
            );
        }
        let mut command = Command::new(&binary);
        command.args(&self.args);
        // Pass the path as an OsStr (display() is lossy for
        // non-UTF-8 names and would target the wrong file), and
        // never let a bare relative name starting with '-' reach
        // the tool, where it would be parsed as an option.
        let path_arg = safe_path_arg(path);
        match self.placement {
            PathPlacement::Append => {
                command.arg(&path_arg);
            }
            PathPlacement::OutputSameAsInput => {
                command.arg(prefixed_arg("--output=", &path_arg));
                command.arg(&path_arg);
            }
            PathPlacement::InputOutput => {
                command.arg(prefixed_arg("--input=", &path_arg));
                command.arg(prefixed_arg("--output=", &path_arg));
            }
            PathPlacement::OutputAfter => {
                command.arg(&path_arg);
                command.arg("-o");
                command.arg(&path_arg);
            }
            PathPlacement::DecodeEncode => unreachable!(),
        }
        log::debug!("running optimizer {}: {:?}", self.name, command);
        run_command(
            &mut command,
            deadline,
            timeout,
            &self.binary.display().to_string(),
        )?;
        Ok(RunOutcome::Ran)
    }

    /// AVIF is a two-step optimization: decode to a temporary PNG with
    /// avifdec, then re-encode with avifenc. Both steps share the one
    /// deadline, and the temporary PNG is removed on every path out.
    fn run_decode_encode(
        &self,
        path: &Path,
        deadline: Option<Instant>,
        timeout: Duration,
        binary: &Path,
        decode_binary: Option<&Path>,
    ) -> Result<RunOutcome, ImageError> {
        let decode_binary = decode_binary.expect("DecodeEncode placement always has a decoder");
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let tmp = TempFile::create(
            parent,
            path.file_stem().and_then(|s| s.to_str()).unwrap_or("image"),
            ".png",
        )?;
        let tmp_path = tmp.path().to_path_buf();
        let mut decode = Command::new(decode_binary);
        decode
            .arg(safe_path_arg(path))
            .arg(safe_path_arg(&tmp_path));
        log::debug!("running optimizer {} (decode): {:?}", self.name, decode);
        run_command(
            &mut decode,
            deadline,
            timeout,
            &decode_binary.display().to_string(),
        )?;
        let mut encode = Command::new(binary);
        encode
            .args(&self.args)
            .arg(safe_path_arg(&tmp_path))
            .arg(safe_path_arg(path));
        log::debug!("running optimizer {} (encode): {:?}", self.name, encode);
        run_command(
            &mut encode,
            deadline,
            timeout,
            &self.binary.display().to_string(),
        )?;
        Ok(RunOutcome::Ran)
    }
}

/// The path as a single argv entry that cannot be mistaken for an
/// option: a relative path whose first component starts with '-'
/// gets a `./` prefix.
fn safe_path_arg(path: &Path) -> std::ffi::OsString {
    let option_like = path.is_relative()
        && path
            .components()
            .next()
            .is_some_and(|c| c.as_os_str().to_string_lossy().starts_with('-'));
    if option_like {
        Path::new(".").join(path).into_os_string()
    } else {
        path.as_os_str().to_os_string()
    }
}

/// `--flag=<path>` as one argv entry, preserving non-UTF-8 paths.
fn prefixed_arg(prefix: &str, path: &std::ffi::OsStr) -> std::ffi::OsString {
    let mut arg = std::ffi::OsString::from(prefix);
    arg.push(path);
    arg
}

fn binary_exists(binary: &Path) -> bool {
    resolve_binary(binary).is_some()
}

/// Resolve a binary to the path that will actually execute: an
/// explicit path as-is, a bare name searched in PATH with empty
/// entries skipped (an empty entry means the current directory
/// to execvp, where a planted tool must not be picked up).
fn resolve_binary(binary: &Path) -> Option<PathBuf> {
    if binary.components().count() > 1 {
        return is_executable_file(binary).then(|| binary.to_path_buf());
    }
    resolve_binary_in(binary, std::env::var_os("PATH").as_deref())
}

fn resolve_binary_in(binary: &Path, paths: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if binary.components().count() > 1 {
        return is_executable_file(binary).then(|| binary.to_path_buf());
    }
    let paths = paths?;
    std::env::split_paths(paths)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(binary))
        .find(|candidate| is_executable_file(candidate))
}

/// A regular file with at least one execute bit set. Checking the bit
/// (instead of only existence) keeps a non-executable file that happens
/// to share the binary's name from being reported as installed.
fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Run a command to completion, or kill it at the deadline. Stdout and
/// stderr are drained on reader threads while the child runs, so a chatty
/// tool cannot block forever by filling a pipe buffer.
fn run_command(
    command: &mut Command,
    deadline: Option<Instant>,
    timeout: Duration,
    binary: &str,
) -> Result<std::process::Output, ImageError> {
    // Own process group on Unix, so a timeout can kill the tool
    // and everything it spawned, not just the direct child.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ImageError::BinaryNotFound(binary.to_string()),
            _ => ImageError::Io(e),
        })?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || read_pipe_to_end(stdout_pipe));
    let stderr_reader = std::thread::spawn(move || read_pipe_to_end(stderr_pipe));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                let status = child.wait()?;
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                if !status.success() {
                    return Err(ImageError::OptimizerFailed {
                        binary: binary.to_string(),
                        status,
                        stderr: String::from_utf8_lossy(&stderr).into_owned(),
                    });
                }
                log::debug!(
                    "optimizer {binary} finished: {}",
                    String::from_utf8_lossy(&stdout)
                );
                return Ok(std::process::Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if let Some(deadline) = deadline {
                    if Instant::now() >= deadline {
                        kill_process_tree(&mut child);
                        let _ = child.wait();
                        // Do not join the reader threads here: a
                        // grandchild holding a pipe open would block the
                        // join forever. The threads are detached and end
                        // when the pipes close.
                        return Err(ImageError::OptimizerTimeout {
                            binary: binary.to_string(),
                            timeout,
                        });
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(ImageError::Io(e)),
        }
    }
}

/// Kill a timed-out tool and everything it spawned. On Unix the
/// child runs in its own process group (group id = child pid), so
/// one SIGKILL to the negative pid takes the whole tree down; a
/// surviving grandchild could otherwise hold the pipes and files
/// and keep running past the deadline. Other platforms kill only
/// the child.
fn kill_process_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // Declared directly instead of pulling in the `libc` crate
        // for one call. SIGKILL is 9 on every Unix.
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        const SIGKILL: i32 = 9;
        // SAFETY: plain syscall with integer arguments; a group
        // that already exited just returns an error, ignored here.
        let rc = unsafe { kill(-(child.id() as i32), SIGKILL) };
        if rc == 0 {
            return;
        }
    }
    let _ = child.kill();
}

/// How much optimizer stdout/stderr is retained. The rest is
/// drained and discarded: a chatty or malicious tool must not
/// exhaust memory (or flood the report and logs) by printing
/// gigabytes before the timeout fires.
const MAX_RETAINED_OUTPUT_BYTES: usize = 64 * 1024;

fn read_pipe_to_end(pipe: Option<impl Read>) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(mut pipe) = pipe {
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out.len() < MAX_RETAINED_OUTPUT_BYTES {
                        let keep = (MAX_RETAINED_OUTPUT_BYTES - out.len()).min(n);
                        out.extend_from_slice(&chunk[..keep]);
                    }
                }
            }
        }
    }
    out
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A temporary file that is removed when it goes out of scope. Used for
/// AVIF decode scratch files and safe-output working copies.
struct TempFile {
    path: Option<PathBuf>,
}

impl TempFile {
    /// Create an empty temporary file in `dir`, with mode 0600 on Unix.
    /// Retries on name collision.
    fn create(dir: &Path, stem: &str, suffix: &str) -> std::io::Result<Self> {
        for _ in 0..100 {
            let name = format!(".{stem}-rupirate-opt-{}", unique_suffix());
            let path = dir.join(format!("{name}{suffix}"));
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(_) => return Ok(Self { path: Some(path) }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique temporary file name",
        ))
    }

    /// Create a temporary copy of `source` in the directory of
    /// `destination` (so publishing it later is an atomic rename).
    fn copy_of(source: &Path, destination: &Path) -> std::io::Result<Self> {
        let dir = destination.parent().unwrap_or_else(|| Path::new("."));
        let stem = destination
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image");
        let suffix = destination
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let temp = Self::create(dir, stem, &suffix)?;
        fs::copy(source, temp.path())?;
        Ok(temp)
    }

    fn path(&self) -> &Path {
        self.path.as_ref().expect("TempFile always has a path")
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }
}

fn unique_suffix() -> String {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}-{n}", std::process::id())
}

/// One of the seven built-in optimizer tools, in default chain order.
/// Build an [`Optimizer`] from a tool with [`Tool::optimizer`], or with
/// custom arguments via [`Tool::with_options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    /// jpegoptim, for JPEG.
    Jpegoptim,
    /// pngquant, for PNG (runs before optipng).
    Pngquant,
    /// optipng, for PNG (runs after pngquant).
    Optipng,
    /// svgo, for SVG.
    Svgo,
    /// gifsicle, for GIF.
    Gifsicle,
    /// cwebp, for WebP.
    Cwebp,
    /// avifenc (with avifdec), for AVIF.
    Avifenc,
}

impl Tool {
    /// All seven tools, in default chain order.
    pub fn all() -> [Tool; 7] {
        [
            Tool::Jpegoptim,
            Tool::Pngquant,
            Tool::Optipng,
            Tool::Svgo,
            Tool::Gifsicle,
            Tool::Cwebp,
            Tool::Avifenc,
        ]
    }

    /// The tool for a binary name, if it is a built-in tool.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "jpegoptim" => Some(Tool::Jpegoptim),
            "pngquant" => Some(Tool::Pngquant),
            "optipng" => Some(Tool::Optipng),
            "svgo" => Some(Tool::Svgo),
            "gifsicle" => Some(Tool::Gifsicle),
            "cwebp" => Some(Tool::Cwebp),
            "avifenc" => Some(Tool::Avifenc),
            _ => None,
        }
    }

    /// The tool's display name, which is also its binary name.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Jpegoptim => "jpegoptim",
            Tool::Pngquant => "pngquant",
            Tool::Optipng => "optipng",
            Tool::Svgo => "svgo",
            Tool::Gifsicle => "gifsicle",
            Tool::Cwebp => "cwebp",
            Tool::Avifenc => "avifenc",
        }
    }

    /// The formats this tool handles. JPEG is reported at quality
    /// 90; quality is ignored when matching (see
    /// [`Optimizer::can_handle`]).
    pub fn formats(self) -> &'static [Format] {
        match self {
            Tool::Jpegoptim => &[Format::Jpeg { quality: 90 }],
            Tool::Pngquant => &[Format::Png],
            Tool::Optipng => &[Format::Png],
            Tool::Svgo => &[Format::Svg],
            Tool::Gifsicle => &[Format::Gif],
            Tool::Cwebp => &[Format::WebP],
            Tool::Avifenc => &[Format::Avif],
        }
    }

    /// The tool's default arguments, matching upstream. Quality-dependent
    /// tools use the upstream defaults (JPEG 85, PNG 85, WebP 90, AVIF
    /// cq-level 23); use [`OptimizerChain::with_quality`] to change them.
    pub fn default_options(self) -> Vec<String> {
        let options: &[&str] = match self {
            Tool::Jpegoptim => &["-m85", "--strip-all", "--all-progressive"],
            Tool::Pngquant => &["--quality=85", "--force"],
            Tool::Optipng => &["-i0", "-o2", "-quiet"],
            Tool::Svgo => &[],
            Tool::Gifsicle => &["-b", "-O3"],
            Tool::Cwebp => &["-m", "6", "-pass", "10", "-mt", "-q", "90"],
            Tool::Avifenc => &[
                "--min",
                "0",
                "--max",
                "63",
                "-s",
                "4",
                "-a",
                "end-usage=q",
                "-a",
                "cq-level=23",
                "-a",
                "tune=ssim",
                "-j",
                "all",
            ],
        };
        options.iter().map(|s| s.to_string()).collect()
    }

    /// Build the optimizer for this tool with its default arguments.
    pub fn optimizer(self) -> Optimizer {
        self.with_default_options(self.default_options())
    }

    /// Build the optimizer for this tool with custom arguments, replacing
    /// the defaults entirely.
    pub fn with_options(self, options: impl IntoIterator<Item = impl Into<String>>) -> Optimizer {
        let mut optimizer =
            self.with_default_options(options.into_iter().map(Into::into).collect());
        optimizer.custom_options = true;
        optimizer
    }

    fn with_default_options(self, args: Vec<String>) -> Optimizer {
        let (placement, decode_binary) = match self {
            Tool::Pngquant => (PathPlacement::OutputSameAsInput, None),
            Tool::Svgo => (PathPlacement::InputOutput, None),
            Tool::Cwebp => (PathPlacement::OutputAfter, None),
            Tool::Avifenc => (PathPlacement::DecodeEncode, Some(PathBuf::from("avifdec"))),
            _ => (PathPlacement::Append, None),
        };
        Optimizer {
            name: self.name().to_string(),
            binary: PathBuf::from(self.name()),
            args,
            formats: self.formats().to_vec(),
            decode_binary,
            placement,
            custom_options: false,
        }
    }
}

/// A handler for optimizer failures. It receives the error, the optimizer
/// that failed, and the image being optimized. Return `Ok(())` to continue
/// with the next optimizer, or `Err` to abort the chain with that error.
pub type ErrorHandler =
    dyn Fn(&ImageError, &Optimizer, &Path) -> Result<(), ImageError> + Send + Sync;

/// A chain of image optimizers, one per supported file type.
pub struct OptimizerChain {
    optimizers: Vec<Optimizer>,
    timeout: Duration,
    throws: bool,
    safe_output: bool,
    on_error: Option<Arc<ErrorHandler>>,
}

impl std::fmt::Debug for OptimizerChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OptimizerChain")
            .field("optimizers", &self.optimizers)
            .field("timeout", &self.timeout)
            .field("throws", &self.throws)
            .field("safe_output", &self.safe_output)
            .field("has_on_error_handler", &self.on_error.is_some())
            .finish()
    }
}

impl Clone for OptimizerChain {
    fn clone(&self) -> Self {
        Self {
            optimizers: self.optimizers.clone(),
            timeout: self.timeout,
            throws: self.throws,
            safe_output: self.safe_output,
            on_error: self.on_error.clone(),
        }
    }
}

impl Default for OptimizerChain {
    fn default() -> Self {
        Self::new()
    }
}

impl OptimizerChain {
    /// Create a chain with the default optimizers: jpegoptim, pngquant,
    /// optipng, svgo, gifsicle, cwebp, and avifenc, with upstream default
    /// arguments and a 60 second timeout per optimizer.
    pub fn new() -> Self {
        Self {
            optimizers: Tool::all().iter().map(|t| t.optimizer()).collect(),
            timeout: Duration::from_secs(60),
            throws: false,
            safe_output: false,
            on_error: None,
        }
    }

    /// Create an empty chain, with no optimizers. Add optimizers with
    /// [`OptimizerChain::add_optimizer`].
    pub fn empty() -> Self {
        Self {
            optimizers: Vec::new(),
            timeout: Duration::from_secs(60),
            throws: false,
            safe_output: false,
            on_error: None,
        }
    }

    /// Build a default chain with a global quality (0..=100). It is
    /// applied to JPEG (`-m`), PNG (`--quality`), WebP (`-q`), and AVIF
    /// (`cq-level`, computed as upstream does: `round(63 - q * 0.63)`).
    /// Returns [`ImageError::InvalidQuality`] for values over 100.
    pub fn with_quality(quality: u8) -> Result<Self, ImageError> {
        Self::new().set_quality(quality)
    }

    /// Set the global quality (0..=100) on the optimizers already in this
    /// chain. Only optimizers still using their default arguments are
    /// rewritten; call this after [`OptimizerChain::add_optimizer`] and
    /// [`OptimizerChain::set_options`] so custom arguments are not
    /// clobbered (they are left alone either way).
    pub fn set_quality(mut self, quality: u8) -> Result<Self, ImageError> {
        if quality > 100 {
            return Err(ImageError::InvalidQuality(quality));
        }
        for optimizer in &mut self.optimizers {
            optimizer.apply_quality(quality);
        }
        Ok(self)
    }

    /// Add an optimizer to the end of the chain. It runs for the formats
    /// in its [`Optimizer::formats`], in chain order.
    pub fn add_optimizer(mut self, optimizer: Optimizer) -> Self {
        self.optimizers.push(optimizer);
        self
    }

    /// The configured optimizers, in chain order.
    pub fn get_optimizers(&self) -> impl Iterator<Item = &Optimizer> {
        self.optimizers.iter()
    }

    /// The optimizer(s) that apply to `path`, by extension. This does not
    /// read the file; [`OptimizerChain::optimize`] routes by file contents
    /// instead, so a mislabeled file is still handled by the right tool.
    pub fn optimizers_for(&self, path: &Path) -> Result<Vec<Optimizer>, ImageError> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match optimizable_format_from_extension(&ext) {
            Some(format) => Ok(self.optimizers_for_format(format)),
            None => Err(ImageError::UnsupportedFormat(path.display().to_string())),
        }
    }

    /// The optimizer(s) that apply to `format`, in chain order.
    pub fn optimizers_for_format(&self, format: Format) -> Vec<Optimizer> {
        self.optimizers
            .iter()
            .filter(|o| o.can_handle(format))
            .cloned()
            .collect()
    }

    /// The per-optimizer time budget. The default is 60 seconds;
    /// [`Duration::ZERO`] disables timeouts.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Set the maximum time each individual optimizer may run. A timed-out
    /// optimizer is killed and handled like any other failure.
    pub fn set_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Make the chain return the first optimizer failure as an error and
    /// stop, instead of logging it and continuing. Replaces any
    /// [`OptimizerChain::on_error`] handler.
    pub fn throws(mut self, throws: bool) -> Self {
        self.throws = throws;
        if throws {
            self.on_error = None;
        }
        self
    }

    /// Decide per failure whether to continue or abort. The handler
    /// receives the error, the optimizer, and the image path; returning
    /// `Ok(())` continues, returning `Err` aborts with that error.
    /// Replaces [`OptimizerChain::throws`] (sets it to `false`).
    pub fn on_error<F>(mut self, handler: F) -> Self
    where
        F: Fn(&ImageError, &Optimizer, &Path) -> Result<(), ImageError> + Send + Sync + 'static,
    {
        self.on_error = Some(Arc::new(handler));
        self.throws = false;
        self
    }

    /// Publish only smaller, error-free results. The chain optimizes a
    /// working copy beside the destination and replaces it only when the
    /// candidate is smaller and every optimizer succeeded; otherwise the
    /// original is kept (see [`OutputStatus`]). Without safe output the
    /// tools write directly, so a failure can leave a partial or larger
    /// file behind. Safe output replaces the destination file, so the
    /// result has a new inode but keeps the source file's permissions; a
    /// symlink input becomes a regular file.
    pub fn safe_output(mut self, safe: bool) -> Self {
        self.safe_output = safe;
        self
    }

    /// Set the directory the chain looks in for optimizer binaries, e.g.
    /// `"/opt/tools"`. Applies to optimizers whose binary is still a bare
    /// name (the default); optimizers with an explicit path are left
    /// alone.
    pub fn set_binary_path(mut self, dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        for optimizer in &mut self.optimizers {
            if optimizer.binary.components().count() == 1 {
                optimizer.binary = dir.join(&optimizer.binary);
            }
        }
        self
    }

    /// Override the binary path of a built-in tool. If the tool is not in
    /// the chain, it is added with its default arguments.
    fn set_tool_binary(&mut self, tool: Tool, path: PathBuf) {
        if let Some(optimizer) = self.optimizers.iter_mut().find(|o| o.name == tool.name()) {
            optimizer.binary = path;
        } else {
            let mut optimizer = tool.optimizer();
            optimizer.binary = path;
            self.optimizers.push(optimizer);
        }
    }

    /// Override the `jpegoptim` binary path.
    pub fn jpegoptim(mut self, path: impl Into<PathBuf>) -> Self {
        self.set_tool_binary(Tool::Jpegoptim, path.into());
        self
    }

    /// Override the `pngquant` binary path.
    pub fn pngquant(mut self, path: impl Into<PathBuf>) -> Self {
        self.set_tool_binary(Tool::Pngquant, path.into());
        self
    }

    /// Override the `optipng` binary path.
    pub fn optipng(mut self, path: impl Into<PathBuf>) -> Self {
        self.set_tool_binary(Tool::Optipng, path.into());
        self
    }

    /// Override the `gifsicle` binary path.
    pub fn gifsicle(mut self, path: impl Into<PathBuf>) -> Self {
        self.set_tool_binary(Tool::Gifsicle, path.into());
        self
    }

    /// Override the `svgo` binary path.
    pub fn svgo(mut self, path: impl Into<PathBuf>) -> Self {
        self.set_tool_binary(Tool::Svgo, path.into());
        self
    }

    /// Override the `cwebp` binary path.
    pub fn cwebp(mut self, path: impl Into<PathBuf>) -> Self {
        self.set_tool_binary(Tool::Cwebp, path.into());
        self
    }

    /// Override the `avifenc` binary path.
    pub fn avifenc(mut self, path: impl Into<PathBuf>) -> Self {
        self.set_tool_binary(Tool::Avifenc, path.into());
        self
    }

    /// Override the `avifdec` decoder binary path used by avifenc.
    pub fn avifdec(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        if let Some(optimizer) = self
            .optimizers
            .iter_mut()
            .find(|o| o.name == Tool::Avifenc.name())
        {
            optimizer.decode_binary = Some(path);
        } else {
            let mut optimizer = Tool::Avifenc.optimizer();
            optimizer.decode_binary = Some(path);
            self.optimizers.push(optimizer);
        }
        self
    }

    /// Replace the arguments of the optimizer named `name`, replacing its
    /// defaults entirely. If the optimizer is not in the chain and `name`
    /// is a built-in tool, it is added with those arguments. An unknown
    /// name is ignored.
    pub fn set_options(
        mut self,
        name: &str,
        options: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let args: Vec<String> = options.into_iter().map(Into::into).collect();
        if let Some(optimizer) = self.optimizers.iter_mut().find(|o| o.name == name) {
            optimizer.args = args;
            optimizer.custom_options = true;
        } else if let Some(tool) = Tool::from_name(name) {
            let mut optimizer = tool.optimizer();
            optimizer.args = args;
            optimizer.custom_options = true;
            self.optimizers.push(optimizer);
        }
        self
    }

    /// Optimize the image at `path` in place. Tools that are not
    /// installed are listed in `report.skipped`; tools that fail are
    /// listed in `report.failed` and the chain continues, unless
    /// [`OptimizerChain::throws`] or an [`OptimizerChain::on_error`]
    /// handler aborts the run.
    pub fn optimize(&self, path: impl AsRef<Path>) -> Result<OptimizationReport, ImageError> {
        self.run(path.as_ref(), None)
    }

    /// Optimize the image at `input` and write the result to `output`,
    /// leaving the input untouched. When `output` is the same file as
    /// `input`, this behaves like [`OptimizerChain::optimize`].
    pub fn optimize_to(
        &self,
        input: impl AsRef<Path>,
        output: impl AsRef<Path>,
    ) -> Result<OptimizationReport, ImageError> {
        self.run(input.as_ref(), Some(output.as_ref()))
    }

    fn run(&self, input: &Path, output: Option<&Path>) -> Result<OptimizationReport, ImageError> {
        let started = Instant::now();
        let metadata = fs::metadata(input).map_err(|e| ImageError::Unreadable {
            path: input.display().to_string(),
            source: Box::new(e),
        })?;
        let size_before = metadata.len();
        let format = Format::detect_path(input)?;
        if !format.is_optimizable() {
            return Err(ImageError::UnsupportedFormat(input.display().to_string()));
        }
        let destination = match output {
            Some(out) if !same_file(input, out) => out.to_path_buf(),
            _ => input.to_path_buf(),
        };
        log::info!(
            "optimizing {} ({} bytes, {})",
            input.display(),
            size_before,
            format.mime_type()
        );

        // The working file: the destination itself in direct mode, or a
        // temporary copy beside the destination in safe-output mode.
        let mut temp: Option<TempFile> = None;
        let working = if self.safe_output {
            let created = TempFile::copy_of(input, &destination)?;
            let path = created.path().to_path_buf();
            temp = Some(created);
            path
        } else {
            if destination != input {
                fs::copy(input, &destination)?;
            }
            destination.clone()
        };

        let mut report = OptimizationReport {
            path: input.to_path_buf(),
            output_path: destination.clone(),
            size_before,
            size_after: size_before,
            ..Default::default()
        };
        for optimizer in self.optimizers_for_format(format) {
            match optimizer.run(&working, self.timeout) {
                Ok(RunOutcome::Ran) => {
                    report.optimized = true;
                }
                Ok(RunOutcome::Skipped) => {
                    report.skipped.push(optimizer.name.clone());
                }
                Err(error) => {
                    log::warn!(
                        "optimizer {} failed on {}: {error}",
                        optimizer.name,
                        working.display()
                    );
                    if let Some(handler) = &self.on_error {
                        handler(&error, &optimizer, &working)?;
                    } else if self.throws {
                        return Err(error);
                    }
                    report.failed.push(OptimizerFailure {
                        optimizer: optimizer.name.clone(),
                        error: error.to_string(),
                    });
                }
            }
        }

        let candidate_size = fs::metadata(&working)
            .map(|m| m.len())
            .unwrap_or(size_before);
        if self.safe_output {
            // The temporary copy is dropped (and removed) on every path
            // below; publishing renames it first.
            let temp = temp.expect("safe output always creates a working copy");
            if report.failed.is_empty() && candidate_size < size_before {
                fs::rename(temp.path(), &destination)?;
                report.status = OutputStatus::Written;
            } else if report.failed.is_empty() {
                if destination != input {
                    // Separate output with no gain: write a copy of the
                    // source, per upstream.
                    fs::copy(input, &destination)?;
                }
                report.status = OutputStatus::KeptOriginal;
            } else {
                report.status = OutputStatus::Discarded;
            }
        } else {
            report.status = OutputStatus::Written;
        }
        report.size_after = fs::metadata(&destination)
            .map(|m| m.len())
            .unwrap_or(size_before);
        report.elapsed = started.elapsed();
        log::info!(
            "optimized {}: {} -> {} bytes ({:?})",
            input.display(),
            size_before,
            report.size_after,
            report.status
        );
        Ok(report)
    }
}

/// Whether two paths name the same file (by spelling, by canonical
/// path, or — hardlinks share neither — by device+inode on Unix).
/// Copying a file onto a hardlink of itself truncates the source
/// before it is read, destroying the input.
fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (fs::metadata(a), fs::metadata(b)) {
            if a.dev() == b.dev() && a.ino() == b.ino() {
                return true;
            }
        }
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A minimal 1x1 PNG (valid, unoptimized).
    const TINY_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xDC, 0xCC, 0x59, 0xE7, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    /// Minimal JPEG magic: the first bytes of a real JPEG are enough for
    /// routing tests that use stand-in binaries.
    const JPEG_MAGIC: &[u8] = &[
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00,
    ];

    fn write_temp_file(name: &str, contents: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, contents).unwrap();
        path
    }

    /// Write an executable shell script to the temp dir.
    fn write_script(name: &str, body: &str) -> PathBuf {
        let path = write_temp_file(name, body.as_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn write_non_executable(name: &str, body: &str) -> PathBuf {
        let path = write_temp_file(name, body.as_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        path
    }

    fn remove(path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    fn binary_present(name: &str) -> bool {
        std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| is_executable_file(&dir.join(name)))
        })
    }

    #[test]
    #[cfg(unix)]
    fn safe_output_replaces_a_symlink_with_a_regular_file() {
        if !binary_present("optipng") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("rupirate-opt-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join("target.png");
        std::fs::write(&target, TINY_PNG).unwrap();
        let link = dir.join("link.png");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let report = OptimizerChain::new()
            .pngquant("true")
            .safe_output(true)
            .optimize(&link)
            .unwrap();
        assert_eq!(report.status, OutputStatus::Written);
        assert!(
            !std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the published file is a regular file, not the symlink"
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            TINY_PNG,
            "the link target is untouched"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn optimizers_for_picks_the_right_tools_per_extension() {
        let chain = OptimizerChain::new();
        let names = |path: &str| {
            chain
                .optimizers_for(Path::new(path))
                .unwrap()
                .iter()
                .map(|o| o.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("a.jpg"), vec!["jpegoptim"]);
        assert_eq!(names("a.jpeg"), vec!["jpegoptim"]);
        assert_eq!(names("a.JPG"), vec!["jpegoptim"]);
        assert_eq!(names("a.png"), vec!["pngquant", "optipng"]);
        assert_eq!(names("a.gif"), vec!["gifsicle"]);
        assert_eq!(names("a.svg"), vec!["svgo"]);
        assert_eq!(names("a.webp"), vec!["cwebp"]);
        assert_eq!(names("a.avif"), vec!["avifenc"]);
        assert!(matches!(
            chain.optimizers_for(Path::new("a.bmp")).unwrap_err(),
            ImageError::UnsupportedFormat(_)
        ));
        assert!(matches!(
            chain.optimizers_for(Path::new("a")).unwrap_err(),
            ImageError::UnsupportedFormat(_)
        ));
    }

    #[test]
    fn default_chain_lists_all_seven_tools_in_order() {
        let chain = OptimizerChain::new();
        let names: Vec<_> = chain.get_optimizers().map(|o| o.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "jpegoptim",
                "pngquant",
                "optipng",
                "svgo",
                "gifsicle",
                "cwebp",
                "avifenc"
            ]
        );
    }

    #[test]
    fn tool_defaults_match_upstream() {
        assert_eq!(
            Tool::Jpegoptim.default_options(),
            ["-m85", "--strip-all", "--all-progressive"]
        );
        assert_eq!(
            Tool::Pngquant.default_options(),
            ["--quality=85", "--force"]
        );
        assert_eq!(Tool::Optipng.default_options(), ["-i0", "-o2", "-quiet"]);
        assert_eq!(Tool::Svgo.default_options(), Vec::<String>::new());
        assert_eq!(Tool::Gifsicle.default_options(), ["-b", "-O3"]);
        assert_eq!(
            Tool::Cwebp.default_options(),
            ["-m", "6", "-pass", "10", "-mt", "-q", "90"]
        );
        assert_eq!(
            Tool::Avifenc.default_options(),
            [
                "--min",
                "0",
                "--max",
                "63",
                "-s",
                "4",
                "-a",
                "end-usage=q",
                "-a",
                "cq-level=23",
                "-a",
                "tune=ssim",
                "-j",
                "all"
            ]
        );
        assert_eq!(
            Tool::Avifenc.optimizer().decode_binary,
            Some(PathBuf::from("avifdec"))
        );
        assert_eq!(Tool::from_name("cwebp"), Some(Tool::Cwebp));
        assert_eq!(Tool::from_name("jpegtran"), None);
    }

    #[test]
    fn format_detection_sniffs_magic_bytes() {
        assert_eq!(
            Format::detect([0xFF, 0xD8, 0xFF, 0x00]),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(
            Format::detect([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
            Some(Format::Png)
        );
        assert_eq!(Format::detect(b"GIF89aXXXX"), Some(Format::Gif));
        assert_eq!(Format::detect(b"GIF87aXXXX"), Some(Format::Gif));
        assert_eq!(
            Format::detect(b"RIFF\x40\x00\x00\x00WEBPVP8 "),
            Some(Format::WebP)
        );
        assert_eq!(
            Format::detect(b"\x00\x00\x00\x20ftypavif\x00\x00\x00\x00"),
            Some(Format::Avif)
        );
        assert_eq!(
            Format::detect(b"<svg xmlns=\"http://www.w3.org/2000/svg\">"),
            Some(Format::Svg)
        );
        assert_eq!(
            Format::detect(b"<?xml version=\"1.0\"?>\n<svg width=\"1\">"),
            Some(Format::Svg)
        );
        assert_eq!(Format::detect(b"not an image at all"), None);
        assert_eq!(Format::detect([]), None);
        assert_eq!(Format::Jpeg { quality: 90 }.mime_type(), "image/jpeg");
        assert_eq!(
            optimizable_format_from_extension("jpeg"),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(optimizable_format_from_extension("bmp"), None);
    }

    #[test]
    fn detect_path_prefers_contents_then_extension() {
        // JPEG bytes in a file with no extension: sniffing finds it.
        let no_ext = write_temp_file("rupirate-opt-noext", JPEG_MAGIC);
        assert_eq!(
            Format::detect_path(&no_ext).unwrap(),
            Format::Jpeg { quality: 90 }
        );
        remove(&no_ext);
        // Garbage bytes in a .jpg: the contents do not match any format,
        // so the extension does not save it.
        let jpg = write_temp_file("rupirate-opt-garbage.jpg", b"definitely not a jpeg");
        assert!(matches!(
            Format::detect_path(&jpg).unwrap_err(),
            ImageError::UnsupportedFormat(_)
        ));
        remove(&jpg);
        // SVG is the exception: it has no magic bytes, so the extension
        // is the fallback. This file does not start with `<svg`, so
        // sniffing misses it and only the extension identifies it.
        let svg = write_temp_file(
            "rupirate-opt-plain.svg",
            b"<!DOCTYPE html><html><body><svg></svg></body></html>",
        );
        assert_eq!(Format::detect_path(&svg).unwrap(), Format::Svg);
        remove(&svg);
        // Garbage bytes with an unknown extension: nothing to fall back to.
        let txt = write_temp_file("rupirate-opt-garbage.txt", b"definitely not an image");
        assert!(matches!(
            Format::detect_path(&txt).unwrap_err(),
            ImageError::UnsupportedFormat(_)
        ));
        remove(&txt);
        // A missing file and a directory are unreadable, not unsupported.
        assert!(matches!(
            Format::detect_path(Path::new("/tmp/definitely-not-a-real-image-xyz.png")).unwrap_err(),
            ImageError::Unreadable { .. }
        ));
        assert!(matches!(
            Format::detect_path(std::env::temp_dir()).unwrap_err(),
            ImageError::Unreadable { .. }
        ));
    }

    #[test]
    fn content_routing_beats_the_extension() {
        // JPEG bytes saved as .png: jpegoptim must run, pngquant must not.
        let jpeg_marker = std::env::temp_dir().join("rupirate-opt-marker-jpeg.txt");
        let png_marker = std::env::temp_dir().join("rupirate-opt-marker-png.txt");
        remove(&jpeg_marker);
        remove(&png_marker);
        let jpeg_script = write_script(
            "rupirate-opt-fake-jpegoptim.sh",
            &format!("#!/bin/sh\necho ran >> '{}'\n", jpeg_marker.display()),
        );
        let png_script = write_script(
            "rupirate-opt-fake-pngquant.sh",
            &format!("#!/bin/sh\necho ran >> '{}'\n", png_marker.display()),
        );
        let path = write_temp_file("rupirate-opt-mislabeled.png", JPEG_MAGIC);
        let report = OptimizerChain::new()
            .jpegoptim(&jpeg_script)
            .pngquant(&png_script)
            .optimize(&path)
            .unwrap();
        assert!(report.optimized);
        assert!(
            jpeg_marker.exists(),
            "jpegoptim should have run on JPEG contents"
        );
        assert!(
            !png_marker.exists(),
            "pngquant must not run on JPEG contents"
        );
        remove(&path);
        remove(&jpeg_marker);
        remove(&png_marker);
        remove(&jpeg_script);
        remove(&png_script);
    }

    #[test]
    fn missing_tools_are_skipped_not_failed() {
        let path = write_temp_file("rupirate-optimizer-test.png", TINY_PNG);
        let report = OptimizerChain::new()
            .pngquant("definitely-not-pngquant-xyz")
            .optipng("definitely-not-optipng-xyz")
            .optimize(&path)
            .unwrap();
        assert!(!report.optimized);
        assert_eq!(
            report.skipped,
            vec!["pngquant".to_string(), "optipng".to_string()]
        );
        assert!(report.failed.is_empty());
        assert!(path.exists(), "the file must be left untouched");
        assert_eq!(std::fs::read(&path).unwrap(), TINY_PNG);
        remove(&path);
    }

    #[test]
    fn non_executable_files_and_directories_are_not_binaries() {
        let path = write_temp_file("rupirate-optimizer-test-ne.png", TINY_PNG);
        // A script without the execute bit is not an installed binary.
        let plain = write_non_executable("rupirate-opt-plain.sh", "#!/bin/sh\nexit 0\n");
        let report = OptimizerChain::new()
            .pngquant(&plain)
            .optipng("true")
            .optimize(&path)
            .unwrap();
        assert_eq!(report.skipped, vec!["pngquant".to_string()]);
        assert!(report.optimized, "optipng (true) should still run");
        remove(&path);
        remove(&plain);
        // A directory is not a binary either.
        let path = write_temp_file("rupirate-optimizer-test-dir.png", TINY_PNG);
        let report = OptimizerChain::new()
            .pngquant(std::env::temp_dir())
            .optipng("true")
            .optimize(&path)
            .unwrap();
        assert_eq!(report.skipped, vec!["pngquant".to_string()]);
        remove(&path);
    }

    #[test]
    fn missing_file_and_directories_are_errors() {
        let err = OptimizerChain::new()
            .optimize("/tmp/definitely-not-a-real-image-xyz.png")
            .unwrap_err();
        assert!(matches!(err, ImageError::Unreadable { .. }));
        let err = OptimizerChain::new()
            .optimize(std::env::temp_dir())
            .unwrap_err();
        assert!(matches!(err, ImageError::Unreadable { .. }));
    }

    #[test]
    fn set_binary_path_prefixes_bare_binary_names() {
        let chain = OptimizerChain::new()
            .jpegoptim("/already/absolute/jpegoptim")
            .set_binary_path("/opt/tools");
        let jpeg = chain.optimizers_for(Path::new("a.jpg")).unwrap();
        assert_eq!(
            jpeg[0].binary,
            PathBuf::from("/already/absolute/jpegoptim"),
            "an explicit path is left alone"
        );
        let png = chain.optimizers_for(Path::new("a.png")).unwrap();
        assert_eq!(png[0].binary, PathBuf::from("/opt/tools/pngquant"));
        assert_eq!(png[1].binary, PathBuf::from("/opt/tools/optipng"));
    }

    #[test]
    fn custom_binary_paths_are_used() {
        let chain = OptimizerChain::new().jpegoptim("/opt/tools/jpegoptim");
        let optimizer = chain.optimizers_for(Path::new("a.jpg")).unwrap();
        assert_eq!(optimizer[0].binary, PathBuf::from("/opt/tools/jpegoptim"));
        // Setting a binary for a tool that was removed from the chain adds
        // it back with its defaults.
        let chain = OptimizerChain::empty().jpegoptim("/opt/tools/jpegoptim");
        assert_eq!(
            chain.optimizers_for(Path::new("a.jpg")).unwrap()[0].binary,
            PathBuf::from("/opt/tools/jpegoptim")
        );
    }

    #[test]
    fn a_real_optimizer_actually_runs_when_present() {
        // pngquant is a stand-in here: a binary that exists and exits 0.
        // `true` is perfect for that. optipng runs for real and shrinks
        // the 1x1 PNG, so this needs optipng installed; without it the
        // chain correctly skips it and there is nothing to assert.
        if !binary_exists(Path::new("optipng")) {
            return;
        }
        let path = write_temp_file("rupirate-optimizer-test2.png", TINY_PNG);
        let report = OptimizerChain::new()
            .pngquant("true")
            .optimize(&path)
            .unwrap();
        assert!(report.optimized);
        assert!(report.failed.is_empty());
        assert!(
            report.size_after < report.size_before,
            "optipng should shrink the 1x1 PNG"
        );
        remove(&path);
    }

    #[test]
    fn a_failing_optimizer_is_recorded_and_the_chain_continues() {
        // pngquant exits 1, optipng exits 0: the run still succeeds and
        // reports the failure instead of aborting.
        let path = write_temp_file("rupirate-optimizer-test3.png", TINY_PNG);
        let report = OptimizerChain::new()
            .pngquant("false")
            .optipng("true")
            .optimize(&path)
            .unwrap();
        assert!(report.optimized, "optipng (true) ran after the failure");
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].optimizer, "pngquant");
        assert!(report.failed[0].error.contains("failed with status"));
        assert_eq!(
            report.size_after, report.size_before,
            "nothing changed the file"
        );
        remove(&path);
    }

    #[test]
    fn throws_aborts_on_the_first_failure() {
        let path = write_temp_file("rupirate-optimizer-test4.png", TINY_PNG);
        let err = OptimizerChain::new()
            .pngquant("false")
            .optipng("true")
            .throws(true)
            .optimize(&path)
            .unwrap_err();
        assert!(matches!(err, ImageError::OptimizerFailed { .. }));
        assert!(err.to_string().contains("false"));
        remove(&path);
        // A missing binary is a skip, not a failure: throws does not abort
        // on it.
        let path = write_temp_file("rupirate-optimizer-test4b.png", TINY_PNG);
        let report = OptimizerChain::new()
            .pngquant("definitely-not-pngquant-xyz")
            .optipng("true")
            .throws(true)
            .optimize(&path)
            .unwrap();
        assert!(report.optimized);
        assert_eq!(report.skipped, vec!["pngquant".to_string()]);
        remove(&path);
    }

    #[test]
    fn on_error_handler_decides_continue_or_abort() {
        let path = write_temp_file("rupirate-optimizer-test5.png", TINY_PNG);
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);
        let report = OptimizerChain::new()
            .pngquant("false")
            .optipng("true")
            .on_error(move |error, optimizer, _path| {
                seen_clone.lock().unwrap().push(optimizer.name.clone());
                assert!(matches!(error, ImageError::OptimizerFailed { .. }));
                Ok(())
            })
            .optimize(&path)
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), vec!["pngquant".to_string()]);
        assert!(report.optimized);
        assert_eq!(report.failed.len(), 1);
        remove(&path);

        // Returning Err from the handler aborts with that error.
        let path = write_temp_file("rupirate-optimizer-test5b.png", TINY_PNG);
        let err = OptimizerChain::new()
            .pngquant("false")
            .optipng("true")
            .on_error(|_error, _optimizer, _path| {
                Err(ImageError::BinaryNotFound("handler-abort".to_string()))
            })
            .optimize(&path)
            .unwrap_err();
        assert!(err.to_string().contains("handler-abort"));
        remove(&path);
    }

    #[test]
    fn a_hung_optimizer_is_killed_at_the_timeout() {
        let script = write_script("rupirate-opt-sleep.sh", "#!/bin/sh\nsleep 30\n");
        let path = write_temp_file("rupirate-optimizer-test6.png", TINY_PNG);
        let started = Instant::now();
        let report = OptimizerChain::new()
            .pngquant(&script)
            .optipng("true")
            .set_timeout(Duration::from_millis(300))
            .optimize(&path)
            .unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the run must return promptly, not after 30s"
        );
        assert!(report.optimized, "optipng (true) ran after the timeout");
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].optimizer, "pngquant");
        assert!(report.failed[0].error.contains("timed out"));
        remove(&path);
        // With throws, the same timeout is an error.
        let path = write_temp_file("rupirate-optimizer-test6b.png", TINY_PNG);
        let err = OptimizerChain::new()
            .pngquant(&script)
            .set_timeout(Duration::from_millis(300))
            .throws(true)
            .optimize(&path)
            .unwrap_err();
        assert!(matches!(err, ImageError::OptimizerTimeout { .. }));
        remove(&path);
        remove(&script);
    }

    #[test]
    fn quality_rewrites_default_arguments_only() {
        let chain = OptimizerChain::new().set_quality(50).unwrap();
        let jpeg = chain.optimizers_for(Path::new("a.jpg")).unwrap();
        assert!(jpeg[0].args.contains(&"-m50".to_string()));
        let png = chain.optimizers_for(Path::new("a.png")).unwrap();
        assert!(png[0].args.contains(&"--quality=50".to_string()));
        let webp = chain.optimizers_for(Path::new("a.webp")).unwrap();
        assert_eq!(webp[0].args, ["-m", "6", "-pass", "10", "-mt", "-q", "50"]);
        let avif = chain.optimizers_for(Path::new("a.avif")).unwrap();
        // round(63 - 50 * 0.63) = 32, matching the upstream formula.
        assert!(avif[0].args.contains(&"cq-level=32".to_string()));
        assert!(matches!(
            OptimizerChain::new().set_quality(101).unwrap_err(),
            ImageError::InvalidQuality(101)
        ));
        // Custom arguments are left alone by set_quality.
        let chain = OptimizerChain::new()
            .set_options("jpegoptim", ["-m50"])
            .set_quality(90)
            .unwrap();
        let jpeg = chain.optimizers_for(Path::new("a.jpg")).unwrap();
        assert_eq!(jpeg[0].args, vec!["-m50".to_string()]);
        // with_options marks the optimizer custom too.
        let chain = OptimizerChain::empty()
            .add_optimizer(Tool::Jpegoptim.with_options(["-m75"]))
            .set_quality(90)
            .unwrap();
        assert_eq!(
            chain.optimizers_for(Path::new("a.jpg")).unwrap()[0].args,
            vec!["-m75".to_string()]
        );
    }

    #[test]
    fn custom_optimizers_run_for_their_formats() {
        // A custom tool that exits 0, declared for PNG only.
        let chain = OptimizerChain::empty()
            .add_optimizer(Optimizer::new("mycopy", "true").for_formats([Format::Png]));
        let path = write_temp_file("rupirate-optimizer-test7.png", TINY_PNG);
        let report = chain.optimize(&path).unwrap();
        assert!(report.optimized);
        remove(&path);
        // The same optimizer never runs on a JPEG.
        let path = write_temp_file("rupirate-optimizer-test7.jpg", JPEG_MAGIC);
        let report = chain.optimize(&path).unwrap();
        assert!(!report.optimized);
        assert!(report.skipped.is_empty() && report.failed.is_empty());
        remove(&path);
        // An optimizer with no formats never runs at all.
        let chain = OptimizerChain::empty().add_optimizer(Optimizer::new("never", "true"));
        let path = write_temp_file("rupirate-optimizer-test7b.png", TINY_PNG);
        let report = chain.optimize(&path).unwrap();
        assert!(!report.optimized);
        remove(&path);
        // A custom chain built from Tool entries only runs those tools.
        let chain =
            OptimizerChain::empty().add_optimizer(Tool::Jpegoptim.with_options(["--strip-all"]));
        let names: Vec<_> = chain.get_optimizers().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["jpegoptim"]);
    }

    #[test]
    fn set_options_replaces_arguments_and_can_add_a_tool() {
        let chain = OptimizerChain::new().set_options("jpegoptim", ["-m75"]);
        assert_eq!(
            chain.optimizers_for(Path::new("a.jpg")).unwrap()[0].args,
            vec!["-m75".to_string()]
        );
        let chain = OptimizerChain::empty().set_options("optipng", ["-o2"]);
        assert_eq!(
            chain.optimizers_for(Path::new("a.png")).unwrap()[0].args,
            vec!["-o2".to_string()]
        );
        // An unknown name is ignored, not an error.
        let chain = OptimizerChain::new().set_options("jpegtran", ["-optimize"]);
        assert_eq!(chain.get_optimizers().count(), 7);
    }

    #[test]
    fn file_paths_are_passed_as_single_literal_arguments() {
        // The file name contains shell metacharacters. If any shell ever
        // interpreted it, the MARKER files would appear; the log proves
        // the path arrived as one literal argument.
        let log = std::env::temp_dir().join("rupirate-opt-inject-log.txt");
        remove(&log);
        let marker = std::env::temp_dir().join("rupirate-opt-inject-marker");
        remove(&marker);
        let script = write_script(
            "rupirate-opt-inject-fake.sh",
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{}'; done\n",
                log.display()
            ),
        );
        let evil = "rupirate-opt-$(touch MARKER)-'quote'.png";
        let path = std::env::temp_dir().join(evil);
        std::fs::write(&path, TINY_PNG).unwrap();
        let report = OptimizerChain::new()
            .pngquant(&script)
            .optipng("true")
            .optimize(&path)
            .unwrap();
        assert!(report.optimized);
        let logged = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = logged.lines().collect();
        // pngquant args: --quality=85, --force, --output=<path>, <path>.
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[3], path.display().to_string());
        assert!(!marker.exists(), "no shell ran the injected command");
        assert!(
            !std::env::current_dir().unwrap().join("MARKER").exists(),
            "no shell ran the injected command in the working directory"
        );
        remove(&path);
        remove(&log);
        remove(&script);
    }

    #[test]
    fn safe_output_keeps_the_original_when_the_result_grows() {
        // A stand-in optimizer that appends bytes: the candidate is
        // larger, so safe output must keep the original untouched.
        let grower = write_script(
            "rupirate-opt-grow.sh",
            "#!/bin/sh\nprintf 'GROWGROW' >> \"$1\"\n",
        );
        let chain = OptimizerChain::empty()
            .add_optimizer(Optimizer::new("grower", &grower).for_formats([Format::Png]));
        let path = write_temp_file("rupirate-optimizer-test8.png", TINY_PNG);
        let report = chain.clone().safe_output(true).optimize(&path).unwrap();
        assert_eq!(report.status, OutputStatus::KeptOriginal);
        assert_eq!(report.size_after, report.size_before);
        assert_eq!(std::fs::read(&path).unwrap(), TINY_PNG);
        // Without safe output the same optimizer grows the file in place.
        let report = chain.optimize(&path).unwrap();
        assert_eq!(report.status, OutputStatus::Written);
        assert_eq!(report.size_after, report.size_before + 8);
        remove(&path);
        remove(&grower);
    }

    #[test]
    fn safe_output_discards_the_candidate_when_an_optimizer_fails() {
        // The input lives in its own directory, so the "no stray working
        // copy" check cannot see other tests' in-flight temp files.
        let dir = std::env::temp_dir().join(format!("rupirate-opt-discard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("input.png");
        std::fs::write(&path, TINY_PNG).unwrap();
        let report = OptimizerChain::new()
            .pngquant("false")
            .optipng("true")
            .safe_output(true)
            .optimize(&path)
            .unwrap();
        assert_eq!(report.status, OutputStatus::Discarded);
        assert_eq!(report.size_after, report.size_before);
        assert_eq!(std::fs::read(&path).unwrap(), TINY_PNG);
        // No stray working copy is left behind next to the input.
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "input.png")
            .collect();
        assert!(leftovers.is_empty(), "leftovers: {leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_output_to_leaves_a_pre_existing_destination_untouched_on_failure() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-opt-discard-to-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("input.png");
        std::fs::write(&input, TINY_PNG).unwrap();
        let output = dir.join("output.png");
        std::fs::write(&output, b"previous output, do not touch").unwrap();
        let report = OptimizerChain::new()
            .pngquant("false")
            .optipng("true")
            .safe_output(true)
            .optimize_to(&input, &output)
            .unwrap();
        assert_eq!(report.status, OutputStatus::Discarded);
        assert_eq!(
            std::fs::read(&output).unwrap(),
            b"previous output, do not touch"
        );
        assert_eq!(std::fs::read(&input).unwrap(), TINY_PNG);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn optimize_to_leaves_the_input_untouched() {
        let input = write_temp_file("rupirate-optimizer-test10.png", TINY_PNG);
        let output = std::env::temp_dir().join("rupirate-optimizer-test10-out.png");
        remove(&output);
        let report = OptimizerChain::new()
            .pngquant("true")
            .optipng("true")
            .optimize_to(&input, &output)
            .unwrap();
        assert_eq!(report.path, input);
        assert_eq!(report.output_path, output);
        assert!(report.optimized);
        assert_eq!(std::fs::read(&input).unwrap(), TINY_PNG);
        assert!(output.exists());
        remove(&input);
        remove(&output);
        // A missing output directory is an error, not a silent skip.
        let input = write_temp_file("rupirate-optimizer-test10b.png", TINY_PNG);
        let err = OptimizerChain::new()
            .optimize_to(&input, "/tmp/definitely-not-a-real-dir-xyz/out.png")
            .unwrap_err();
        assert!(matches!(err, ImageError::Io(_)));
        remove(&input);
        // Optimizing to the same file is an in-place run.
        let path = write_temp_file("rupirate-optimizer-test10c.png", TINY_PNG);
        let report = OptimizerChain::new()
            .pngquant("true")
            .optipng("true")
            .optimize_to(&path, &path)
            .unwrap();
        assert_eq!(report.output_path, path);
        assert!(report.optimized);
        remove(&path);
    }

    #[test]
    fn security_safe_path_arg_and_empty_path_entry() {
        assert_eq!(
            safe_path_arg(Path::new("-evil.avif")),
            std::ffi::OsString::from("./-evil.avif")
        );
        assert_eq!(
            safe_path_arg(Path::new("photo.avif")),
            std::ffi::OsString::from("photo.avif")
        );
        // Empty PATH entries (cwd) never resolve a bare binary.
        assert_eq!(
            resolve_binary_in(
                Path::new("definitely-not-a-real-tool-xyz"),
                Some(std::ffi::OsStr::new(":/nonexistent-dir-xyz:"))
            ),
            None
        );
    }
}
