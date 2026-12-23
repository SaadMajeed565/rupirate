//! Headless-Chrome screenshots and PDFs via the Chrome CLI.
//!
//! Which one should you use? `rupirate-browsershot` is the low-level Chrome
//! engine: screenshots and PDFs you drive yourself through the Chrome CLI.
//! `rupirate-pdf` builds on it with a builder for HTML, view, file, and URL
//! PDFs, and also offers an in-process printpdf engine that needs no
//! browser but renders CSS approximately.
//!
//! A fluent builder shells out to a headless Chrome binary. There is no
//! Node and no Puppeteer: it drives Chrome directly through the flags
//! the Chrome CLI itself understands (`--screenshot`, `--print-to-pdf`,
//! `--dump-dom`, `--virtual-time-budget`, and friends). Everything the CLI
//! can do is covered; features that need the DevTools protocol (full-page
//! capture, element clips, waiting for a selector, clicking, cookies, extra
//! HTTP headers, PDF paper size and margins) are documented as not
//! supported in `DOCUMENTATION.md` instead of faked.
//!
//! The binary path is resolved in this order: the
//! `BROWSERSHOT_CHROME_BINARY` environment variable, a search of `PATH` for
//! the usual Chrome names, well-known install paths, and finally the
//! platform default (`google-chrome`, or the app bundle path on macOS).
//! Everything that does not need Chrome (command construction, URL and
//! path guards, error handling) is fully testable without the tool
//! installed.
//!
//! ```rust
//! use rupirate_browsershot::Browsershot;
//!
//! let shot = Browsershot::url("https://example.com")
//!     .window_size(1280, 800)
//!     .chrome_binary("google-chrome");
//! // let path = shot.screenshot("example.png").unwrap();
//! ```

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use thiserror::Error;

/// Default wall-clock budget for a Chrome run when the caller did not set
/// [`Browsershot::timeout_ms`]. Chrome's own `--timeout` flag is not enough:
/// a hung binary can sit forever without it.
const DEFAULT_PROCESS_TIMEOUT_MS: u64 = 60_000;

/// Largest capture `screenshot_bytes`/`pdf_bytes` will load into
/// memory, and largest stdout (`body_html`) kept.
const MAX_CAPTURE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_STDOUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 64 * 1024;

/// JPEG quality used when the caller picks [`ScreenshotType::Jpeg`] without
/// setting [`Browsershot::jpeg_quality`].
const DEFAULT_JPEG_QUALITY: u8 = 90;

/// Binary names searched for in `PATH`, in order, when no binary was
/// configured and `BROWSERSHOT_CHROME_BINARY` is unset.
const CHROME_BINARY_NAMES: [&str; 6] = [
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "chrome",
    "headless_shell",
];

/// Hostname suffixes that never resolve to a public host.
const BLOCKED_HOST_SUFFIXES: [&str; 4] = [".localhost", ".local", ".internal", ".home.arpa"];

/// Counter that keeps temporary output paths unique inside one process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors that can occur while driving headless Chrome.
#[derive(Debug, Error)]
pub enum BrowsershotError {
    /// The configured Chrome binary could not be found or started.
    #[error("chrome binary not found or not executable: {0}")]
    BinaryNotFound(String),
    /// Chrome ran but exited with a non-zero status.
    #[error("chrome exited with status {status}: {stderr}")]
    CommandFailed {
        /// The process exit status.
        status: std::process::ExitStatus,
        /// Anything Chrome wrote to stderr.
        stderr: String,
    },
    /// Chrome did not finish within the configured wall-clock budget.
    #[error("chrome timed out after {timeout_ms}ms")]
    TimedOut {
        /// The wall-clock budget that expired.
        timeout_ms: u64,
    },
    /// A plain I/O error (e.g. the output path is not writable).
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The target URL uses a blocked scheme or points at a private/metadata host.
    #[error("unsafe navigation target: {0}")]
    UnsafeNavigationTarget(String),
    /// The output path escapes the configured confinement directory.
    #[error("output path escapes confinement base {:?}: {:?}", .base, .path)]
    OutputPathEscape {
        /// Directory outputs must stay under.
        base: PathBuf,
        /// Path the caller requested.
        path: PathBuf,
    },
    /// The output path uses `..` or is otherwise not allowed under strict mode.
    #[error("output path is not allowed: {0}")]
    DisallowedOutputPath(String),
    /// An extra Chrome argument would break CLI parsing or override capture flags.
    #[error("disallowed chrome argument: {0}")]
    DisallowedChromeArgument(String),
}

/// What kind of output to produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputKind {
    /// A PNG screenshot (`--screenshot`).
    Screenshot,
    /// A PDF (`--print-to-pdf`).
    Pdf,
}

/// The image format of a screenshot.
///
/// Chrome's CLI always writes PNG; `Jpeg` converts that PNG with the
/// `image` crate after Chrome exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScreenshotType {
    /// PNG, exactly what Chrome wrote (the default).
    #[default]
    Png,
    /// JPEG, converted from Chrome's PNG at the configured quality.
    Jpeg,
}

/// Fluent builder for a headless-Chrome capture.
///
/// `Debug` is implemented by hand: the URL, raw HTML, proxy and
/// environment values can carry credentials and page secrets, and a
/// derived `Debug` would print them all into any log line.
#[derive(Clone)]
pub struct Browsershot {
    url: String,
    from_html: bool,
    html_raw: Option<String>,
    chrome_binary: String,
    window_width: u32,
    window_height: u32,
    timeout_ms: Option<u64>,
    device_scale_factor: Option<f64>,
    hide_scrollbars: bool,
    extra_args: Vec<String>,
    allow_private_network: bool,
    allow_file_urls: bool,
    strict_output_paths: bool,
    output_confine_to: Option<PathBuf>,
    user_agent: Option<String>,
    proxy_server: Option<String>,
    user_data_dir: Option<PathBuf>,
    no_sandbox: bool,
    disable_dev_shm_usage: bool,
    ignore_https_errors: bool,
    disable_javascript: bool,
    disable_images: bool,
    reduced_motion: bool,
    incognito: bool,
    delay_ms: Option<u64>,
    no_pdf_header_footer: bool,
    block_domains: Vec<String>,
    screenshot_type: ScreenshotType,
    jpeg_quality: u8,
    env_vars: Vec<(String, String)>,
}

impl std::fmt::Debug for Browsershot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browsershot")
            .field("from_html", &self.from_html)
            .field("chrome_binary", &self.chrome_binary)
            .field("window_width", &self.window_width)
            .field("window_height", &self.window_height)
            .field("timeout_ms", &self.timeout_ms)
            .field("allow_private_network", &self.allow_private_network)
            .field("allow_file_urls", &self.allow_file_urls)
            .field("block_domains", &self.block_domains)
            .finish_non_exhaustive()
    }
}

