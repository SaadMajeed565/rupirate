//! The unified PDF builder: one vocabulary, two engines.
//!
//! HTML, a file, a view (`laravel` feature), or a URL in; PDF bytes,
//! a saved file, a download, or an inline response out. The engine
//! is an implementation choice, selected per document with
//! [`Pdf::engine`] or by configuration (`PDF_ENGINE`):
//!
//! - [`Engine::Chrome`] (`chrome` feature) renders through headless
//!   Chrome via `rupirate-browsershot`: browser-exact, URL sources,
//!   header/footer HTML, at the cost of needing a Chrome binary.
//! - [`Engine::PrintPdf`] (`printpdf` feature, the former
//!   `rupirate-dompdf`) renders in-process with printpdf: no
//!   browser, runs anywhere, approximate CSS, real page numbers,
//!   registered images and fonts, PDF/A-3 marking.
//!
//! Options only one engine can honour are named for what they are
//! (`header_html` vs `header_text`) and using one with the wrong
//! engine is [`PdfError::UnsupportedForEngine`] at render time,
//! never a silent no-op.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::PdfConfig;
use crate::meta::PdfMetadata;
use crate::paper::{Orientation, PaperSize};

/// Errors PDF rendering can return.
#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("headless browser not found at {0:?}; install Chromium/Chrome or set PDF_CHROME_PATH")]
    BrowserNotFound(String),
    #[error("browser render timed out after {0}s")]
    Timeout(u64),
    #[error("browser exited with {status}: {stderr}")]
    CommandFailed { status: String, stderr: String },
    #[error("invalid paper size {0:?}")]
    InvalidPaperSize(String),
    #[error("invalid margins: {0}")]
    InvalidMargins(String),
    #[error("invalid download name {0:?}")]
    InvalidName(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("unsafe render target: {0}")]
    UnsafeTarget(String),
    #[error("output path is not allowed: {0}")]
    DisallowedOutputPath(String),
    #[error("cannot render a view: {0}")]
    ViewRender(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("metadata error: {0}")]
    Metadata(String),
    #[error("printpdf render failed: {0}")]
    PrintPdf(String),
    #[error("option {option} is not supported by the {engine} engine")]
    UnsupportedForEngine {
        option: &'static str,
        engine: &'static str,
    },
    #[error(
        "no PDF engine is compiled in; enable the `chrome` or `printpdf` feature of rupirate-pdf"
    )]
    NoEngine,
    #[error("engine {0:?} is not available; enable its feature on rupirate-pdf or choose another engine")]
    EngineNotCompiled(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(feature = "chrome")]
impl From<rupirate_browsershot::BrowsershotError> for PdfError {
    fn from(error: rupirate_browsershot::BrowsershotError) -> Self {
        use rupirate_browsershot::BrowsershotError;
        match error {
            BrowsershotError::BinaryNotFound(path) => PdfError::BrowserNotFound(path),
            BrowsershotError::CommandFailed { status, stderr } => PdfError::CommandFailed {
                status: status.to_string(),
                stderr,
            },
            BrowsershotError::TimedOut { timeout_ms } => PdfError::Timeout(timeout_ms / 1000),
            BrowsershotError::Io(error) => PdfError::Io(error),
            BrowsershotError::UnsafeNavigationTarget(message) => PdfError::UnsafeTarget(message),
            BrowsershotError::OutputPathEscape { base, path } => {
                PdfError::DisallowedOutputPath(format!(
                    "output path {} escapes confinement base {}",
                    path.display(),
                    base.display()
                ))
            }
            BrowsershotError::DisallowedOutputPath(message) => {
                PdfError::DisallowedOutputPath(message)
            }
            BrowsershotError::DisallowedChromeArgument(message) => {
                PdfError::InvalidArgument(message)
            }
        }
    }
}

// No `From<PdfError> for laravel::Error` impl: the framework's
// blanket conversion already lets handlers returning
// `laravel::Result` use `?` on a render, as dompdf callers could
// before the merge.

/// A rendering engine. Variants exist only when their Cargo feature
/// is compiled in: `chrome` for [`Engine::Chrome`], `printpdf` for
/// [`Engine::PrintPdf`]. With neither feature the crate still
/// compiles (types, config, builder) and rendering returns
/// [`PdfError::NoEngine`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    /// Headless Chrome via `rupirate-browsershot`.
    #[cfg(feature = "chrome")]
    Chrome,
    /// In-process printpdf rendering, no browser.
    #[cfg(feature = "printpdf")]
    PrintPdf,
}

impl Engine {
    /// The engine's name: `chrome` or `printpdf`, as `PDF_ENGINE`
    /// and `--engine` accept it.
    pub fn name(self) -> &'static str {
        match self {
            #[cfg(feature = "chrome")]
            Engine::Chrome => "chrome",
            #[cfg(feature = "printpdf")]
            Engine::PrintPdf => "printpdf",
        }
    }

    /// Parse an engine name, case-insensitively. Returns `None` for
    /// unknown names and for engines whose feature is not compiled
    /// in; use [`Engine::is_known_name`] to tell the two apart.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            #[cfg(feature = "chrome")]
            "chrome" => Some(Engine::Chrome),
            #[cfg(feature = "printpdf")]
            "printpdf" => Some(Engine::PrintPdf),
            _ => None,
        }
    }

    /// Whether `name` names an engine at all, compiled in or not.
    pub fn is_known_name(name: &str) -> bool {
        matches!(
            name.trim().to_ascii_lowercase().as_str(),
            "chrome" | "printpdf"
        )
    }

    /// The engines compiled into this build.
    pub fn compiled() -> Vec<Engine> {
        [
            #[cfg(feature = "chrome")]
            Engine::Chrome,
            #[cfg(feature = "printpdf")]
            Engine::PrintPdf,
        ]
        .into_iter()
        .collect()
    }

    /// The engine used when neither the builder nor the config names
    /// one: Chrome when compiled, otherwise printpdf, otherwise
    /// `None`.
    pub fn default_engine() -> Option<Engine> {
        // `compiled()` lists Chrome first, so its head is the
        // default: Chrome when compiled, otherwise printpdf.
        Self::compiled().into_iter().next()
    }
}

/// Length units for margins and custom paper sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Millimeter,
    Centimeter,
    Inch,
    Pixel,
    Point,
}

impl Unit {
    /// Convert a value in this unit to millimetres.
    pub fn to_mm(self, value: f32) -> f32 {
        match self {
            Unit::Millimeter => value,
            Unit::Centimeter => value * 10.0,
            Unit::Inch => value * 25.4,
            Unit::Pixel => value * 25.4 / 96.0,
            Unit::Point => value * 25.4 / 72.0,
        }
    }
}

/// What to render: raw HTML, an HTML file, a URL, or a framework
/// view (`laravel` feature).
#[derive(Clone)]
pub enum PdfSource {
    /// Raw HTML.
    Html(String),
    /// An HTML file on disk, read at render time. Only point this
    /// at files the application trusts: the contents end up in the
    /// PDF.
    File(PathBuf),
    /// A URL (chrome engine only; `file://` needs
    /// [`Pdf::allow_file_urls`]).
    Url(String),
    /// A MiniJinja view name plus its data, rendered to HTML first.
    #[cfg(feature = "laravel")]
    View {
        name: String,
        data: serde_json::Value,
    },
}