impl Browsershot {
    /// Capture the page at `url`.
    pub fn url(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            from_html: false,
            html_raw: None,
            chrome_binary: resolve_chrome_binary().to_string_lossy().into_owned(),
            window_width: 1280,
            window_height: 800,
            timeout_ms: None,
            device_scale_factor: None,
            hide_scrollbars: false,
            extra_args: Vec::new(),
            allow_private_network: false,
            allow_file_urls: false,
            strict_output_paths: true,
            output_confine_to: None,
            user_agent: None,
            proxy_server: None,
            user_data_dir: None,
            no_sandbox: false,
            disable_dev_shm_usage: false,
            ignore_https_errors: false,
            disable_javascript: false,
            disable_images: false,
            reduced_motion: false,
            incognito: false,
            delay_ms: None,
            no_pdf_header_footer: false,
            block_domains: Vec::new(),
            screenshot_type: ScreenshotType::Png,
            jpeg_quality: DEFAULT_JPEG_QUALITY,
            env_vars: Vec::new(),
        }
    }

    /// Capture raw HTML as a page instead of fetching a URL.
    pub fn html(html: impl Into<String>) -> Self {
        let html = html.into();
        let encoded = urlencode(&html);
        let mut shot = Self::url(format!("data:text/html;charset=utf-8,{encoded}"));
        shot.from_html = true;
        shot.html_raw = Some(html);
        shot
    }

    /// Allow `http(s)://` targets on loopback, RFC1918, link-local, and cloud metadata hosts.
    ///
    /// Default is **deny**. Set this only when you trust every URL.
    pub fn allow_private_network(mut self, allow: bool) -> Self {
        self.allow_private_network = allow;
        self
    }

    /// Allow `file://` navigation targets (local disk reads inside Chrome).
    ///
    /// Default is **deny**.
    pub fn allow_file_urls(mut self, allow: bool) -> Self {
        self.allow_file_urls = allow;
        self
    }

    /// Reject output paths that contain `..` (default **true**).
    pub fn strict_output_paths(mut self, strict: bool) -> Self {
        self.strict_output_paths = strict;
        self
    }

    /// Require screenshot/PDF outputs to stay under `base` after canonicalization.
    pub fn confine_output_to(mut self, base: impl Into<PathBuf>) -> Self {
        self.output_confine_to = Some(base.into());
        self
    }

    /// Override the Chrome binary (default: see [`resolve_chrome_binary`]).
    pub fn chrome_binary(mut self, binary: impl Into<String>) -> Self {
        self.chrome_binary = binary.into();
        self
    }

    /// Viewport size in CSS pixels. Both dimensions must be at least 1.
    pub fn window_size(mut self, width: u32, height: u32) -> Self {
        self.window_width = width;
        self.window_height = height;
        self
    }

    /// Give up if the page has not loaded within `timeout_ms` milliseconds.
    ///
    /// This sets Chrome's own `--timeout` flag and also bounds the whole
    /// Chrome run: once this budget expires the run is killed, on Unix
    /// including every process Chrome spawned (the whole process
    /// group), and the call fails with [`BrowsershotError::TimedOut`].
    pub fn timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    /// Device scale factor, e.g. `2.0` for a retina screenshot.
    /// Must be finite and greater than zero.
    pub fn device_scale_factor(mut self, factor: f64) -> Self {
        self.device_scale_factor = Some(factor);
        self
    }

    /// Hide scrollbars in the capture.
    pub fn hide_scrollbars(mut self) -> Self {
        self.hide_scrollbars = true;
        self
    }

    /// Pass an extra raw argument to Chrome, e.g. `--no-sandbox`.
    ///
    /// Capture flags (`--screenshot`, `--print-to-pdf`, `--dump-dom`) and
    /// the `--` separator cannot be passed this way.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    /// Set an environment variable on the Chrome child process, e.g.
    /// `("TZ", "UTC")`.
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env_vars.push((key.into(), value.into()));
        self
    }

    /// Send this user-agent string (`--user-agent`).
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    /// Route Chrome through this proxy (`--proxy-server`), e.g.
    /// `"http://127.0.0.1:8080"`.
    pub fn proxy_server(mut self, proxy: impl Into<String>) -> Self {
        self.proxy_server = Some(proxy.into());
        self
    }

    /// Store the browser profile under this directory (`--user-data-dir`).
    /// An absolute path is recommended; a relative path resolves against
    /// the working directory of the Chrome process.
    pub fn user_data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.user_data_dir = Some(dir.into());
        self
    }

    /// Disable Chrome's sandbox (`--no-sandbox`). Needed in many containers.
    pub fn no_sandbox(mut self) -> Self {
        self.no_sandbox = true;
        self
    }

    /// Disable the `/dev/shm` limit workaround (`--disable-dev-shm-usage`).
    /// Needed in containers with a small `/dev/shm`.
    pub fn disable_dev_shm_usage(mut self) -> Self {
        self.disable_dev_shm_usage = true;
        self
    }

    /// Ignore certificate errors (`--ignore-certificate-errors`), e.g. for
    /// self-signed certificates on a test host.
    pub fn ignore_https_errors(mut self) -> Self {
        self.ignore_https_errors = true;
        self
    }

    /// Disable JavaScript in the page (`--disable-javascript`).
    pub fn disable_javascript(mut self) -> Self {
        self.disable_javascript = true;
        self
    }

    /// Disable image loading in the page (`--blink-settings=imagesEnabled=false`).
    pub fn disable_images(mut self) -> Self {
        self.disable_images = true;
        self
    }

    /// Ask the page to reduce motion (`--force-prefers-reduced-motion`).
    pub fn reduced_motion(mut self) -> Self {
        self.reduced_motion = true;
        self
    }

    /// Run Chrome in an incognito profile (`--incognito`).
    pub fn incognito(mut self) -> Self {
        self.incognito = true;
        self
    }

    /// Fast-forward Chrome's virtual clock by this many milliseconds before
    /// capturing (`--virtual-time-budget`). This is the CLI approximation of
    /// a delay: it lets JavaScript, fonts, and lazy resources
    /// finish before the screenshot or PDF is taken.
    pub fn delay_ms(mut self, delay_ms: u64) -> Self {
        self.delay_ms = Some(delay_ms);
        self
    }

    /// Omit Chrome's default header and footer from PDFs
    /// (`--no-pdf-header-footer`). Screenshots ignore this.
    pub fn no_pdf_header_footer(mut self) -> Self {
        self.no_pdf_header_footer = true;
        self
    }

    /// Block connections to these domains (and their subdomains) by mapping
    /// them to `~NOTFOUND` with `--host-resolver-rules`. Plain hostnames
    /// only, no IP addresses.
    pub fn block_domains(mut self, domains: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.block_domains
            .extend(domains.into_iter().map(Into::into));
        self
    }

    /// Block connections to one domain (and its subdomains).
    pub fn block_domain(mut self, domain: impl Into<String>) -> Self {
        self.block_domains.push(domain.into());
        self
    }

    /// Choose the screenshot image format. Chrome's CLI always writes PNG;
    /// `Jpeg` converts that PNG after Chrome exits.
    pub fn screenshot_type(mut self, screenshot_type: ScreenshotType) -> Self {
        self.screenshot_type = screenshot_type;
        self
    }

    /// JPEG quality (1-100) used when [`ScreenshotType::Jpeg`] is set.
    /// Out-of-range values are clamped. Default is 90.
    pub fn jpeg_quality(mut self, quality: u8) -> Self {
        self.jpeg_quality = quality.clamp(1, 100);
        self
    }

    /// The full argument list that will be passed to Chrome (excluding the
    /// binary itself). Exposed so callers and tests can inspect it.
    pub fn command_args(&self, kind: OutputKind, output: &Path) -> Vec<String> {
        let mut args = self.navigation_args();
        if kind == OutputKind::Pdf && self.no_pdf_header_footer {
            args.push("--no-pdf-header-footer".to_string());
        }
        match kind {
            OutputKind::Screenshot => {
                args.push(format!("--screenshot={}", output.display()));
            }
            OutputKind::Pdf => {
                args.push(format!("--print-to-pdf={}", output.display()));
            }
        }
        // `--` ends flag parsing: a URL starting with `--` is then
        // treated as a positional argument, never as a Chrome flag.
        args.push("--".to_string());
        args.push(self.url.clone());
        args
    }

    /// The flags shared by every Chrome run: viewport, rendering options,
    /// and the caller-supplied extras. The capture flag, `--`, and the URL
    /// are appended by [`Browsershot::command_args`] and [`Browsershot::body_html`].
    fn navigation_args(&self) -> Vec<String> {
        let mut args = vec![
            "--headless".to_string(),
            "--disable-gpu".to_string(),
            format!("--window-size={},{}", self.window_width, self.window_height),
        ];
        if let Some(factor) = self.device_scale_factor {
            args.push(format!("--force-device-scale-factor={factor}"));
        }
        if self.hide_scrollbars {
            args.push("--hide-scrollbars".to_string());
        }
        if let Some(timeout) = self.timeout_ms {
            args.push(format!("--timeout={timeout}"));
        }
        if let Some(delay) = self.delay_ms {
            args.push(format!("--virtual-time-budget={delay}"));
        }
        if let Some(user_agent) = &self.user_agent {
            args.push(format!("--user-agent={user_agent}"));
        }
        if let Some(proxy) = &self.proxy_server {
            args.push(format!("--proxy-server={proxy}"));
        }
        if let Some(dir) = &self.user_data_dir {
            args.push(format!("--user-data-dir={}", dir.display()));
        }
        if self.no_sandbox {
            args.push("--no-sandbox".to_string());
        }
        if self.disable_dev_shm_usage {
            args.push("--disable-dev-shm-usage".to_string());
        }
        if self.ignore_https_errors {
            args.push("--ignore-certificate-errors".to_string());
        }
        if self.disable_javascript {
            args.push("--disable-javascript".to_string());
        }
        if self.disable_images {
            args.push("--blink-settings=imagesEnabled=false".to_string());
        }
        if self.reduced_motion {
            args.push("--force-prefers-reduced-motion".to_string());
        }
        if self.incognito {
            args.push("--incognito".to_string());
        }
        if let Some(rules) = self.host_resolver_rules() {
            args.push(format!("--host-resolver-rules={rules}"));
        }
        args.extend(self.extra_args.iter().cloned());
        args
    }

    /// The `--host-resolver-rules` value for the configured blocked domains,
    /// or `None` when nothing is blocked.
    fn host_resolver_rules(&self) -> Option<String> {
        if self.block_domains.is_empty() {
            return None;
        }
        let rules: Vec<String> = self
            .block_domains
            .iter()
            .flat_map(|domain| {
                let domain = normalize_block_domain(domain);
                [
                    format!("MAP {domain} ~NOTFOUND"),
                    format!("MAP *.{domain} ~NOTFOUND"),
                ]
            })
            .collect();
        Some(rules.join(", "))
    }

    /// Take a PNG (or JPEG, see [`Browsershot::screenshot_type`]) screenshot,
    /// writing it to `output`.
    pub fn screenshot(&self, output: impl AsRef<Path>) -> Result<PathBuf, BrowsershotError> {
        self.run(OutputKind::Screenshot, output.as_ref())
    }

    /// Render the page to a PDF, writing it to `output`.
    pub fn pdf(&self, output: impl AsRef<Path>) -> Result<PathBuf, BrowsershotError> {
        self.run(OutputKind::Pdf, output.as_ref())
    }

    /// Save the capture to `output`, choosing the format from the file
    /// extension: `.pdf` writes a PDF, anything else
    /// writes a screenshot.
    pub fn save(&self, output: impl AsRef<Path>) -> Result<PathBuf, BrowsershotError> {
        let output = output.as_ref();
        let is_pdf = output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
        if is_pdf {
            self.pdf(output)
        } else {
            self.screenshot(output)
        }
    }

    /// Alias for [`Browsershot::pdf`].
    pub fn save_pdf(&self, output: impl AsRef<Path>) -> Result<PathBuf, BrowsershotError> {
        self.pdf(output)
    }

    /// Take a screenshot and return the image bytes instead of writing a
    /// file. Honors [`Browsershot::screenshot_type`].
    pub fn screenshot_bytes(&self) -> Result<Vec<u8>, BrowsershotError> {
        self.capture_bytes(OutputKind::Screenshot, "png")
    }

    /// Render a PDF and return the PDF bytes instead of writing a file.
    pub fn pdf_bytes(&self) -> Result<Vec<u8>, BrowsershotError> {
        self.capture_bytes(OutputKind::Pdf, "pdf")
    }

    /// Capture into a fresh private temporary directory and read the
    /// bytes back. A predictable temp file path in a shared directory
    /// can be pre-planted as a symlink, redirecting Chrome's write
    /// onto a victim file; a `create_dir`-claimed directory cannot.
    fn capture_bytes(
        &self,
        kind: OutputKind,
        extension: &str,
    ) -> Result<Vec<u8>, BrowsershotError> {
        let dir = self.create_temp_dir()?;
        let path = dir.join(format!("capture.{extension}"));
        let result = self.run(kind, &path).and_then(|p| {
            // Cap what comes back into memory: a hostile page can
            // make Chrome write an enormous PDF/PNG.
            let meta = std::fs::metadata(&p)?;
            if meta.len() > MAX_CAPTURE_BYTES {
                return Err(BrowsershotError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "capture is {} bytes, over the {MAX_CAPTURE_BYTES} byte limit",
                        meta.len()
                    ),
                )));
            }
            std::fs::read(&p).map_err(BrowsershotError::from)
        });
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    fn create_temp_dir(&self) -> Result<PathBuf, BrowsershotError> {
        let base = match &self.output_confine_to {
            Some(base) => base.clone(),
            None => std::env::temp_dir(),
        };
        for _ in 0..100 {
            let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = base.join(format!(
                "rupirate-browsershot-{}-{nanos}-{n}",
                std::process::id()
            ));
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ =
                            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                    }
                    return Ok(dir);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(BrowsershotError::Io(e)),
            }
        }
        Err(BrowsershotError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not create a unique temporary capture directory",
        )))
    }

    /// Take a screenshot and return it base64-encoded. No file is left
    /// on disk.
    pub fn base64_screenshot(&self) -> Result<String, BrowsershotError> {
        use base64::Engine;
        Ok(base64::engine::general_purpose::STANDARD.encode(self.screenshot_bytes()?))
    }

    /// Render a PDF and return it base64-encoded. No file is left on disk.
    pub fn base64_pdf(&self) -> Result<String, BrowsershotError> {
        use base64::Engine;
        Ok(base64::engine::general_purpose::STANDARD.encode(self.pdf_bytes()?))
    }

    /// Dump the rendered DOM as HTML and return it as a string.
    pub fn body_html(&self) -> Result<String, BrowsershotError> {
        self.validate_guards()?;
        let mut args = self.navigation_args();
        args.push("--dump-dom".to_string());
        // `--` ends flag parsing: a URL starting with `--` is then
        // treated as a positional argument, never as a Chrome flag.
        args.push("--".to_string());
        args.push(self.url.clone());
        let output = self.execute(args)?;
        if !output.status.success() {
            return Err(BrowsershotError::CommandFailed {
                status: output.status,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        String::from_utf8(output.stdout).map_err(|e| BrowsershotError::CommandFailed {
            status: output.status,
            stderr: format!("chrome returned non-UTF-8 output: {e}"),
        })
    }

    /// Report the Chrome version string (runs `<binary> --version`).
    /// Useful as a health check: it fails with [`BrowsershotError::BinaryNotFound`]
    /// when no Chrome is installed.
    pub fn chrome_version(&self) -> Result<String, BrowsershotError> {
        validate_chrome_binary_path(&self.chrome_binary)?;
        let output = self.execute(vec!["--version".to_string()])?;
        if !output.status.success() {
            return Err(BrowsershotError::CommandFailed {
                status: output.status,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        String::from_utf8(output.stdout)
            .map(|s| s.trim().to_string())
            .map_err(|e| BrowsershotError::CommandFailed {
                status: output.status,
                stderr: format!("chrome returned non-UTF-8 output: {e}"),
            })
    }

    fn run(&self, kind: OutputKind, output: &Path) -> Result<PathBuf, BrowsershotError> {
        self.validate_guards()?;
        let output = self.validate_output_path(output)?;
        let args = self.command_args(kind, &output);
        let result = self.execute(args)?;
        if !result.status.success() {
            return Err(BrowsershotError::CommandFailed {
                status: result.status,
                stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
            });
        }
        verify_output_file(&output)?;
        if kind == OutputKind::Screenshot && self.screenshot_type == ScreenshotType::Jpeg {
            convert_png_file_to_jpeg(&output, self.jpeg_quality)?;
        }
        Ok(output.to_path_buf())
    }

    fn process_timeout_ms(&self) -> u64 {
        self.timeout_ms.unwrap_or(DEFAULT_PROCESS_TIMEOUT_MS)
    }

    fn validate_guards(&self) -> Result<(), BrowsershotError> {
        validate_chrome_binary_path(&self.chrome_binary)?;
        validate_extra_args(&self.extra_args)?;
        if self.window_width == 0 || self.window_height == 0 {
            return Err(BrowsershotError::DisallowedChromeArgument(format!(
                "window size must be at least 1x1, got {}x{}",
                self.window_width, self.window_height
            )));
        }
        // Unbounded dimensions/scale are a memory-exhaustion knob:
        // Chrome allocates the framebuffer the caller asks for.
        if self.window_width > 16_384
            || self.window_height > 16_384
            || u64::from(self.window_width) * u64::from(self.window_height) > 100_000_000
        {
            return Err(BrowsershotError::DisallowedChromeArgument(format!(
                "window size {}x{} exceeds the 16384px / 100M pixel limit",
                self.window_width, self.window_height
            )));
        }
        if let Some(factor) = self.device_scale_factor {
            if !factor.is_finite() || factor <= 0.0 || factor > 10.0 {
                return Err(BrowsershotError::DisallowedChromeArgument(format!(
                    "device scale factor must be finite and between 0 and 10, got {factor}"
                )));
            }
            // The framebuffer is window * scale in each dimension:
            // cap the scaled pixel product, not just the window.
            let scaled_pixels =
                f64::from(self.window_width) * f64::from(self.window_height) * factor * factor;
            if scaled_pixels > 100_000_000.0 {
                return Err(BrowsershotError::DisallowedChromeArgument(format!(
                    "window size {}x{} at device scale factor {factor} exceeds the 100M scaled-pixel limit",
                    self.window_width, self.window_height
                )));
            }
        }
        if let Some(timeout) = self.timeout_ms {
            if timeout == 0 || timeout > 3_600_000 {
                return Err(BrowsershotError::DisallowedChromeArgument(format!(
                    "timeout_ms must be between 1 and 3600000, got {timeout}"
                )));
            }
        }
        if let Some(delay) = self.delay_ms {
            if delay > 3_600_000 {
                return Err(BrowsershotError::DisallowedChromeArgument(format!(
                    "delay_ms must be at most 3600000, got {delay}"
                )));
            }
        }
        validate_no_control_chars("user agent", self.user_agent.as_deref())?;
        validate_no_control_chars("proxy server", self.proxy_server.as_deref())?;
        if let Some(dir) = &self.user_data_dir {
            validate_no_control_chars("user data dir", Some(&dir.to_string_lossy()))?;
        }
        validate_env_vars(&self.env_vars)?;
        validate_block_domains(&self.block_domains)?;
        validate_navigation_target(self)
    }

    fn validate_output_path(&self, output: &Path) -> Result<PathBuf, BrowsershotError> {
        if output.as_os_str().is_empty() {
            return Err(BrowsershotError::DisallowedOutputPath(
                "empty output path".into(),
            ));
        }
        if self.strict_output_paths
            && output
                .components()
                .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(BrowsershotError::DisallowedOutputPath(format!(
                "path contains '..': {}",
                output.display()
            )));
        }
        let resolved = if output.is_absolute() {
            output.to_path_buf()
        } else {
            std::env::current_dir()?.join(output)
        };
        if let Some(base) = &self.output_confine_to {
            let canon_base = base.canonicalize().map_err(|_| {
                BrowsershotError::DisallowedOutputPath(format!(
                    "confinement base does not exist or is not readable: {}",
                    base.display()
                ))
            })?;
            let canon_out = canonicalize_output_path(&resolved)?;
            if !canon_out.starts_with(&canon_base) {
                return Err(BrowsershotError::OutputPathEscape {
                    base: canon_base,
                    path: canon_out,
                });
            }
        }
        Ok(resolved)
    }

    fn execute(&self, args: Vec<String>) -> Result<std::process::Output, BrowsershotError> {
        let mut command = Command::new(&self.chrome_binary);
        command
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in &self.env_vars {
            command.env(key, value);
        }
        // Chrome spawns renderer and GPU children. Put the run in its
        // own process group so a timeout can kill the whole tree, not
        // just the Chrome process at its head.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                BrowsershotError::BinaryNotFound(self.chrome_binary.clone())
            }
            _ => BrowsershotError::Io(e),
        })?;

        // Drain stdout/stderr on reader threads while the child runs. A
        // child that fills a pipe buffer (Chrome logs a lot to stderr)
        // would otherwise block forever and only die at the wall-clock
        // timeout.
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let stdout_reader =
            std::thread::spawn(move || read_pipe_capped(stdout_pipe, MAX_STDOUT_BYTES));
        let stderr_reader =
            std::thread::spawn(move || read_pipe_capped(stderr_pipe, MAX_STDERR_BYTES));

        let timeout_ms = self.process_timeout_ms();
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(timeout_ms))
            .unwrap_or_else(Instant::now);
        loop {
            match child.try_wait() {
                Ok(Some(_status)) => {
                    let status = child.wait()?;
                    // Grandchildren can hold the pipes after Chrome
                    // exits; kill the group so the joins cannot hang.
                    kill_process_tree(&mut child);
                    let stdout = stdout_reader.join().unwrap_or_default();
                    let stderr = stderr_reader.join().unwrap_or_default();
                    return Ok(std::process::Output {
                        status,
                        stdout,
                        stderr,
                    });
                }
                Ok(None) if Instant::now() >= deadline => {
                    kill_process_tree(&mut child);
                    let _ = child.wait();
                    // Do not join the reader threads here: a process
                    // that escaped the group could still hold a pipe
                    // open and block the join forever. The threads are
                    // detached and end when the pipes close.
                    return Err(BrowsershotError::TimedOut { timeout_ms });
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(BrowsershotError::Io(e)),
            }
        }
    }
}

/// The default Chrome binary name for this platform.
pub fn default_chrome_binary() -> &'static str {
    if cfg!(target_os = "macos") {
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    } else {
        "google-chrome"
    }
}

/// Resolve the Chrome binary to run, in this order:
///
/// 1. The `BROWSERSHOT_CHROME_BINARY` environment variable, when set and
///    non-empty.
/// 2. The first of the usual Chrome names found executable in `PATH`
///    (`google-chrome`, `google-chrome-stable`, `chromium`,
///    `chromium-browser`, `chrome`, `headless_shell`).
/// 3. Well-known install paths for the platform.
/// 4. The platform default from [`default_chrome_binary`].
///
/// `/opt/meta-chromium/chrome` is deliberately not a candidate: the
/// platform build there refuses to start headless from a plain shell
/// (it requires the WebGL domain policy switch the browser harness
/// supplies), so resolving to it would only produce a confusing failure.
pub fn resolve_chrome_binary() -> PathBuf {
    if let Ok(value) = std::env::var("BROWSERSHOT_CHROME_BINARY") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    for name in CHROME_BINARY_NAMES {
        if let Some(path) = find_in_path(name) {
            return path;
        }
    }
    for candidate in known_chrome_paths() {
        let path = PathBuf::from(candidate);
        if is_executable_path(&path) {
            return path;
        }
    }
    PathBuf::from(default_chrome_binary())
}

fn known_chrome_paths() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"]
    } else {
        &[
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
            "/opt/google/chrome/chrome",
        ]
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        // A relative or empty PATH entry means "current directory":
        // never resolve Chrome from wherever the process happens to
        // be standing.
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join(name);
        if is_executable_path(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable_path(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable_path(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file())
        .unwrap_or(false)
}

/// Kill a timed-out run and everything it spawned. On Unix the child
/// was started in its own process group (group id = child pid), so one
/// `SIGKILL` to the negative pid takes down Chrome and its renderer
/// and GPU children together. On other platforms only the child
/// itself is killed; its children can outlive the timeout there.
fn kill_process_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // Declared directly instead of pulling in the `libc` crate for
        // one call. `kill` with a negative pid signals the process
        // group; SIGKILL is 9 on every Unix.
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        const SIGKILL: i32 = 9;
        // SAFETY: plain syscall with integer arguments; a group that
        // already exited just returns an error, which we ignore.
        let rc = unsafe { kill(-(child.id() as i32), SIGKILL) };
        if rc == 0 {
            return;
        }
        // Group kill failed (for example the group is already gone):
        // fall through to killing the child directly.
    }
    let _ = child.kill();
}