impl std::fmt::Debug for PdfSource {
    /// Never print the HTML, the URL (credentials, signed query), or
    /// view data: a source is exactly what ends up in logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Html(html) => f
                .debug_tuple("Html")
                .field(&format!("[{} bytes]", html.len()))
                .finish(),
            Self::File(path) => f.debug_tuple("File").field(path).finish(),
            Self::Url(_) => f.debug_tuple("Url").field(&"[redacted]").finish(),
            #[cfg(feature = "laravel")]
            Self::View { name, .. } => f
                .debug_struct("View")
                .field("name", name)
                .finish_non_exhaustive(),
        }
    }
}

/// Page margins in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Margins {
    /// Margins from millimetre values (top, right, bottom, left).
    pub fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Equal margins on all sides.
    pub fn all(mm: f32) -> Self {
        Self::new(mm, mm, mm, mm)
    }

    /// Margins from values in another unit.
    pub fn with_unit(top: f32, right: f32, bottom: f32, left: f32, unit: Unit) -> Self {
        Self::new(
            unit.to_mm(top),
            unit.to_mm(right),
            unit.to_mm(bottom),
            unit.to_mm(left),
        )
    }
}

/// Build a `data:` URI for an image, for use in headers, footers, and
/// views. The bytes and MIME type come from the caller: this helper
/// never reads a path or fetches a URL. Both engines embed data-URI
/// images.
pub fn inlined_image(bytes: &[u8], mime: &str) -> Result<String, PdfError> {
    if !is_valid_mime(mime) {
        return Err(PdfError::InvalidArgument(format!(
            "MIME type must look like \"type/subtype\", got {mime:?}"
        )));
    }
    Ok(format!("data:{mime};base64,{}", base64_encode(bytes)))
}

fn is_valid_mime(mime: &str) -> bool {
    let mut parts = mime.splitn(2, '/');
    let valid_part = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '+'))
    };
    match (parts.next(), parts.next()) {
        (Some(first), Some(second)) => valid_part(first) && valid_part(second),
        _ => false,
    }
}

/// Standard base64 encoding. Hand-rolled so the core and the
/// printpdf engine do not need a base64 dependency for
/// [`inlined_image`] and [`Pdf::base64`]; the chrome engine's tree
/// already contains one via `rupirate-browsershot`.
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The rendering service, configured from [`PdfConfig`].
///
/// With the `laravel` feature the provider registers it as a
/// singleton to inject into handlers and commands; framework-free,
/// build it with [`PdfRenderer::new`] or [`PdfRenderer::from_defaults`].
/// Each call returns a fresh [`Pdf`], so two requests never share a
/// document's state:
///
/// ```ignore
/// let bytes = renderer.html("<h1>Invoice</h1>").paper_size("A4").bytes().await?;
/// ```
#[derive(Clone, Debug)]
pub struct PdfRenderer {
    pub(crate) config: PdfConfig,
    pub(crate) engine: Option<Engine>,
    pub(crate) engine_error: Option<String>,
}

impl PdfRenderer {
    /// Build from the package config.
    pub fn new(config: &PdfConfig) -> Self {
        let (engine, engine_error) = resolve_config_engine(&config.engine);
        Self {
            config: config.clone(),
            engine,
            engine_error,
        }
    }

    /// Defaults: default engine for the compiled features,
    /// auto-resolved Chrome binary, A4, portrait, 30s timeout.
    pub fn from_defaults() -> Self {
        Self::new(&PdfConfig::default())
    }

    /// The configuration this renderer was built from.
    pub fn config(&self) -> &PdfConfig {
        &self.config
    }

    /// The engine renders will use unless a document overrides it
    /// with [`Pdf::engine`]: the configured engine, or the compiled
    /// default. `None` when no engine is compiled in or the
    /// configured engine is unavailable (rendering then errors).
    pub fn engine(&self) -> Option<Engine> {
        if self.engine_error.is_some() {
            None
        } else {
            self.engine.or_else(Engine::default_engine)
        }
    }

    /// Start a PDF from raw HTML.
    pub fn html(&self, html: impl Into<String>) -> Pdf {
        Pdf::from_source(PdfSource::Html(html.into()), self)
    }

    /// Start a PDF from an HTML file on disk, read at render time.
    /// Only load files the application trusts.
    pub fn file(&self, path: impl Into<PathBuf>) -> Pdf {
        Pdf::from_source(PdfSource::File(path.into()), self)
    }

    /// Start a PDF from a URL (chrome engine only).
    pub fn url(&self, url: impl Into<String>) -> Pdf {
        Pdf::from_source(PdfSource::Url(url.into()), self)
    }

    /// Start a PDF from a framework view, rendered to HTML first.
    /// `data` is any serializable value: `json!({...})` or a struct.
    #[cfg(feature = "laravel")]
    pub fn view(&self, name: impl Into<String>, data: impl serde::Serialize) -> Pdf {
        let mut pdf = Pdf::from_source(
            PdfSource::View {
                name: name.into(),
                data: serde_json::Value::Null,
            },
            self,
        );
        match serde_json::to_value(data) {
            Ok(value) => {
                if let PdfSource::View { data, .. } = &mut pdf.source {
                    *data = value;
                }
            }
            Err(error) => {
                pdf.serialize_error = Some(format!("view data is not serializable: {error}"));
            }
        }
        pdf
    }

    /// The configured browser binary, or the auto-resolved one when
    /// the configured path is empty. Resolution order: explicit
    /// path, `BROWSERSHOT_CHROME_BINARY`, `PATH`, well-known install
    /// paths.
    #[cfg(feature = "chrome")]
    pub fn chrome_path(&self) -> String {
        if self.config.chrome_path.is_empty() {
            rupirate_browsershot::resolve_chrome_binary()
                .to_string_lossy()
                .into_owned()
        } else {
            self.config.chrome_path.clone()
        }
    }

    /// The configured default paper size name.
    pub fn paper_size(&self) -> &str {
        &self.config.paper_size
    }
}

/// Resolve the config's engine name: empty is the compiled default,
/// a compiled engine name selects it, anything else (unknown, or
/// known but not compiled in) is a render-time error.
fn resolve_config_engine(name: &str) -> (Option<Engine>, Option<String>) {
    let name = name.trim();
    if name.is_empty() {
        (None, None)
    } else if let Some(engine) = Engine::from_name(name) {
        (Some(engine), None)
    } else {
        (None, Some(name.to_string()))
    }
}

/// One PDF render: source + options, built fluently (consuming
/// builder), executed with [`Pdf::bytes`], [`Pdf::save`],
/// [`Pdf::base64`], and, with the `laravel` feature,
/// `download()` / `inline()`. Outputs are async on both engines;
/// the printpdf engine renders synchronously inside the async call
/// (CPU-bound work on the executor thread — wrap hot paths in
/// `spawn_blocking` if that matters).
#[derive(Clone)]
pub struct Pdf {
    pub(crate) source: PdfSource,
    pub(crate) engine: Option<Engine>,
    pub(crate) engine_error: Option<String>,
    pub(crate) chrome_path: String,
    pub(crate) paper_size: String,
    pub(crate) custom_paper: Option<(f32, f32)>,
    pub(crate) landscape: bool,
    pub(crate) margins: Option<Margins>,
    pub(crate) header_html: Option<String>,
    pub(crate) footer_html: Option<String>,
    #[cfg(feature = "laravel")]
    pub(crate) header_view: Option<(String, serde_json::Value)>,
    #[cfg(feature = "laravel")]
    pub(crate) footer_view: Option<(String, serde_json::Value)>,
    pub(crate) header_text: Option<String>,
    pub(crate) footer_text: Option<String>,
    pub(crate) page_numbers: bool,
    pub(crate) skip_first_page_header_footer: bool,
    pub(crate) timeout_secs: u64,
    pub(crate) virtual_time_budget_ms: u64,
    pub(crate) no_sandbox: bool,
    pub(crate) allow_private_network: bool,
    pub(crate) allow_file_urls: bool,
    pub(crate) user_agent: Option<String>,
    pub(crate) proxy_server: Option<String>,
    pub(crate) block_domains: Vec<String>,
    pub(crate) disk: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) metadata: Option<PdfMetadata>,
    pub(crate) default_font: String,
    pub(crate) pdf_a: bool,
    pub(crate) images: BTreeMap<String, Vec<u8>>,
    pub(crate) fonts: BTreeMap<String, Vec<u8>>,
    pub(crate) max_html_bytes: usize,
    pub(crate) serialize_error: Option<String>,
    // Which options were set explicitly on this builder, as opposed
    // to inherited from config defaults. Only explicit options are
    // wrong-engine errors; config values for the other engine are
    // simply not used.
    pub(crate) set_paper: bool,
    pub(crate) set_landscape: bool,
    pub(crate) set_chrome_path: bool,
    pub(crate) set_no_sandbox: bool,
    pub(crate) set_timeout: bool,
    pub(crate) set_virtual_time_budget: bool,
    pub(crate) set_default_font: bool,
}

impl std::fmt::Debug for Pdf {
    /// Redacted: the source HTML, proxy URL (which can carry
    /// credentials), and user agent never appear in debug output.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let source_kind = match &self.source {
            PdfSource::Html(_) => "html",
            PdfSource::File(_) => "file",
            PdfSource::Url(_) => "url",
            #[cfg(feature = "laravel")]
            PdfSource::View { .. } => "view",
        };
        f.debug_struct("Pdf")
            .field("source_kind", &source_kind)
            .field("engine", &self.engine)
            .field("paper_size", &self.paper_size)
            .field("landscape", &self.landscape)
            .field("allow_private_network", &self.allow_private_network)
            .field("allow_file_urls", &self.allow_file_urls)
            .finish_non_exhaustive()
    }
}

impl Pdf {
    fn from_source(source: PdfSource, renderer: &PdfRenderer) -> Self {
        let config = &renderer.config;
        Self {
            source,
            engine: renderer.engine,
            engine_error: renderer.engine_error.clone(),
            chrome_path: config.chrome_path.clone(),
            // Normalize case ("a4" from the environment) to the
            // canonical name validation and CSS injection expect.
            paper_size: PaperSize::from_name(config.paper_size.trim())
                .map(|p| p.name().to_string())
                .unwrap_or_else(|| config.paper_size.clone()),
            custom_paper: None,
            landscape: config.landscape,
            margins: None,
            header_html: None,
            footer_html: None,
            #[cfg(feature = "laravel")]
            header_view: None,
            #[cfg(feature = "laravel")]
            footer_view: None,
            header_text: None,
            footer_text: None,
            page_numbers: false,
            skip_first_page_header_footer: false,
            timeout_secs: config.timeout_secs,
            virtual_time_budget_ms: config.virtual_time_budget_ms,
            no_sandbox: config.no_sandbox,
            allow_private_network: false,
            allow_file_urls: false,
            user_agent: None,
            proxy_server: None,
            block_domains: Vec::new(),
            disk: None,
            name: None,
            metadata: None,
            default_font: config.default_font.clone(),
            pdf_a: false,
            images: BTreeMap::new(),
            fonts: BTreeMap::new(),
            max_html_bytes: config.max_html_bytes,
            serialize_error: None,
            set_paper: false,
            set_landscape: false,
            set_chrome_path: false,
            set_no_sandbox: false,
            set_timeout: false,
            set_virtual_time_budget: false,
            set_default_font: false,
        }
    }

    /// Start a PDF from raw HTML with default settings (no
    /// framework needed).
    pub fn from_html(html: impl Into<String>) -> Self {
        PdfRenderer::from_defaults().html(html)
    }

    /// Start a PDF from an HTML file with default settings (no
    /// framework needed). The file is read at render time.
    pub fn from_file(path: impl Into<PathBuf>) -> Self {
        PdfRenderer::from_defaults().file(path)
    }

    /// Start a PDF from a URL with default settings (no framework
    /// needed; chrome engine only).
    pub fn from_url(url: impl Into<String>) -> Self {
        PdfRenderer::from_defaults().url(url)
    }

    /// Start a PDF from a framework view with default settings.
    /// Rendering happens inside the application; it fails with
    /// [`PdfError::ViewRender`] when called outside one.
    #[cfg(feature = "laravel")]
    pub fn from_view(name: impl Into<String>, data: impl serde::Serialize) -> Self {
        PdfRenderer::from_defaults().view(name, data)
    }

    /// The source being rendered.
    pub fn source(&self) -> &PdfSource {
        &self.source
    }

    /// Render with this engine, overriding the configured default.
    pub fn engine(mut self, engine: Engine) -> Self {
        self.engine = Some(engine);
        self.engine_error = None;
        self
    }

    /// Paper size by name: `A0`–`A6`, `B4`, `B5`, `Letter`,
    /// `Legal`, `Executive`, `Folio`, `Tabloid`, or `Ledger`
    /// (case-insensitive; `us-letter` style aliases work). An
    /// unknown name is [`PdfError::InvalidPaperSize`] at render
    /// time, never silently ignored.
    pub fn paper_size(mut self, size: impl Into<String>) -> Self {
        let size = size.into();
        self.paper_size = PaperSize::from_name(size.trim())
            .map(|p| p.name().to_string())
            .unwrap_or(size);
        self.custom_paper = None;
        self.set_paper = true;
        self
    }

    /// Paper size from the [`PaperSize`] enum.
    pub fn paper(mut self, paper: PaperSize) -> Self {
        self.paper_size = paper.name().to_string();
        self.custom_paper = None;
        self.set_paper = true;
        self
    }

    /// Custom paper size in the given unit. Dimensions must be
    /// finite, positive, and at most 5,080 mm (the PDF page-size
    /// ceiling); anything else is rejected at render time.
    pub fn custom_paper_size(mut self, width: f32, height: f32, unit: Unit) -> Self {
        self.custom_paper = Some((unit.to_mm(width), unit.to_mm(height)));
        self.set_paper = true;
        self
    }

    /// Landscape orientation.
    pub fn landscape(mut self, landscape: bool) -> Self {
        self.landscape = landscape;
        self.set_landscape = true;
        self
    }