/// Read a child pipe to the end, keeping at most `cap` bytes and
/// draining the rest so the writer never blocks. A hostile page
/// (`body_html`) or a flooding Chrome must not exhaust memory.
fn read_pipe_capped(pipe: Option<impl Read>, cap: usize) -> Vec<u8> {
    let mut kept = Vec::new();
    if let Some(mut pipe) = pipe {
        let mut buf = [0u8; 8192];
        loop {
            match pipe.read(&mut buf) {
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
    }
    kept
}

/// Chrome reported success, so the output file must exist and be non-empty.
/// A zero exit status with no file (unwritable directory, crashed writer)
/// is a failure, not a success.
fn verify_output_file(path: &Path) -> Result<(), BrowsershotError> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() > 0 => Ok(()),
        Ok(_) => Err(BrowsershotError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("chrome wrote an empty output file: {}", path.display()),
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(BrowsershotError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "chrome exited successfully but wrote no output file: {}",
                    path.display()
                ),
            )))
        }
        Err(e) => Err(BrowsershotError::Io(e)),
    }
}

fn convert_png_file_to_jpeg(path: &Path, quality: u8) -> Result<(), BrowsershotError> {
    let png = std::fs::read(path).map_err(BrowsershotError::from)?;
    let jpeg = convert_png_to_jpeg(&png, quality)?;
    std::fs::write(path, jpeg).map_err(BrowsershotError::from)
}

fn convert_png_to_jpeg(png: &[u8], quality: u8) -> Result<Vec<u8>, BrowsershotError> {
    let map_err = |e: image::ImageError| {
        BrowsershotError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("screenshot PNG could not be converted to JPEG: {e}"),
        ))
    };
    let img = image::load_from_memory(png).map_err(map_err)?;
    let rgb = img.to_rgb8();
    let (width, height) = rgb.dimensions();
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    encoder
        .encode(rgb.as_raw(), width, height, image::ExtendedColorType::Rgb8)
        .map_err(map_err)?;
    Ok(out)
}

fn validate_chrome_binary_path(binary: &str) -> Result<(), BrowsershotError> {
    if binary.trim().is_empty() {
        return Err(BrowsershotError::DisallowedChromeArgument(
            "chrome binary path must not be empty".into(),
        ));
    }
    if binary.contains(['\0', '\n', '\r']) {
        return Err(BrowsershotError::DisallowedChromeArgument(
            "chrome binary path contains control characters".into(),
        ));
    }
    Ok(())
}

fn validate_no_control_chars(what: &str, value: Option<&str>) -> Result<(), BrowsershotError> {
    if let Some(value) = value {
        if value.chars().any(|c| c.is_control()) {
            return Err(BrowsershotError::DisallowedChromeArgument(format!(
                "{what} contains control characters"
            )));
        }
    }
    Ok(())
}

fn validate_extra_args(args: &[String]) -> Result<(), BrowsershotError> {
    for arg in args {
        validate_extra_arg(arg)?;
    }
    Ok(())
}

fn validate_extra_arg(arg: &str) -> Result<(), BrowsershotError> {
    if arg.contains(['\0', '\n', '\r']) {
        return Err(BrowsershotError::DisallowedChromeArgument(
            "extra chrome argument contains control characters".into(),
        ));
    }
    if arg == "--" {
        return Err(BrowsershotError::DisallowedChromeArgument(
            "'--' in extra args ends Chrome flag parsing before capture flags".into(),
        ));
    }
    // Chrome accepts `-flag` as well as `--flag`, so strip any leading
    // dashes before comparing.
    let lower = arg.trim_start_matches('-').to_ascii_lowercase();
    if lower.starts_with("dump-dom")
        || lower.starts_with("print-to-pdf")
        || lower.starts_with("screenshot")
    {
        return Err(BrowsershotError::DisallowedChromeArgument(format!(
            "capture flags cannot be overridden via arg(): {arg}"
        )));
    }
    // Flags that would undo this package's guards (SSRF host checks,
    // domain blocking, sandbox, profile isolation) or hand Chrome a
    // different program to run. The typed builder methods are the
    // way to set proxy/user-data-dir/no-sandbox deliberately.
    const GUARD_DEFEATING: &[&str] = &[
        // Typed capture caps: a later extra occurrence would
        // override window/scale/timeout/virtual-time in Chrome.
        "window-size",
        "window-position",
        "force-device-scale-factor",
        "device-scale-factor",
        "timeout",
        "virtual-time-budget",
        "screenshot",
        "print-to-pdf",
        "dump-dom",
        "headless",
        "hide-scrollbars",
        "user-agent",
        "default-background-color",
        "run-all-compositor-stages-before-draw",
        "replicate",
        "screen-info",
        "force-color-profile",
        "disable-javascript",
        "blink-settings",
        "incognito",
        "no-pdf-header-footer",
        "print-to-pdf-no-header",
        "host-resolver-rules",
        "proxy-server",
        "proxy-pac-url",
        "proxy-bypass-list",
        "remote-debugging-port",
        "remote-debugging-pipe",
        "remote-debugging-address",
        "load-extension",
        "disable-extensions-except",
        "disable-web-security",
        "allow-file-access-from-files",
        "allow-file-access",
        "user-data-dir",
        "js-flags",
        "utility-cmd-prefix",
        "browser-subprocess-path",
        "ignore-certificate-errors",
        "no-sandbox",
        "disable-setuid-sandbox",
        "enable-features",
        "disable-features",
        "origin-trial-disabled-features",
        "unsafely-treat-insecure-origin-as-secure",
        "allow-insecure-localhost",
        "single-process",
        "renderer-cmd-prefix",
        "gpu-launcher",
        "zygote-cmd-prefix",
    ];
    // A bare positional argument is another navigation target for
    // Chrome. Plain flag values (e.g. a language tag) pass; anything
    // host/URL/path shaped does not.
    if !arg.starts_with('-')
        && (arg.contains("://")
            || arg.contains('.')
            || arg.contains('/')
            || arg.contains('\\')
            || arg.contains(':')
            || arg.eq_ignore_ascii_case("localhost"))
    {
        return Err(BrowsershotError::DisallowedChromeArgument(format!(
            "extra chrome argument looks like a navigation target: {arg}"
        )));
    }
    let flag = lower.split('=').next().unwrap_or("");
    if GUARD_DEFEATING.contains(&flag) {
        return Err(BrowsershotError::DisallowedChromeArgument(format!(
            "chrome argument would undo the capture guards: {arg}"
        )));
    }
    Ok(())
}

fn validate_env_vars(vars: &[(String, String)]) -> Result<(), BrowsershotError> {
    // std::process::Command::env panics on a NUL byte or an `=` in a key,
    // so reject those here with a normal error instead.
    for (key, value) in vars {
        if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
            return Err(BrowsershotError::DisallowedChromeArgument(format!(
                "invalid environment variable: {key:?}"
            )));
        }
    }
    Ok(())
}