    /// Page orientation from the [`Orientation`] enum.
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.landscape = orientation == Orientation::Landscape;
        self.set_landscape = true;
        self
    }

    /// Page margins. Margins must be finite, not negative, and
    /// leave room for content inside the page.
    pub fn margins(mut self, margins: Margins) -> Self {
        self.margins = Some(margins);
        self
    }

    /// Page margins in the given unit.
    pub fn margins_unit(
        mut self,
        top: f32,
        right: f32,
        bottom: f32,
        left: f32,
        unit: Unit,
    ) -> Self {
        self.margins = Some(Margins::with_unit(top, right, bottom, left, unit));
        self
    }

    /// Largest HTML input this render accepts, in bytes. `0`
    /// disables the limit.
    pub fn max_html_bytes(mut self, max: usize) -> Self {
        self.max_html_bytes = max;
        self
    }

    /// Filename for `download()` and `inline()` (`laravel`
    /// feature). Defaults to `document.pdf`. The name is validated,
    /// not sanitized: separators, quotes, and control characters
    /// are [`PdfError::InvalidName`].
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Document metadata (title, author, subject, keywords,
    /// creator, creation date). When no title is set, the HTML
    /// `<title>` becomes the document title on both engines.
    pub fn metadata(mut self, metadata: PdfMetadata) -> Self {
        self.metadata = Some(metadata);
        self
    }

    /// Apply `f` to this builder when `condition` holds.
    pub fn when(mut self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition {
            self = f(self);
        }
        self
    }

    /// Apply `f` to this builder when `condition` does not hold.
    pub fn unless(mut self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if !condition {
            self = f(self);
        }
        self
    }

    /// The filename `download()` and `inline()` use.
    pub fn download_name(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| "document.pdf".to_string())
    }

    /// Whether `size` is a paper size this package knows.
    pub fn is_valid_paper_size(size: &str) -> bool {
        PaperSize::from_name(size.trim()).is_some()
    }
}

/// Chrome-engine options. Setting one and rendering with the
/// printpdf engine is [`PdfError::UnsupportedForEngine`].
impl Pdf {
    /// HTML rendered at the top of every page (chrome engine).
    pub fn header_html(mut self, html: impl Into<String>) -> Self {
        self.header_html = Some(html.into());
        self
    }

    /// HTML rendered at the bottom of every page (chrome engine).
    pub fn footer_html(mut self, html: impl Into<String>) -> Self {
        self.footer_html = Some(html.into());
        self
    }

    /// A view rendered as the header on every page (chrome engine,
    /// `laravel` feature).
    #[cfg(feature = "laravel")]
    pub fn header_view(mut self, name: impl Into<String>, data: impl serde::Serialize) -> Self {
        match serde_json::to_value(data) {
            Ok(value) => self.header_view = Some((name.into(), value)),
            Err(error) => {
                self.serialize_error =
                    Some(format!("header view data is not serializable: {error}"));
            }
        }
        self
    }

    /// A view rendered as the footer on every page (chrome engine,
    /// `laravel` feature).
    #[cfg(feature = "laravel")]
    pub fn footer_view(mut self, name: impl Into<String>, data: impl serde::Serialize) -> Self {
        match serde_json::to_value(data) {
            Ok(value) => self.footer_view = Some((name.into(), value)),
            Err(error) => {
                self.serialize_error =
                    Some(format!("footer view data is not serializable: {error}"));
            }
        }
        self
    }

    /// Seconds before the Chrome render is killed (chrome engine).
    pub fn timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self.set_timeout = true;
        self
    }

    /// Milliseconds of virtual time Chrome waits for JS and network
    /// to settle before printing (chrome engine).
    pub fn virtual_time_budget_ms(mut self, ms: u64) -> Self {
        self.virtual_time_budget_ms = ms;
        self.set_virtual_time_budget = true;
        self
    }

    /// The browser binary to shell out to (chrome engine). Empty
    /// means auto-resolve.
    pub fn chrome_path(mut self, path: impl Into<String>) -> Self {
        self.chrome_path = path.into();
        self.set_chrome_path = true;
        self
    }

    /// Pass `--no-sandbox` to Chrome (chrome engine). Default false:
    /// Chrome runs with its sandbox. Set it true only when the app
    /// runs in a container as root, where Chrome's sandbox cannot
    /// start.
    pub fn no_sandbox(mut self, no_sandbox: bool) -> Self {
        self.no_sandbox = no_sandbox;
        self.set_no_sandbox = true;
        self
    }

    /// Allow `http(s)://` targets on loopback, private, and cloud
    /// metadata hosts (chrome engine). Default is deny: only set
    /// this when you trust every URL the PDF renders.
    pub fn allow_private_network(mut self, allow: bool) -> Self {
        self.allow_private_network = allow;
        self
    }

    /// Allow `file://` navigation targets and `file:` references
    /// inside HTML (chrome engine). Default is deny: only set this
    /// when you trust the HTML.
    pub fn allow_file_urls(mut self, allow: bool) -> Self {
        self.allow_file_urls = allow;
        self
    }

    /// User agent string sent to the rendered page (chrome engine).
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    /// Proxy server for the rendered page, e.g.
    /// `http://proxy:8080` (chrome engine).
    pub fn proxy_server(mut self, proxy: impl Into<String>) -> Self {
        self.proxy_server = Some(proxy.into());
        self
    }

    /// Block a domain (and its subdomains) while rendering (chrome
    /// engine).
    pub fn block_domain(mut self, domain: impl Into<String>) -> Self {
        self.block_domains.push(domain.into());
        self
    }

    /// Block several domains (and their subdomains) while
    /// rendering (chrome engine).
    pub fn block_domains(mut self, domains: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.block_domains
            .extend(domains.into_iter().map(Into::into));
        self
    }

    /// Storage disk to write to in [`Pdf::save`], e.g. `local` or
    /// `s3` (`laravel` feature). Without a disk, `save()` writes
    /// to the plain filesystem. Works with either engine: the disk
    /// only receives the finished bytes.
    #[cfg(feature = "laravel")]
    pub fn disk(mut self, disk: impl Into<String>) -> Self {
        self.disk = Some(disk.into());
        self
    }
}

/// Printpdf-engine options. Setting one and rendering with the
/// Chrome engine is [`PdfError::UnsupportedForEngine`].
impl Pdf {
    /// Text printed in the header of every page (printpdf engine).
    pub fn header_text(mut self, text: impl Into<String>) -> Self {
        self.header_text = Some(text.into());
        self
    }

    /// Text printed in the footer of every page (printpdf engine).
    pub fn footer_text(mut self, text: impl Into<String>) -> Self {
        self.footer_text = Some(text.into());
        self
    }

    /// Print real page numbers in the footer (printpdf engine).
    /// The Chrome CLI cannot substitute page numbers, which is why
    /// this is printpdf-only rather than a header placeholder.
    pub fn page_numbers(mut self, enabled: bool) -> Self {
        self.page_numbers = enabled;
        self
    }

    /// Leave the header and footer off the first page (printpdf
    /// engine).
    pub fn skip_first_page_header_footer(mut self, skip: bool) -> Self {
        self.skip_first_page_header_footer = skip;
        self
    }

    /// Override the default font family for this document only
    /// (printpdf engine). The name is sanitized before it is
    /// injected as CSS, so quotes and style-breaking characters
    /// are dropped rather than interpreted.
    pub fn default_font(mut self, font: impl Into<String>) -> Self {
        self.default_font = font.into();
        self.set_default_font = true;
        self
    }

    /// Mark the PDF as PDF/A-3 (printpdf engine). The file carries
    /// an ICC output intent and XMP metadata with the pdfaid part-3
    /// identification. This is a marking, not a validated claim:
    /// no conformance checker has been run against the output, so
    /// verify with a validator before promising archival compliance
    /// to anyone.
    pub fn pdf_a(mut self, enabled: bool) -> Self {
        self.pdf_a = enabled;
        self
    }