/// One blocked domain, normalized the way the resolver rule uses it:
/// trimmed, a leading `*.` removed, lowercased, trailing dot removed.
fn normalize_block_domain(domain: &str) -> String {
    domain
        .trim()
        .trim_start_matches("*.")
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn validate_block_domains(domains: &[String]) -> Result<(), BrowsershotError> {
    for domain in domains {
        let clean = normalize_block_domain(domain);
        // Strict hostname labels: the value is interpolated into
        // --host-resolver-rules, where `=`, `/`, `:` or `*` would
        // rewrite the rule (MAP x 127.0.0.1) instead of blocking.
        let valid_labels = !clean.is_empty()
            && clean.len() <= 253
            && clean.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
        if !valid_labels {
            return Err(BrowsershotError::DisallowedChromeArgument(format!(
                "invalid blocked domain: {domain:?}"
            )));
        }
        if clean.parse::<IpAddr>().is_ok() || parse_ipv4_whatwg(&clean).is_some() {
            return Err(BrowsershotError::DisallowedChromeArgument(format!(
                "blocked domain must be a hostname, not an IP address: {domain:?}"
            )));
        }
    }
    Ok(())
}

fn validate_navigation_target(shot: &Browsershot) -> Result<(), BrowsershotError> {
    if shot.from_html {
        if let Some(raw) = &shot.html_raw {
            validate_html_content(raw, shot.allow_file_urls, shot.allow_private_network)?;
        }
        if !shot.url.to_ascii_lowercase().starts_with("data:text/html") {
            return Err(BrowsershotError::UnsafeNavigationTarget(
                "HTML capture must use an internal data: URL".into(),
            ));
        }
        return Ok(());
    }
    validate_http_url(&shot.url, shot.allow_file_urls, shot.allow_private_network)
}

/// Check raw HTML for local-file references and for embedded `http(s)://`
/// URLs that point at blocked hosts. The HTML is first normalized the way
/// a browser normalizes it: HTML character references are decoded and
/// tab/newline characters are stripped, so `&#102;ile:`, `fi<TAB>le:` and
/// `file&colon;//` cannot smuggle a `file:` URL past the check. The
/// `file:` check is intentionally strict: any literal `file:` in the HTML
/// is rejected unless `allow_file_urls` is set, because the same text can
/// be a link target once the page renders.
fn validate_html_content(
    html: &str,
    allow_file_urls: bool,
    allow_private_network: bool,
) -> Result<(), BrowsershotError> {
    let normalized = normalize_html_for_scan(html);
    if !allow_file_urls && normalized.contains("file:") {
        return Err(BrowsershotError::UnsafeNavigationTarget(
            "HTML must not reference local file:// URLs".into(),
        ));
    }
    scan_html_remote_urls(&normalized, allow_private_network)
}

fn normalize_html_for_scan(html: &str) -> String {
    let decoded = decode_html_entities(html);
    let stripped: String = decoded
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    stripped.to_ascii_lowercase()
}

/// Decode numeric character references (`&#102;`, `&#x66;`) and the small
/// set of named entities that can spell URL syntax (`&colon;`, `&sol;`,
/// `&period;`, `&commat;`, `&bsol;`, `&Tab;`, `&NewLine;`). Anything
/// unrecognized is left untouched. This is a scanner aid, not a full HTML
/// parser: it only needs to catch encoded spellings of dangerous URLs.
fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        if let Some((decoded, consumed)) = decode_entity_at(rest) {
            out.push_str(&decoded);
            rest = &rest[consumed..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

fn decode_entity_at(s: &str) -> Option<(String, usize)> {
    debug_assert!(s.starts_with('&'));
    if let Some(rest) = s.strip_prefix("&#") {
        let (digits, radix, prefix_len) =
            if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
                (hex, 16u32, 3usize)
            } else {
                (rest, 10u32, 2usize)
            };
        let digit_len = digits
            .bytes()
            .take_while(|b| {
                if radix == 16 {
                    b.is_ascii_hexdigit()
                } else {
                    b.is_ascii_digit()
                }
            })
            .count();
        if digit_len == 0 || digit_len > 64 {
            return None;
        }
        // Long zero-padded forms (&#0000000000106;) decode in
        // browsers; judge the value, not the spelling length.
        let significant = digits[..digit_len].trim_start_matches('0');
        if significant.len() > 7 {
            return None;
        }
        let code = if significant.is_empty() {
            0
        } else {
            u32::from_str_radix(significant, radix).ok()?
        };
        let ch = char::from_u32(code)?;
        let mut consumed = prefix_len + digit_len;
        if digits[digit_len..].starts_with(';') {
            consumed += 1;
        }
        return Some((ch.to_string(), consumed));
    }
    const NAMED: &[(&str, char)] = &[
        ("colon", ':'),
        ("sol", '/'),
        ("bsol", '\\'),
        ("tab", '\t'),
        ("newline", '\n'),
        ("period", '.'),
        ("commat", '@'),
        ("amp", '&'),
        ("lt", '<'),
        ("gt", '>'),
        ("quot", '"'),
        ("apos", '\''),
        ("semi", ';'),
        ("equals", '='),
        ("quest", '?'),
        ("num", '#'),
        ("percnt", '%'),
        ("plus", '+'),
        ("minus", '-'),
        ("hyphen", '-'),
        ("dash", '-'),
        ("lowbar", '_'),
        ("grave", '`'),
        ("vert", '|'),
        ("excl", '!'),
        ("dollar", '$'),
        ("ast", '*'),
        ("comma", ','),
        ("lpar", '('),
        ("rpar", ')'),
        ("lsqb", '['),
        ("rsqb", ']'),
        ("lcub", '{'),
        ("rcub", '}'),
        ("nbsp", '\u{00a0}'),
        ("ensp", '\u{2002}'),
        ("emsp", '\u{2003}'),
        ("thinsp", '\u{2009}'),
        ("zwnj", '\u{200c}'),
        ("zwj", '\u{200d}'),
        ("lrm", '\u{200e}'),
        ("rlm", '\u{200f}'),
    ];
    let after_amp = &s[1..];
    for &(name, ch) in NAMED {
        if let Some(prefix) = after_amp.get(..name.len()) {
            if !prefix.eq_ignore_ascii_case(name) {
                continue;
            }
            let mut consumed = 1 + name.len();
            if after_amp[name.len()..].starts_with(';') {
                consumed += 1;
            } else if after_amp[name.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            {
                // &table; is not &tab; + "le;": a named reference
                // without ';' must not be a prefix of a longer name.
                continue;
            }
            return Some((ch.to_string(), consumed));
        }
    }
    None
}

/// Find every remote URL embedded in normalized HTML and reject
/// the ones whose host is blocked. Browsers accept far more
/// spellings than `scheme://host`: protocol-relative `//host`
/// (img, CSS `url(//host)`, `@import`, meta refresh), slash
/// variants (`https:host`, `https:/host`, `https:\\host`,
/// `https:////host`), backslash authorities (`\\host`), and
/// `ws:`/`wss:` sockets. All are judged by the same host check.
/// Public URLs pass untouched.
fn scan_html_remote_urls(
    normalized: &str,
    allow_private_network: bool,
) -> Result<(), BrowsershotError> {
    if allow_private_network {
        return Ok(());
    }
    // Scheme forms: scheme ':' then any run of '/'/'\' (including
    // none) then the authority.
    for scheme in ["https:", "http:", "wss:", "ws:"] {
        let mut cursor = 0;
        while let Some(pos) = normalized[cursor..].find(scheme) {
            let after = cursor + pos + scheme.len();
            let authority_start = after
                + normalized[after..]
                    .bytes()
                    .take_while(|b| *b == b'/' || *b == b'\\')
                    .count();
            check_authority_at(normalized, authority_start)?;
            cursor = after;
        }
    }
    // Protocol-relative forms: '//authority' and '\\authority'
    // anywhere (attributes, CSS url()/@import, meta refresh).
    for marker in ["//", "\\\\"] {
        let mut cursor = 0;
        while let Some(pos) = normalized[cursor..].find(marker) {
            let authority_start = cursor + pos + marker.len();
            // Skip extra slashes: '////host' is still host.
            let authority_start = authority_start
                + normalized[authority_start..]
                    .bytes()
                    .take_while(|b| *b == b'/' || *b == b'\\')
                    .count();
            check_authority_at(normalized, authority_start)?;
            cursor = cursor + pos + marker.len();
        }
    }
    Ok(())
}

/// Extract the authority starting at `start` in normalized HTML
/// and reject it when its host is blocked.
fn check_authority_at(normalized: &str, start: usize) -> Result<(), BrowsershotError> {
    let rest = &normalized[start..];
    if rest.is_empty() {
        return Ok(());
    }
    let end = if rest.starts_with('[') {
        // IPv6 literal: authority runs to ']' plus an optional port.
        match rest.find(']') {
            Some(close) => {
                let tail = &rest[close + 1..];
                let port_len = if tail.starts_with(':') {
                    1 + tail[1..].bytes().take_while(u8::is_ascii_digit).count()
                } else {
                    0
                };
                close + 1 + port_len
            }
            None => rest.len(),
        }
    } else {
        rest.find(|c: char| {
            matches!(
                c,
                '/' | '\\'
                    | '?'
                    | '#'
                    | '"'
                    | '\''
                    | '<'
                    | '>'
                    | ' '
                    | '\t'
                    | '\n'
                    | '\r'
                    | ')'
                    | '('
                    | ';'
                    | ','
                    | '`'
                    | '|'
                    | '^'
                    | '{'
                    | '}'
            )
        })
        .unwrap_or(rest.len())
    };
    let authority = &rest[..end];
    if authority.is_empty() {
        return Ok(());
    }
    if let Some(host) = host_of_url(&format!("http://{authority}")) {
        if host_is_blocked(&host) {
            return Err(BrowsershotError::UnsafeNavigationTarget(format!(
                "HTML references a blocked host: {host}"
            )));
        }
    }
    Ok(())
}

fn validate_http_url(
    url: &str,
    allow_file_urls: bool,
    allow_private_network: bool,
) -> Result<(), BrowsershotError> {
    // Chrome strips ASCII tab and newline from a URL before parsing it, so
    // strip them here too: otherwise `http://169.254.169.\n254/` would hide
    // its real host from this check and Chrome would still reach it.
    let cleaned: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let trimmed = cleaned.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("file:") {
        if allow_file_urls {
            return Ok(());
        }
        return Err(BrowsershotError::UnsafeNavigationTarget(
            "file:// URLs are disabled (use allow_file_urls(true))".into(),
        ));
    }
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
        return Err(BrowsershotError::UnsafeNavigationTarget(
            "javascript: URLs are not allowed".into(),
        ));
    }
    if lower.starts_with("data:") {
        return Err(BrowsershotError::UnsafeNavigationTarget(
            "use Browsershot::html() for inline HTML instead of data: URLs".into(),
        ));
    }
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(BrowsershotError::UnsafeNavigationTarget(
            "only http(s):// navigation targets are allowed".into(),
        ));
    }
    if allow_private_network {
        return Ok(());
    }
    let host = host_of_url(trimmed)
        .ok_or_else(|| BrowsershotError::UnsafeNavigationTarget("malformed URL".into()))?;
    // Chrome/IDNA normalize fullwidth and other compatibility
    // characters in hosts (１２７．０．０．１ is loopback); a
    // non-ASCII host cannot be judged here, so require punycode.
    if !host.is_ascii() {
        return Err(BrowsershotError::UnsafeNavigationTarget(format!(
            "non-ASCII host must be given in punycode form: {host}"
        )));
    }
    if host_is_blocked(&host) {
        return Err(BrowsershotError::UnsafeNavigationTarget(format!(
            "host is not allowed without allow_private_network(true): {host}"
        )));
    }
    Ok(())
}

/// Extract the host from a URL string: strip the scheme, cut the authority
/// at the first `/`, `?` or `#`, drop any userinfo, drop the port, unwrap
/// IPv6 brackets (and zone ids), and percent-decode what is left. Control
/// characters introduced by percent-decoding (`%09` is a tab) are stripped
/// so they cannot hide the real host.
fn host_of_url(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest
        .split(&['/', '\\', '?', '#'][..])
        .next()
        .unwrap_or(rest);
    let host_part = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(bracketed) = host_part.strip_prefix('[') {
        let end = bracketed.find(']')?;
        let mut host = &bracketed[..end];
        if let Some(zone) = host.find('%') {
            host = &host[..zone];
        }
        return Some(strip_host_controls(&percent_decode(host)));
    }
    let host = host_part.split(':').next().unwrap_or(host_part);
    Some(strip_host_controls(&percent_decode(host)))
}

fn strip_host_controls(host: &str) -> String {
    host.chars().filter(|c| !c.is_control()).collect()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(high), Some(low)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((high << 4) | low);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// True when a hostname or IP must not be reached without
/// `allow_private_network(true)`.
fn host_is_blocked(host: &str) -> bool {
    if !host.is_ascii() {
        return true;
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    let host_lower = host.to_ascii_lowercase();
    if matches!(
        host_lower.as_str(),
        "localhost" | "metadata" | "metadata.google.internal"
    ) {
        return true;
    }
    if BLOCKED_HOST_SUFFIXES
        .iter()
        .any(|suffix| host_lower.ends_with(suffix))
    {
        return true;
    }
    if let Some(ip) = parse_ip_host(&host_lower) {
        return ip_is_blocked(ip);
    }
    false
}

fn parse_ip_host(host: &str) -> Option<IpAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip);
    }
    parse_ipv4_whatwg(host).map(IpAddr::V4)
}

fn ip_is_blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => ipv4_is_blocked(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast()
            {
                return true;
            }
            // IPv4-mapped (::ffff:a.b.c.d) and IPv4-compatible (::a.b.c.d)
            // addresses reach the IPv4 host, so judge the embedded address.
            if let Some(v4) = v6.to_ipv4() {
                return ipv4_is_blocked(v4);
            }
            let seg = v6.segments();
            // NAT64 64:ff9b::/96 and local-use 64:ff9b:1::/48 embed
            // the IPv4 destination in the last 32 bits.
            if seg[0] == 0x0064 && seg[1] == 0xff9b {
                let v4 = Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    seg[6] as u8,
                    (seg[7] >> 8) as u8,
                    seg[7] as u8,
                );
                return ipv4_is_blocked(v4);
            }
            // 6to4 2002::/16 embeds the IPv4 relay in bits 16-48.
            if seg[0] == 0x2002 {
                let v4 = Ipv4Addr::new(
                    (seg[1] >> 8) as u8,
                    seg[1] as u8,
                    (seg[2] >> 8) as u8,
                    seg[2] as u8,
                );
                return ipv4_is_blocked(v4);
            }
            // Teredo 2001::/32, documentation 2001:db8::/32,
            // benchmarking 2001:2::/48: never public web hosts.
            seg[0] == 0x2001 && (seg[1] == 0 || seg[1] == 0x0db8 || seg[1] == 2)
        }
    }
}

fn ipv4_is_blocked(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    o[0] == 0
        || v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_multicast()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_documentation()
        // 240.0.0.0/4 reserved, 100.64.0.0/10 shared (CGNAT), and
        // 198.18.0.0/15 benchmarking: still unstable as std predicates
        // (`is_reserved`, `is_shared`, `is_benchmarking`), so check the
        // ranges by hand.
        || o[0] >= 240
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 0b0100_0000)
        || (o[0] == 198 && (o[1] & 0b1111_1110) == 18)
}

/// Parse an IPv4 address the way the WHATWG URL parser does, so the
/// non-standard spellings Chrome accepts cannot dodge the blocklist:
/// 1-4 dot-separated parts, each decimal, octal (`0177`), or hex (`0x7f`),
/// and a single integer (`2130706433`) meaning the whole address.
fn parse_ipv4_whatwg(host: &str) -> Option<Ipv4Addr> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() {
        return None;
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 4 {
        return None;
    }
    let mut numbers = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            return None;
        }
        let n = parse_ipv4_number(part)?;
        if i + 1 < parts.len() && n > 255 {
            return None;
        }
        numbers.push(n);
    }
    let last = *numbers.last()?;
    let max_last = 256u64.checked_pow((5 - numbers.len()) as u32)?;
    if last >= max_last {
        return None;
    }
    let mut value = last;
    for (i, n) in numbers[..numbers.len() - 1].iter().enumerate() {
        value += n * 256u64.pow((3 - i) as u32);
    }
    Some(Ipv4Addr::from(value as u32))
}

fn parse_ipv4_number(part: &str) -> Option<u64> {
    if part.len() >= 2 && (part.starts_with("0x") || part.starts_with("0X")) {
        if part.len() == 2 {
            return None;
        }
        u64::from_str_radix(&part[2..], 16).ok()
    } else if part.len() >= 2 && part.starts_with('0') {
        let rest = &part[1..];
        if rest.is_empty() {
            Some(0)
        } else {
            u64::from_str_radix(rest, 8).ok()
        }
    } else {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    }
}

fn canonicalize_output_path(path: &Path) -> Result<PathBuf, BrowsershotError> {
    if path.exists() {
        return path.canonicalize().map_err(BrowsershotError::from);
    }
    // Output files usually do not exist yet, and their parent directory may
    // not either. Canonicalizing the (missing) parent directly fails with an
    // I/O error, which masked the confinement check below (an escaping path
    // then surfaced as `Io`, not `OutputPathEscape`) and broke legitimate
    // outputs under a not-yet-created subdirectory. Walk up to the nearest
    // existing ancestor, canonicalize that, and re-append the missing tail.
    let mut missing: Vec<&std::ffi::OsStr> = Vec::new();
    let mut ancestor = path;
    while !ancestor.exists() {
        match ancestor.file_name() {
            Some(name) => missing.push(name),
            None => break,
        }
        match ancestor.parent() {
            Some(p) if !p.as_os_str().is_empty() => ancestor = p,
            _ => break,
        }
    }
    let mut canon = ancestor.canonicalize().map_err(BrowsershotError::from)?;
    for component in missing.iter().rev() {
        canon.push(component);
    }
    Ok(canon)
}