    /// Register image bytes under the `src` the HTML uses for them
    /// (printpdf engine), for example
    /// `pdf.add_image("logo.png", png_bytes)` with
    /// `<img src="logo.png">` in the HTML. Registered images win
    /// over data URIs with the same `src`. Supported formats are
    /// PNG, JPEG, GIF, WebP, and BMP. Remote `http(s)` images are
    /// never fetched by this engine; register their bytes here
    /// instead.
    pub fn add_image(mut self, src: impl Into<String>, bytes: Vec<u8>) -> Self {
        self.images.insert(src.into(), bytes);
        self
    }

    /// Register a font (TTF or OTF bytes) under a family name the
    /// HTML can use (printpdf engine), for example
    /// `pdf.add_font("Invoice", ttf_bytes)` with
    /// `font-family: Invoice` in the CSS. The family name is
    /// matched exactly as written.
    pub fn add_font(mut self, family: impl Into<String>, bytes: Vec<u8>) -> Self {
        self.fonts.insert(family.into(), bytes);
        self
    }
}

/// Outputs and validation.
impl Pdf {
    /// Render the PDF and return its bytes.
    pub async fn bytes(&self) -> Result<Vec<u8>, PdfError> {
        Ok(self.bytes_with_warnings().await?.0)
    }

    /// Render the PDF and return its bytes with the renderer's
    /// warnings (image decoding notes and the like from the
    /// printpdf engine; always empty for Chrome, which reports
    /// failures as errors instead).
    pub async fn bytes_with_warnings(&self) -> Result<(Vec<u8>, Vec<String>), PdfError> {
        self.validate()?;
        let engine = self.resolve_engine()?;
        self.validate_for_engine(engine)?;
        match engine {
            #[cfg(feature = "chrome")]
            Engine::Chrome => Ok((self.render_chrome().await?, Vec::new())),
            #[cfg(feature = "printpdf")]
            Engine::PrintPdf => self.render_printpdf(),
        }
    }