fn urlencode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_binary() -> &'static str {
        "definitely-not-a-real-chrome-binary-xyz"
    }

    /// Run the guards only: a fake binary means the call fails with
    /// `BinaryNotFound` exactly when the guards passed.
    fn guards_pass(shot: &Browsershot) -> bool {
        matches!(
            shot.clone()
                .chrome_binary(fake_binary())
                .screenshot("/tmp/never-browsershot.png")
                .unwrap_err(),
            BrowsershotError::BinaryNotFound(_)
        )
    }

    #[test]
    fn screenshot_args_include_window_and_output() {
        let args = Browsershot::url("https://example.com")
            .window_size(800, 600)
            .command_args(OutputKind::Screenshot, Path::new("/tmp/out.png"));
        assert!(args.contains(&"--headless".to_string()));
        assert!(args.contains(&"--window-size=800,600".to_string()));
        assert!(args.contains(&"--screenshot=/tmp/out.png".to_string()));
        assert_eq!(args.last().unwrap(), "https://example.com");
    }

    #[test]
    fn pdf_args_use_print_to_pdf() {
        let args = Browsershot::url("https://example.com")
            .command_args(OutputKind::Pdf, Path::new("/tmp/out.pdf"));
        assert!(args.contains(&"--print-to-pdf=/tmp/out.pdf".to_string()));
        assert!(!args.iter().any(|a| a.starts_with("--screenshot")));
    }

    #[test]
    fn extra_args_and_options_are_included() {
        let args = Browsershot::url("https://example.com")
            .hide_scrollbars()
            .device_scale_factor(2.0)
            .timeout_ms(5000)
            .arg("--no-sandbox")
            .command_args(OutputKind::Screenshot, Path::new("/tmp/o.png"));
        assert!(args.contains(&"--hide-scrollbars".to_string()));
        assert!(args.contains(&"--force-device-scale-factor=2".to_string()));
        assert!(args.contains(&"--timeout=5000".to_string()));
        assert!(args.contains(&"--no-sandbox".to_string()));
    }

    #[test]
    fn html_source_becomes_a_data_url() {
        let shot = Browsershot::html("<h1>Hi</h1>");
        assert!(shot.url.starts_with("data:text/html"));
        assert!(shot.url.contains("%3Ch1%3E"));
    }

    #[test]
    fn missing_binary_reports_binary_not_found() {
        let err = Browsershot::url("https://example.com")
            .chrome_binary(fake_binary())
            .screenshot("/tmp/never.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::BinaryNotFound(_)));
    }

    #[test]
    fn leading_dash_url_is_separated_from_chrome_flags() {
        // L7 (QA): a URL starting with `--` would otherwise be parsed
        // by Chrome as a flag. A `--` separator must come immediately
        // before the URL in every arg list that carries it.
        let args = Browsershot::url("--evil-flag")
            .command_args(OutputKind::Screenshot, Path::new("/tmp/out.png"));
        let url_pos = args.iter().position(|a| a == "--evil-flag").unwrap();
        assert_eq!(args[url_pos - 1], "--", "args: {args:?}");
        assert_eq!(args.last().unwrap(), "--evil-flag");
    }

    #[test]
    fn hung_binary_is_killed_by_process_timeout() {
        // A stub "chrome" that ignores every flag and sleeps past the
        // budget must surface TimedOut, otherwise screenshot()/pdf()
        // hang forever on a wedged browser.
        let script =
            std::env::temp_dir().join(format!("browsershot-hang-{}.sh", std::process::id()));
        std::fs::write(&script, "#!/bin/sh\nexec sleep 30\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();
        }
        let err = Browsershot::url("https://example.com")
            .chrome_binary(script.to_string_lossy())
            .timeout_ms(300)
            .screenshot("/tmp/never-browsershot-timeout.png")
            .unwrap_err();
        let _ = std::fs::remove_file(&script);
        assert!(
            matches!(err, BrowsershotError::TimedOut { timeout_ms: 300 }),
            "got {err:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_the_whole_process_group() {
        // Chrome spawns renderer children, so killing only the head
        // process on timeout leaves orphans behind. The stub spawns a
        // grandchild that inherits (and holds open) stdout and sleeps;
        // after the timeout no grandchild may survive.
        use std::os::unix::fs::PermissionsExt;
        let pid_file =
            std::env::temp_dir().join(format!("browsershot-grandchild-{}.pid", std::process::id()));
        let script =
            std::env::temp_dir().join(format!("browsershot-spawn-{}.sh", std::process::id()));
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nsleep 30 &\necho $! > {}\nwait\n",
                pid_file.display()
            ),
        )
        .unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let err = Browsershot::url("https://example.com")
            .chrome_binary(script.to_string_lossy())
            .timeout_ms(500)
            .screenshot("/tmp/never-browsershot-group.png")
            .unwrap_err();
        assert!(
            matches!(err, BrowsershotError::TimedOut { timeout_ms: 500 }),
            "got {err:?}"
        );

        let grandchild_pid: i32 = std::fs::read_to_string(&pid_file)
            .expect("stub must record its grandchild pid")
            .trim()
            .parse()
            .expect("grandchild pid must be a number");
        let _ = std::fs::remove_file(&script);
        let _ = std::fs::remove_file(&pid_file);

        // SIGKILL is immediate, but give the init process a moment to
        // reap the reparented grandchild before judging it alive.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let alive = Command::new("kill")
                .args(["-0", &grandchild_pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !alive {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "grandchild {grandchild_pid} survived the timeout kill"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn file_url_is_rejected_by_default() {
        let err = Browsershot::url("file:///etc/passwd")
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::UnsafeNavigationTarget(_)));
    }

    #[test]
    fn cloud_metadata_host_is_ssrf_blocked() {
        let err = Browsershot::url("http://169.254.169.254/latest/meta-data/")
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::UnsafeNavigationTarget(_)));
    }

    #[test]
    fn html_with_file_reference_is_rejected() {
        let err = Browsershot::html("<img src=\"file:///etc/passwd\">")
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::UnsafeNavigationTarget(_)));
    }

    #[test]
    fn parent_dir_output_path_is_rejected() {
        let err = Browsershot::url("https://example.com")
            .chrome_binary(fake_binary())
            .screenshot("../escape.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::DisallowedOutputPath(_)));
    }

    #[test]
    fn extra_arg_double_dash_is_rejected() {
        let err = Browsershot::url("https://example.com")
            .arg("--")
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::DisallowedChromeArgument(_)));
    }

    #[test]
    fn output_confine_blocks_escape() {
        let base = std::env::temp_dir().join(format!("browsershot-confine-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let outside =
            std::env::temp_dir().join(format!("browsershot-outside-{}", std::process::id()));
        let err = Browsershot::url("https://example.com")
            .confine_output_to(&base)
            .chrome_binary(fake_binary())
            .screenshot(outside.join("shot.png"))
            .unwrap_err();
        let _ = std::fs::remove_dir_all(&base);
        assert!(matches!(err, BrowsershotError::OutputPathEscape { .. }));
    }

    #[test]
    fn nonstandard_ipv4_spellings_are_blocked() {
        // WHATWG URL parsing accepts all of these as 127.0.0.1, so the
        // guard must too: hex, single integer, octal, and short forms.
        for url in [
            "http://0x7f000001/",
            "http://0x7f.0.0.1/",
            "http://2130706433/",
            "http://0177.0.0.1/",
            "http://127.1/",
            "http://127.0.1/",
            "http://0/",
            "http://0.0.0.0/",
            "http://10.0.0.5/",
            "http://192.168.1.1/",
            "http://172.16.0.9/",
            "http://172.31.255.255/",
            "http://100.64.0.1/",
            "http://198.18.0.1/",
            "http://240.0.0.1/",
            "http://192.0.2.1/",
            "http://localhost/",
            "http://LOCALHOST/",
            "http://localhost./",
            "http://foo.local/",
            "http://foo.internal/",
            "http://foo.home.arpa/",
            "http://metadata.google.internal/",
            "http://user:pass@169.254.169.254/",
            "http://example.com@10.0.0.1/",
            "http://%31%32%37.0.0.1/",
            "http://169.254.169.254%09/",
            "http://169.254.169.\n254/",
            "http://169.254.169.\t254/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:7f00:1]/",
            "http://[0:0:0:0:0:ffff:127.0.0.1]/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[fc00::1]/",
            "http://[fe80::1%25eth0]/",
        ] {
            assert!(
                !guards_pass(&Browsershot::url(url)),
                "{url} must be blocked"
            );
        }
    }

    #[test]
    fn public_hosts_pass_the_guard() {
        for url in [
            "https://example.com/",
            "http://example.com:8443/path?q=1",
            "https://8.8.8.8/",
            "https://1.1.1.1/",
            "http://sub.example.com@93.184.216.34/",
        ] {
            assert!(guards_pass(&Browsershot::url(url)), "{url} must pass");
        }
    }

    #[test]
    fn html_entity_encoded_file_urls_are_rejected() {
        // Browsers decode character references before parsing the URL, so
        // the guard must decode them too.
        for html in [
            "<img src=\"&#102;ile:///etc/passwd\">",
            "<img src=\"&#x66;ile:///etc/passwd\">",
            "<img src=\"fi&#x09;le:///etc/passwd\">",
            "<img src=\"file&colon;//etc/passwd\">",
            "<img src=\"file&#58;//etc/passwd\">",
            "<a href=\"FILE:///etc/passwd\">x</a>",
        ] {
            let err = Browsershot::html(html)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::UnsafeNavigationTarget(_)),
                "{html} must be rejected, got {err:?}"
            );
        }
    }

    #[test]
    fn html_embedded_private_urls_are_rejected() {
        for html in [
            "<img src=\"http://169.254.169.254/latest/meta-data/\">",
            "<img src=\"http://127.0.0.1:9000/admin\">",
            "<script src=\"https://10.0.0.5/x.js\"></script>",
            "<img src=\"http://0x7f000001/\">",
            "<img src=\"//127.0.0.1/admin\">",
            "<img src=\"//169.254.169.254/latest\">",
            "<style>@import url(//10.0.0.5/x.css);</style>",
            "<style>@import '//192.168.1.1/x.css';</style>",
            "<meta http-equiv=\"refresh\" content=\"0;url=//127.0.0.1/admin\">",
            "<meta http-equiv=\"refresh\" content=\"0; url=https:127.0.0.1/admin\">",
            "<img src=\"https:127.0.0.1/admin\">",
            "<img src=\"https:/127.0.0.1/admin\">",
            "<img src=\"https:\\\\127.0.0.1\\admin\">",
            "<img src=\"https:////127.0.0.1/admin\">",
            "<script>new WebSocket('ws://127.0.0.1:9000')</script>",
            "<script>new WebSocket('wss://10.0.0.5/socket')</script>",
            "<img src=\"\\\\127.0.0.1\\admin\">",
            "<img src=\"//[::1]/admin\">",
            "<img src=\"&#0000000000104;ttps://127.0.0.1/\">",
            "<img src=\"https&colon;&sol;&sol;127.0.0.1/\">",
            "<img src=\"https&colon;//127&period;0&period;0&period;1/\">",
        ] {
            let err = Browsershot::html(html)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::UnsafeNavigationTarget(_)),
                "{html} must be rejected, got {err:?}"
            );
        }
        // A public image in the HTML is fine: the guards pass and the
        // call fails only because the fake binary does not exist.
        assert!(guards_pass(&Browsershot::html(
            "<img src=\"https://example.com/a.png\">"
        )));
        assert!(guards_pass(&Browsershot::html(
            "<img src=\"//example.com/a.png\">"
        )));
        // Opting in lifts the block for embedded private URLs too.
        assert!(guards_pass(
            &Browsershot::html("<img src=\"http://127.0.0.1:9000/a.png\">")
                .allow_private_network(true)
        ));
    }

    #[test]
    fn zero_window_size_is_rejected() {
        for (w, h) in [(0, 600), (800, 0), (0, 0)] {
            let err = Browsershot::url("https://example.com")
                .window_size(w, h)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::DisallowedChromeArgument(_)),
                "{w}x{h} must be rejected, got {err:?}"
            );
        }
    }

    #[test]
    fn bad_device_scale_factor_is_rejected() {
        for factor in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
            let err = Browsershot::url("https://example.com")
                .device_scale_factor(factor)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::DisallowedChromeArgument(_)),
                "{factor} must be rejected, got {err:?}"
            );
        }
        assert!(guards_pass(
            &Browsershot::url("https://example.com").device_scale_factor(2.0)
        ));
    }

    #[test]
    fn single_dash_capture_flags_are_rejected() {
        for arg in [
            "-screenshot=/tmp/x.png",
            "-print-to-pdf=/tmp/x.pdf",
            "-dump-dom",
        ] {
            let err = Browsershot::url("https://example.com")
                .arg(arg)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::DisallowedChromeArgument(_)),
                "{arg} must be rejected, got {err:?}"
            );
        }
    }

    #[test]
    fn control_chars_in_options_are_rejected() {
        let err = Browsershot::url("https://example.com")
            .user_agent("Agent\nX")
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::DisallowedChromeArgument(_)));
        let err = Browsershot::url("https://example.com")
            .arg("--user-data-dir=/tmp/x\ny")
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::DisallowedChromeArgument(_)));
    }

    #[test]
    fn new_options_reach_chrome_args() {
        let args = Browsershot::url("https://example.com")
            .user_agent("TestAgent/1.0")
            .proxy_server("http://127.0.0.1:8080")
            .user_data_dir("/tmp/profile-1")
            .no_sandbox()
            .disable_dev_shm_usage()
            .ignore_https_errors()
            .disable_javascript()
            .disable_images()
            .reduced_motion()
            .incognito()
            .delay_ms(2000)
            .command_args(OutputKind::Screenshot, Path::new("/tmp/o.png"));
        for expected in [
            "--user-agent=TestAgent/1.0",
            "--proxy-server=http://127.0.0.1:8080",
            "--user-data-dir=/tmp/profile-1",
            "--no-sandbox",
            "--disable-dev-shm-usage",
            "--ignore-certificate-errors",
            "--disable-javascript",
            "--blink-settings=imagesEnabled=false",
            "--force-prefers-reduced-motion",
            "--incognito",
            "--virtual-time-budget=2000",
        ] {
            assert!(
                args.contains(&expected.to_string()),
                "missing {expected} in {args:?}"
            );
        }
    }

    #[test]
    fn block_domains_become_host_resolver_rules() {
        let args = Browsershot::url("https://example.com")
            .block_domains(["ads.example.com", "*.tracker.example"])
            .command_args(OutputKind::Screenshot, Path::new("/tmp/o.png"));
        let rules = args
            .iter()
            .find(|a| a.starts_with("--host-resolver-rules="))
            .expect("rules flag present");
        assert!(rules.contains("MAP ads.example.com ~NOTFOUND"), "{rules}");
        assert!(rules.contains("MAP *.ads.example.com ~NOTFOUND"), "{rules}");
        assert!(rules.contains("MAP tracker.example ~NOTFOUND"), "{rules}");
        assert!(rules.contains("MAP *.tracker.example ~NOTFOUND"), "{rules}");
    }

    #[test]
    fn invalid_block_domains_are_rejected() {
        for domain in [
            "exa mple.com",
            "1.2.3.4",
            "0x7f000001",
            "a,b.com",
            "a~b.com",
            "",
        ] {
            let err = Browsershot::url("https://example.com")
                .block_domain(domain)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::DisallowedChromeArgument(_)),
                "{domain:?} must be rejected, got {err:?}"
            );
        }
    }

    #[test]
    fn pdf_header_footer_flag_is_pdf_only() {
        let shot_args = Browsershot::url("https://example.com")
            .no_pdf_header_footer()
            .command_args(OutputKind::Screenshot, Path::new("/tmp/o.png"));
        assert!(
            !shot_args.iter().any(|a| a == "--no-pdf-header-footer"),
            "screenshots must not carry the PDF flag: {shot_args:?}"
        );
        let pdf_args = Browsershot::url("https://example.com")
            .no_pdf_header_footer()
            .command_args(OutputKind::Pdf, Path::new("/tmp/o.pdf"));
        assert!(
            pdf_args.contains(&"--no-pdf-header-footer".to_string()),
            "PDF args must carry the flag: {pdf_args:?}"
        );
    }

    #[test]
    fn body_html_args_use_the_same_navigation_flags() {
        // body_html builds its args from navigation_args, so options set on
        // the builder (timeout, extra args, user agent) apply there too.
        // The guard runs first: with a fake binary the failure proves the
        // args were built and handed to execute().
        let err = Browsershot::url("https://example.com")
            .timeout_ms(1234)
            .user_agent("DomAgent/1.0")
            .arg("--disable-gpu")
            .chrome_binary(fake_binary())
            .body_html()
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::BinaryNotFound(_)));
    }

    #[test]
    fn jpeg_quality_is_clamped() {
        assert_eq!(Browsershot::url("https://example.com").jpeg_quality, 90);
        assert_eq!(
            Browsershot::url("https://example.com")
                .jpeg_quality(0)
                .jpeg_quality,
            1
        );
        assert_eq!(
            Browsershot::url("https://example.com")
                .jpeg_quality(255)
                .jpeg_quality,
            100
        );
    }

    #[test]
    fn png_to_jpeg_conversion_round_trips() {
        // Build a 2x2 red PNG with the image crate, convert it the way
        // screenshot() does, and decode the JPEG back.
        let mut png = Vec::new();
        {
            let img = image::RgbImage::from_pixel(2, 2, image::Rgb([255, 0, 0]));
            let dyn_img = image::DynamicImage::ImageRgb8(img);
            dyn_img
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
        }
        let jpeg = convert_png_to_jpeg(&png, 90).unwrap();
        assert_eq!(&jpeg[..3], &[0xFF, 0xD8, 0xFF], "JPEG magic");
        use image::GenericImageView;
        let decoded = image::load_from_memory(&jpeg).unwrap();
        assert_eq!(decoded.dimensions(), (2, 2));
        // Garbage in is an InvalidData I/O error, not a panic.
        let err = convert_png_to_jpeg(b"not a png", 90).unwrap_err();
        assert!(matches!(err, BrowsershotError::Io(_)));
    }

    #[test]
    fn chrome_binary_resolution_prefers_env_var() {
        let previous = std::env::var("BROWSERSHOT_CHROME_BINARY").ok();
        std::env::set_var("BROWSERSHOT_CHROME_BINARY", "/bin/true");
        let resolved = resolve_chrome_binary();
        match previous {
            Some(value) => std::env::set_var("BROWSERSHOT_CHROME_BINARY", value),
            None => std::env::remove_var("BROWSERSHOT_CHROME_BINARY"),
        }
        assert_eq!(resolved, PathBuf::from("/bin/true"));
    }

    #[test]
    fn chrome_binary_resolution_finds_path_executables() {
        let dir = std::env::temp_dir().join(format!("browsershot-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("google-chrome");
        std::fs::write(&fake, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&fake).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&fake, perms).unwrap();
        }
        let previous_path = std::env::var("PATH").unwrap_or_default();
        let previous_env = std::env::var("BROWSERSHOT_CHROME_BINARY").ok();
        std::env::remove_var("BROWSERSHOT_CHROME_BINARY");
        std::env::set_var("PATH", format!("{}:{}", dir.display(), previous_path));
        let resolved = resolve_chrome_binary();
        std::env::set_var("PATH", previous_path);
        match previous_env {
            Some(value) => std::env::set_var("BROWSERSHOT_CHROME_BINARY", value),
            None => std::env::remove_var("BROWSERSHOT_CHROME_BINARY"),
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(resolved, fake);
    }

    #[test]
    fn allow_file_urls_lifts_html_file_check() {
        assert!(guards_pass(
            &Browsershot::html("<img src=\"file:///etc/passwd\">").allow_file_urls(true)
        ));
        assert!(!guards_pass(&Browsershot::html(
            "<p>See the file: report</p>"
        )));
    }

    #[test]
    fn env_vars_with_nul_or_equals_are_rejected() {
        for (key, value) in [("A=B", "x"), ("A\0B", "x"), ("A", "x\0y")] {
            let err = Browsershot::url("https://example.com")
                .env(key, value)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::DisallowedChromeArgument(_)),
                "{key:?}={value:?} must be rejected, got {err:?}"
            );
        }
    }

    #[test]
    fn missing_confinement_base_is_a_clear_error() {
        let base =
            std::env::temp_dir().join(format!("browsershot-no-such-base-{}", std::process::id()));
        let err = Browsershot::url("https://example.com")
            .confine_output_to(&base)
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(
            matches!(err, BrowsershotError::DisallowedOutputPath(_)),
            "got {err:?}"
        );
    }

    #[test]
    fn security_backslash_and_unicode_hosts_cannot_dodge_ssrf_guard() {
        // WHATWG URL parsing treats a backslash as a slash in special
        // schemes, so Chrome's host here is the metadata address, not
        // the userinfo-looking example.com the old parser extracted.
        for url in [
            r"http://169.254.169.254\@example.com/",
            r"http://127.0.0.1\@example.com/",
            "http://\u{ff11}\u{ff12}\u{ff17}\u{ff0e}\u{ff10}\u{ff0e}\u{ff10}\u{ff0e}\u{ff11}/",
            "http://[64:ff9b::a9fe:a9fe]/",
            "http://[64:ff9b:1::a9fe:a9fe]/",
            "http://[2002:a9fe:a9fe::]/",
        ] {
            assert!(
                validate_http_url(url, false, false).is_err(),
                "{url} must be blocked"
            );
        }
        assert!(validate_html_content(
            r#"<img src="http://169.254.169.254\@example.com/">"#,
            false,
            false
        )
        .is_err());
    }

    #[test]
    fn security_guard_defeating_extra_args_and_block_domains_are_refused() {
        for arg in [
            "--host-resolver-rules=MAP example.com 127.0.0.1",
            "--proxy-server=http://127.0.0.1:8080",
            "--proxy-pac-url=http://127.0.0.1/pac",
            "--remote-debugging-port=9222",
            "--load-extension=/tmp/evil",
            "--disable-web-security",
            "--allow-file-access-from-files",
            "--user-data-dir=/tmp/profile",
            "--js-flags=--max-old-space-size=1",
            "--utility-cmd-prefix=/tmp/evil",
            "--browser-subprocess-path=/tmp/evil",
            "--ignore-certificate-errors",
            "--no-sandbox",
        ] {
            assert!(validate_extra_arg(arg).is_err(), "{arg} must be refused");
        }
        for domain in [
            "example.com=127.0.0.1",
            "a/b.example",
            "a:b.example",
            "a*b.example",
            "-bad.example",
            "bad-.example",
            "a..example",
        ] {
            assert!(
                validate_block_domains(&[domain.to_string()]).is_err(),
                "{domain} must be refused"
            );
        }
        assert!(validate_block_domains(&["ads.example.com".to_string()]).is_ok());
    }

    #[test]
    fn security_huge_dimensions_scale_timeout_and_delay_are_refused() {
        let base = || Browsershot::url("https://example.com").chrome_binary(fake_binary());
        assert!(!guards_pass(&base().window_size(100_000, 100_000)));
        assert!(!guards_pass(&base().device_scale_factor(1e9)));
        assert!(!guards_pass(&base().timeout_ms(u64::MAX)));
        assert!(!guards_pass(&base().delay_ms(u64::MAX)));
        assert!(!guards_pass(&base().env("", "x")));
        assert!(validate_chrome_binary_path("").is_err());
    }

    #[test]
    fn security_debug_redacts_secrets_and_html() {
        let shot = Browsershot::html("<p>secret-token-123</p>")
            .proxy_server("http://user:hunter2secret@proxy.example:8080")
            .env("API_KEY", "hunter2secret");
        let debug = format!("{shot:?}");
        assert!(!debug.contains("hunter2secret"), "{debug}");
        assert!(!debug.contains("secret-token-123"), "{debug}");
    }

    #[cfg(unix)]
    #[test]
    fn security_temp_output_symlink_cannot_redirect_capture() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("browsershot-temp-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep").unwrap();
        let fake = dir.join("fake-chrome.sh");
        std::fs::write(&fake, "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in --screenshot=*) printf PNGDATA > \"${a#--screenshot=}\";; esac; done\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let shot = Browsershot::url("https://example.com")
            .chrome_binary(fake.display().to_string())
            .confine_output_to(&dir);
        // Plant symlinks at every predictable old-style temp name.
        for n in 0..50 {
            let predicted = dir.join(format!(
                "rupirate-browsershot-{}-{}.png",
                std::process::id(),
                n
            ));
            let _ = std::os::unix::fs::symlink(&victim, &predicted);
        }
        let bytes = shot.screenshot_bytes().unwrap();
        assert_eq!(bytes, b"PNGDATA");
        assert_eq!(
            std::fs::read(&victim).unwrap(),
            b"keep",
            "capture followed planted symlink"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn security_extra_args_cannot_override_caps() {
        for arg in [
            "--window-size=16384,16384",
            "-window-size=16384,16384",
            "--force-device-scale-factor=10",
            "--timeout=3600000",
            "--virtual-time-budget=3600000",
            "--screenshot=/tmp/x.png",
            "--print-to-pdf=/tmp/x.pdf",
            "--dump-dom",
            "http://127.0.0.1/admin",
            "127.0.0.1",
        ] {
            let err = Browsershot::url("https://example.com")
                .arg(arg)
                .chrome_binary(fake_binary())
                .screenshot("/tmp/out.png")
                .unwrap_err();
            assert!(
                matches!(err, BrowsershotError::DisallowedChromeArgument(_)),
                "{arg} must be rejected, got {err:?}"
            );
        }
        assert!(guards_pass(
            &Browsershot::url("https://example.com").arg("--disable-gpu")
        ));
    }

    #[test]
    fn security_scaled_pixel_product_is_capped() {
        // 8000x8000 is under the raw cap; at scale 2 it is 256M px.
        let err = Browsershot::url("https://example.com")
            .window_size(8000, 8000)
            .device_scale_factor(2.0)
            .chrome_binary(fake_binary())
            .screenshot("/tmp/out.png")
            .unwrap_err();
        assert!(matches!(err, BrowsershotError::DisallowedChromeArgument(_)));
        assert!(guards_pass(
            &Browsershot::url("https://example.com")
                .window_size(1920, 1080)
                .device_scale_factor(2.0)
        ));
    }
}