    /// Render the PDF and write it to `path`. Without a disk this
    /// is a plain filesystem path (parent directories are created);
    /// with `disk()` (`laravel` feature) the path is relative to
    /// that disk. Returns the path written.
    pub async fn save(&self, path: impl AsRef<Path>) -> Result<PathBuf, PdfError> {
        let bytes = self.bytes().await?;
        let path = path.as_ref().to_path_buf();
        #[cfg(not(feature = "laravel"))]
        if self.disk.is_some() {
            // Unreachable through the public API (`disk()` needs
            // the laravel feature), but never silently write to
            // the filesystem instead of the requested disk.
            return Err(PdfError::Storage(
                "storage disks need the `laravel` feature".to_string(),
            ));
        }
        #[cfg(feature = "laravel")]
        if let Some(disk) = &self.disk {
            laravel::storage::disk(disk)
                .map_err(|error| PdfError::Storage(error.to_string()))?
                .put(&path.to_string_lossy(), bytes)
                .await
                .map_err(|error| PdfError::Storage(error.to_string()))?;
            return Ok(path);
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        write_pdf_atomically(&path, &bytes)?;
        Ok(path)
    }

    /// Render the PDF as a download response for a handler to
    /// return (`laravel` feature). Set the filename with
    /// [`Pdf::name`].
    #[cfg(feature = "laravel")]
    pub async fn download(self) -> Result<laravel::http::Download, PdfError> {
        let name = self.download_name();
        let bytes = self.bytes().await?;
        Ok(laravel::http::Download::new(name, bytes))
    }

    /// Render the PDF as an inline response for a handler to
    /// return: the browser shows it instead of downloading it
    /// (`laravel` feature). Set the filename with [`Pdf::name`].
    #[cfg(feature = "laravel")]
    pub async fn inline(self) -> Result<laravel::http::Response, PdfError> {
        let name = self.download_name();
        let bytes = self.bytes().await?;
        Ok(laravel::http::Response::new(bytes)
            .with_header("Content-Type", "application/pdf")
            .with_header("Content-Disposition", content_disposition_inline(&name)))
    }

    /// Render the PDF and return it base64-encoded.
    pub async fn base64(&self) -> Result<String, PdfError> {
        Ok(base64_encode(&self.bytes().await?))
    }

    /// The engine this render will use, or the error explaining why
    /// there is none.
    fn resolve_engine(&self) -> Result<Engine, PdfError> {
        if let Some(name) = &self.engine_error {
            return Err(PdfError::EngineNotCompiled(name.clone()));
        }
        self.engine
            .or_else(Engine::default_engine)
            .ok_or(PdfError::NoEngine)
    }

    /// Check every engine-independent option before rendering, so a
    /// typo fails fast instead of producing a bad render.
    fn validate(&self) -> Result<(), PdfError> {
        if let Some(error) = &self.serialize_error {
            return Err(PdfError::ViewRender(error.clone()));
        }
        if let PdfSource::Html(html) = &self.source {
            self.check_html_size(html.len())?;
        }
        // Header/footer HTML is injected into the document, so the
        // same size cap applies: otherwise it is an uncapped second
        // HTML input.
        if let Some(header) = &self.header_html {
            self.check_html_size(header.len())?;
        }
        if let Some(footer) = &self.footer_html {
            self.check_html_size(footer.len())?;
        }
        if let Some(text) = &self.header_text {
            if text.len() > 8192 {
                return Err(PdfError::InvalidArgument(
                    "header_text exceeds 8192 bytes".to_string(),
                ));
            }
        }
        if let Some(text) = &self.footer_text {
            if text.len() > 8192 {
                return Err(PdfError::InvalidArgument(
                    "footer_text exceeds 8192 bytes".to_string(),
                ));
            }
        }
        if self.timeout_secs == 0 || self.timeout_secs > 3_600 {
            return Err(PdfError::InvalidArgument(format!(
                "timeout_secs must be between 1 and 3600, got {}",
                self.timeout_secs
            )));
        }
        if self.virtual_time_budget_ms > 600_000 {
            return Err(PdfError::InvalidArgument(format!(
                "virtual_time_budget_ms must be at most 600000, got {}",
                self.virtual_time_budget_ms
            )));
        }
        let (page_w, page_h) = self.page_dimensions_mm()?;
        if let Some(margins) = self.margins {
            if ![margins.top, margins.right, margins.bottom, margins.left]
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0)
                || margins.left + margins.right >= page_w
                || margins.top + margins.bottom >= page_h
            {
                return Err(PdfError::InvalidMargins(format!(
                    "margins must be finite, not negative, and fit inside the page, got {margins:?}"
                )));
            }
        }
        if let Some(name) = &self.name {
            validate_download_name(name)?;
        }
        if let Some(metadata) = &self.metadata {
            for (what, value) in [
                ("title", &metadata.title),
                ("author", &metadata.author),
                ("subject", &metadata.subject),
                ("creator", &metadata.creator),
            ] {
                if value.as_ref().is_some_and(|v| v.len() > 8192) {
                    return Err(PdfError::Metadata(format!(
                        "metadata {what} exceeds 8192 bytes"
                    )));
                }
            }
            if metadata.keywords.len() > 256
                || metadata.keywords.iter().map(|k| k.len()).sum::<usize>() > 8192
            {
                return Err(PdfError::Metadata(
                    "metadata keywords exceed 256 entries / 8192 bytes total".to_string(),
                ));
            }
            if let Some(date) = &metadata.creation_date {
                if !crate::meta::is_valid_pdf_date(date) {
                    return Err(PdfError::Metadata(format!(
                        "creation_date must be a PDF date string starting with \"D:\", got {date:?}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// The oriented page dimensions in millimetres, validating the
    /// paper choice on the way.
    pub(crate) fn page_dimensions_mm(&self) -> Result<(f32, f32), PdfError> {
        let (width, height) = match self.custom_paper {
            Some((width, height)) => {
                if !width.is_finite()
                    || !height.is_finite()
                    || width <= 0.0
                    || height <= 0.0
                    || width > 5_080.0
                    || height > 5_080.0
                {
                    return Err(PdfError::InvalidPaperSize(format!(
                        "custom size {width}mm x {height}mm must be finite, positive, and at most 5080mm"
                    )));
                }
                (width, height)
            }
            None => PaperSize::from_name(&self.paper_size)
                .map(|paper| paper.dimensions_mm())
                .ok_or_else(|| PdfError::InvalidPaperSize(self.paper_size.clone()))?,
        };
        Ok(if self.landscape {
            (height, width)
        } else {
            (width, height)
        })
    }

    /// Reject options the selected engine cannot honour. Explicit
    /// builder options only: config defaults for the other engine
    /// are ignored, not errors.
    fn validate_for_engine(&self, engine: Engine) -> Result<(), PdfError> {
        #[allow(unused_variables)]
        let unsupported = |option: &'static str| PdfError::UnsupportedForEngine {
            option,
            engine: engine.name(),
        };
        match engine {
            #[cfg(feature = "chrome")]
            Engine::Chrome => {
                if self.header_text.is_some() {
                    return Err(unsupported("header_text"));
                }
                if self.footer_text.is_some() {
                    return Err(unsupported("footer_text"));
                }
                if self.page_numbers {
                    return Err(unsupported("page_numbers"));
                }
                if self.skip_first_page_header_footer {
                    return Err(unsupported("skip_first_page_header_footer"));
                }
                if self.pdf_a {
                    return Err(unsupported("pdf_a"));
                }
                if !self.images.is_empty() {
                    return Err(unsupported("add_image"));
                }
                if !self.fonts.is_empty() {
                    return Err(unsupported("add_font"));
                }
                if self.set_default_font && !self.default_font.is_empty() {
                    return Err(unsupported("default_font"));
                }
                if matches!(self.source, PdfSource::Url(_)) {
                    // The crate cannot rewrite a remote page, so
                    // page-shaping options set explicitly on a URL
                    // render are errors, not silent no-ops.
                    if self.set_paper {
                        return Err(unsupported("paper_size"));
                    }
                    if self.set_landscape {
                        return Err(unsupported("landscape"));
                    }
                    if self.margins.is_some() {
                        return Err(unsupported("margins"));
                    }
                    if self.header_html.is_some() {
                        return Err(unsupported("header_html"));
                    }
                    if self.footer_html.is_some() {
                        return Err(unsupported("footer_html"));
                    }
                    #[cfg(feature = "laravel")]
                    {
                        if self.header_view.is_some() {
                            return Err(unsupported("header_view"));
                        }
                        if self.footer_view.is_some() {
                            return Err(unsupported("footer_view"));
                        }
                    }
                }
                Ok(())
            }
            #[cfg(feature = "printpdf")]
            Engine::PrintPdf => {
                if matches!(self.source, PdfSource::Url(_)) {
                    return Err(unsupported("url source"));
                }
                if self.header_html.is_some() {
                    return Err(unsupported("header_html"));
                }
                if self.footer_html.is_some() {
                    return Err(unsupported("footer_html"));
                }
                #[cfg(feature = "laravel")]
                {
                    if self.header_view.is_some() {
                        return Err(unsupported("header_view"));
                    }
                    if self.footer_view.is_some() {
                        return Err(unsupported("footer_view"));
                    }
                }
                if self.set_chrome_path {
                    return Err(unsupported("chrome_path"));
                }
                if self.set_no_sandbox {
                    return Err(unsupported("no_sandbox"));
                }
                if self.set_timeout {
                    return Err(unsupported("timeout_secs"));
                }
                if self.set_virtual_time_budget {
                    return Err(unsupported("virtual_time_budget_ms"));
                }
                if self.allow_private_network {
                    return Err(unsupported("allow_private_network"));
                }
                if self.allow_file_urls {
                    return Err(unsupported("allow_file_urls"));
                }
                if self.user_agent.is_some() {
                    return Err(unsupported("user_agent"));
                }
                if self.proxy_server.is_some() {
                    return Err(unsupported("proxy_server"));
                }
                if !self.block_domains.is_empty() {
                    return Err(unsupported("block_domains"));
                }
                Ok(())
            }
        }
    }

    pub(crate) fn check_html_size(&self, len: usize) -> Result<(), PdfError> {
        if self.max_html_bytes > 0 && len > self.max_html_bytes {
            return Err(PdfError::InvalidArgument(format!(
                "HTML input of {len} bytes exceeds the maximum of {} bytes",
                self.max_html_bytes
            )));
        }
        Ok(())
    }

    /// The HTML to render for HTML, file, and view sources, with
    /// the size cap applied. URL sources never reach here (Chrome
    /// navigates to them; printpdf rejects them earlier).
    #[cfg(any(feature = "chrome", feature = "printpdf"))]
    pub(crate) fn resolve_html(&self) -> Result<String, PdfError> {
        let html = match &self.source {
            PdfSource::Html(html) => html.clone(),
            PdfSource::File(path) => read_html_file(path, self.max_html_bytes)?,
            #[cfg(feature = "laravel")]
            PdfSource::View { name, data } => render_view_source(name, data)?,
            PdfSource::Url(_) => {
                return Err(PdfError::InvalidArgument(
                    "a URL source has no HTML to resolve".to_string(),
                ))
            }
        };
        self.check_html_size(html.len())?;
        Ok(html)
    }
}

/// Read an HTML file, refusing it while streaming when it passes
/// `max_html_bytes` (`0` means no limit), so an oversized file is
/// rejected without first being read whole into memory.
#[cfg(any(feature = "chrome", feature = "printpdf"))]
fn read_html_file(path: &Path, max_html_bytes: usize) -> Result<String, PdfError> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    if max_html_bytes > 0 {
        file.take(max_html_bytes as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > max_html_bytes {
            return Err(PdfError::InvalidArgument(format!(
                "HTML file exceeds the maximum of {max_html_bytes} bytes"
            )));
        }
    } else {
        let mut file = file;
        file.read_to_end(&mut bytes)?;
    }
    String::from_utf8(bytes)
        .map_err(|_| PdfError::InvalidArgument("HTML file is not valid UTF-8".to_string()))
}

/// Render a MiniJinja view to HTML. Fails cleanly outside the
/// application instead of panicking the way the framework's `view()`
/// helper does there.
#[cfg(all(feature = "laravel", any(feature = "chrome", feature = "printpdf")))]
pub(crate) fn render_view_source(name: &str, data: &serde_json::Value) -> Result<String, PdfError> {
    if laravel::context::Context::current().is_none() {
        return Err(PdfError::ViewRender(
            "views can only be rendered inside the application: while it handles a request or runs a command".to_string(),
        ));
    }
    laravel::view::view(name, data.clone())
        .render()
        .map(|html| html.into_string())
        .map_err(|error| PdfError::ViewRender(error.to_string()))
}

/// `Content-Disposition` for an inline PDF response. Non-ASCII names
/// use the RFC 5987 encoding so the filename survives the header.
#[cfg(feature = "laravel")]
fn content_disposition_inline(name: &str) -> String {
    if name.is_ascii() && !name.contains(['"', '\\']) {
        format!("inline; filename=\"{name}\"")
    } else {
        format!(
            "inline; filename=\"document.pdf\"; filename*=UTF-8''{}",
            percent_encode(name)
        )
    }
}

/// Percent-encode a string for a header value, leaving unreserved
/// characters alone.
#[cfg(feature = "laravel")]
fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A download name is one filename: no separators, no control
/// characters, not empty.
fn validate_download_name(name: &str) -> Result<(), PdfError> {
    if name.is_empty()
        || name.trim_matches('.').is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', '"', '\0'])
        || name.chars().any(|c| c.is_control())
    {
        return Err(PdfError::InvalidName(name.to_string()));
    }
    Ok(())
}

/// Write PDF bytes to `path` through a temporary sibling and a
/// rename, so a symlink planted at `path` is replaced itself rather
/// than followed onto a victim file, and no reader sees a partial
/// PDF.
fn write_pdf_atomically(path: &Path, bytes: &[u8]) -> Result<(), PdfError> {
    use std::io::Write;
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
            options.mode(0o644);
        }
        match options.open(&tmp) {
            Ok(mut file) => {
                let result = file
                    .write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .and_then(|()| std::fs::rename(&tmp, path));
                if result.is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
                return result.map_err(PdfError::from);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(PdfError::from(e)),
        }
    }
    Err(PdfError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create a unique temporary PDF file",
    )))
}

/// The text of the first `<title>` element, trimmed, or `None` when
/// there is no title or it is empty. Tag matching is
/// case-insensitive; the common entities are decoded so
/// `Fish &amp; Chips` titles the PDF `Fish & Chips`. This is the
/// document-title fallback both engines apply when no metadata
/// title is set.
#[cfg(any(feature = "chrome", feature = "printpdf", test))]
pub(crate) fn extract_html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0usize;
    let (after_open, close) = loop {
        let open = lower[from..].find("<title")? + from;
        let after_name = open + "<title".len();
        let next = html.as_bytes().get(after_name).copied()?;
        if !matches!(next, b' ' | b'\t' | b'\n' | b'\r' | b'>') {
            from = open + 1;
            continue;
        }
        let after_open = lower[open..].find('>')? + open + 1;
        let close = lower[after_open..].find("</title>")? + after_open;
        break (after_open, close);
    };
    let raw = html[after_open..close].trim();
    if raw.is_empty() {
        return None;
    }
    // Decode entities in one pass, so "&amp;lt;" becomes "&lt;", not
    // "<" (the chained-replace version double-decoded).
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            rest = "";
            break;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix('#')
                .and_then(|n| {
                    if let Some(hex) = n.strip_prefix('x').or_else(|| n.strip_prefix('X')) {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        n.parse::<u32>().ok()
                    }
                })
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    let mut collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.len() > 8192 {
        let mut cut = 8192;
        while !collapsed.is_char_boundary(cut) {
            cut -= 1;
        }
        collapsed.truncate(cut);
    }
    if collapsed.is_empty() {
        None
    } else {
        Some(collapsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_sizes_validate() {
        assert!(Pdf::is_valid_paper_size("A4"));
        assert!(Pdf::is_valid_paper_size("Letter"));
        assert!(Pdf::is_valid_paper_size("A0"));
        assert!(Pdf::is_valid_paper_size("Ledger"));
        assert!(Pdf::is_valid_paper_size("B5"));
        assert!(Pdf::is_valid_paper_size("Executive"));
        assert!(!Pdf::is_valid_paper_size("A6x"));
        assert!(Pdf::is_valid_paper_size("a4"));
    }

    #[test]
    fn units_convert_to_mm() {
        assert!((Unit::Millimeter.to_mm(10.0) - 10.0).abs() < f32::EPSILON);
        assert!((Unit::Centimeter.to_mm(1.0) - 10.0).abs() < f32::EPSILON);
        assert!((Unit::Inch.to_mm(1.0) - 25.4).abs() < 0.001);
        assert!((Unit::Pixel.to_mm(96.0) - 25.4).abs() < 0.001);
        assert!((Unit::Point.to_mm(72.0) - 25.4).abs() < 0.001);
    }

    #[test]
    fn when_and_unless_apply_conditionally() {
        let pdf = Pdf::from_html("x").when(true, |pdf| pdf.landscape(true));
        assert!(pdf.landscape);
        let pdf = Pdf::from_html("x").when(false, |pdf| pdf.landscape(true));
        assert!(!pdf.landscape);
        let pdf = Pdf::from_html("x").unless(true, |pdf| pdf.landscape(true));
        assert!(!pdf.landscape);
        let pdf = Pdf::from_html("x").unless(false, |pdf| pdf.landscape(true));
        assert!(pdf.landscape);
    }

    #[test]
    fn download_name_defaults_to_document_pdf() {
        assert_eq!(Pdf::from_html("x").download_name(), "document.pdf");
        assert_eq!(
            Pdf::from_html("x").name("invoice-42.pdf").download_name(),
            "invoice-42.pdf"
        );
    }

    #[test]
    fn download_names_validate() {
        assert!(validate_download_name("invoice-42.pdf").is_ok());
        for bad in [
            "",
            "../escape.pdf",
            "dir/file.pdf",
            "a\\b.pdf",
            "a\0b.pdf",
            "a\nb.pdf",
            "in\"voice.pdf",
        ] {
            assert!(validate_download_name(bad).is_err(), "{bad:?} passed");
        }
    }

    #[test]
    fn inlined_image_builds_a_data_uri() {
        let uri = inlined_image(b"\x89PNG", "image/png").unwrap();
        assert!(uri.starts_with("data:image/png;base64,"));
        assert!(inlined_image(b"x", "not a mime").is_err());
        assert!(inlined_image(b"x", "text/").is_err());
    }

    #[test]
    fn base64_encoding_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[cfg(feature = "laravel")]
    #[test]
    fn inline_disposition_quotes_ascii_and_encodes_the_rest() {
        assert_eq!(
            content_disposition_inline("invoice-42.pdf"),
            "inline; filename=\"invoice-42.pdf\""
        );
        assert_eq!(
            content_disposition_inline("facturé.pdf"),
            "inline; filename=\"document.pdf\"; filename*=UTF-8''factur%C3%A9.pdf"
        );
    }

    #[test]
    fn validation_runs_before_rendering() {
        let pdf = Pdf::from_html("x").margins(Margins::all(-1.0));
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidMargins(_))));
        let pdf = Pdf::from_html("x").paper_size("A6x");
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidPaperSize(_))));
        let pdf = Pdf::from_html("x").custom_paper_size(0.0, 10.0, Unit::Millimeter);
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidPaperSize(_))));
        let pdf = Pdf::from_html("x").name("../escape.pdf");
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidName(_))));
        let pdf = Pdf::from_html("x".repeat(100)).max_html_bytes(10);
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidArgument(_))));
        let pdf = Pdf::from_html("x").timeout_secs(0);
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidArgument(_))));
    }

    #[test]
    fn engine_names_resolve_against_compiled_features() {
        assert!(Engine::is_known_name("chrome"));
        assert!(Engine::is_known_name(" PrintPdf "));
        assert!(!Engine::is_known_name("wkhtmltopdf"));
        for engine in Engine::compiled() {
            assert_eq!(Engine::from_name(engine.name()), Some(engine));
        }
        // A config naming an uncompiled or unknown engine is a
        // render-time error, and an explicit builder engine clears it.
        let config = PdfConfig {
            engine: "wkhtmltopdf".to_string(),
            ..PdfConfig::default()
        };
        let pdf = PdfRenderer::new(&config).html("x");
        assert!(matches!(
            pdf.resolve_engine(),
            Err(PdfError::EngineNotCompiled(_))
        ));
        #[cfg(any(feature = "chrome", feature = "printpdf"))]
        {
            let engine = Engine::compiled()[0];
            let pdf = PdfRenderer::new(&config).html("x").engine(engine);
            assert_eq!(pdf.resolve_engine().unwrap(), engine);
        }
    }

    #[cfg(not(any(feature = "chrome", feature = "printpdf")))]
    #[tokio::test]
    async fn no_engine_compiled_is_a_clean_error() {
        let pdf = Pdf::from_html("<p>x</p>");
        assert!(matches!(pdf.bytes().await, Err(PdfError::NoEngine)));
    }

    #[cfg(feature = "chrome")]
    #[test]
    fn printpdf_options_are_errors_on_chrome() {
        for pdf in [
            Pdf::from_html("x").header_text("head"),
            Pdf::from_html("x").footer_text("foot"),
            Pdf::from_html("x").page_numbers(true),
            Pdf::from_html("x").skip_first_page_header_footer(true),
            Pdf::from_html("x").pdf_a(true),
            Pdf::from_html("x").add_image("logo.png", vec![1]),
            Pdf::from_html("x").add_font("Invoice", vec![1]),
            Pdf::from_html("x").default_font("Noto Sans"),
        ] {
            assert!(
                matches!(
                    pdf.validate_for_engine(Engine::Chrome),
                    Err(PdfError::UnsupportedForEngine {
                        engine: "chrome",
                        ..
                    })
                ),
                "expected unsupported-for-chrome error"
            );
        }
        // Defaults and explicit offs are fine.
        assert!(Pdf::from_html("x")
            .page_numbers(false)
            .validate_for_engine(Engine::Chrome)
            .is_ok());
    }

    #[cfg(feature = "chrome")]
    #[test]
    fn url_source_page_options_are_errors_on_chrome() {
        for pdf in [
            Pdf::from_url("https://example.com").paper_size("Letter"),
            Pdf::from_url("https://example.com").landscape(true),
            Pdf::from_url("https://example.com").margins(Margins::all(10.0)),
            Pdf::from_url("https://example.com").header_html("<b>head</b>"),
            Pdf::from_url("https://example.com").footer_html("<b>foot</b>"),
        ] {
            assert!(matches!(
                pdf.validate_for_engine(Engine::Chrome),
                Err(PdfError::UnsupportedForEngine { .. })
            ));
        }
        // A plain URL render, and page options on HTML, are fine.
        assert!(Pdf::from_url("https://example.com")
            .validate_for_engine(Engine::Chrome)
            .is_ok());
        assert!(Pdf::from_html("x")
            .paper_size("Letter")
            .landscape(true)
            .margins(Margins::all(10.0))
            .header_html("<b>head</b>")
            .validate_for_engine(Engine::Chrome)
            .is_ok());
    }

    #[cfg(feature = "printpdf")]
    #[test]
    fn chrome_options_are_errors_on_printpdf() {
        for pdf in [
            Pdf::from_url("https://example.com"),
            Pdf::from_html("x").header_html("<b>head</b>"),
            Pdf::from_html("x").footer_html("<b>foot</b>"),
            Pdf::from_html("x").chrome_path("/usr/bin/chromium"),
            Pdf::from_html("x").no_sandbox(false),
            Pdf::from_html("x").timeout_secs(10),
            Pdf::from_html("x").virtual_time_budget_ms(100),
            Pdf::from_html("x").allow_private_network(true),
            Pdf::from_html("x").allow_file_urls(true),
            Pdf::from_html("x").user_agent("agent"),
            Pdf::from_html("x").proxy_server("http://proxy:8080"),
            Pdf::from_html("x").block_domain("example.com"),
        ] {
            assert!(
                matches!(
                    pdf.validate_for_engine(Engine::PrintPdf),
                    Err(PdfError::UnsupportedForEngine {
                        engine: "printpdf",
                        ..
                    })
                ),
                "expected unsupported-for-printpdf error"
            );
        }
        // Config defaults for Chrome (timeout, sandbox, binary) do
        // not make a printpdf render an error: only explicit
        // builder options do.
        assert!(Pdf::from_html("x")
            .validate_for_engine(Engine::PrintPdf)
            .is_ok());
    }

    #[test]
    fn html_title_extraction_decodes_entities_once() {
        assert_eq!(
            extract_html_title("<html><head><title>Fish &amp; Chips</title></head>"),
            Some("Fish & Chips".to_string())
        );
        assert_eq!(
            extract_html_title("<title>&amp;lt;</title>"),
            Some("&lt;".to_string())
        );
        assert_eq!(extract_html_title("<p>no title</p>"), None);
        assert_eq!(extract_html_title("<title>  </title>"), None);
    }

    #[test]
    fn security_source_debug_redacts_html_and_url_credentials() {
        let html = format!("{:?}", PdfSource::Html("<p>secret-token-123</p>".into()));
        assert!(!html.contains("secret-token-123"), "{html}");
        let url = format!(
            "{:?}",
            PdfSource::Url("https://user:hunter2secret@example.com/?token=abc".into())
        );
        assert!(!url.contains("hunter2secret"), "{url}");
    }

    #[test]
    fn security_header_footer_and_metadata_are_capped() {
        let big = "x".repeat(20_000);
        assert!(Pdf::from_html("<p>hi</p>")
            .max_html_bytes(1_000)
            .header_html(big.clone())
            .validate()
            .is_err());
        assert!(Pdf::from_html("<p>hi</p>")
            .max_html_bytes(1_000)
            .footer_html(big)
            .validate()
            .is_err());
        let meta = PdfMetadata::new().title("t".repeat(20_000));
        assert!(Pdf::from_html("<p>hi</p>")
            .metadata(meta)
            .validate()
            .is_err());
        let meta = PdfMetadata::new().keywords((0..10_000).map(|i| format!("k{i}")));
        assert!(Pdf::from_html("<p>hi</p>")
            .metadata(meta)
            .validate()
            .is_err());
    }

    #[test]
    fn security_html_title_is_capped() {
        let html = format!("<title>{}</title>", "t".repeat(100_000));
        assert!(extract_html_title(&html).unwrap().len() <= 8192);
    }

    #[cfg(unix)]
    #[test]
    fn security_save_write_does_not_follow_symlink() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-pdf-save-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep").unwrap();
        let link = dir.join("out.pdf");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        write_pdf_atomically(&link, b"%PDF-fake").unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        assert_eq!(std::fs::read(&link).unwrap(), b"%PDF-fake");
        assert!(!std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
