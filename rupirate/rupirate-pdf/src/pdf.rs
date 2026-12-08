use std::path::{Path, PathBuf};

use laravel::context::Context;
use laravel::http::{Download, Response};
use laravel::storage;
use laravel::view::view as render_view;
use rupirate_browsershot::{Browsershot, BrowsershotError};
use serde::Serialize;

use crate::config::PdfConfig;
use crate::meta::{apply_metadata, PdfMetadata};
use crate::page_css::{inject as inject_print_css, PrintInjection};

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
    #[error("invalid scale {0}; scale must be between 0.1 and 2.0")]
    InvalidScale(f32),
    #[error("invalid margins: {0}")]
    InvalidMargins(String),
    #[error("invalid page ranges {0:?}; use pages like \"1-3, 5\"")]
    InvalidPageRanges(String),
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
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<BrowsershotError> for PdfError {
    fn from(error: BrowsershotError) -> Self {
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

/// Paper sizes the builder accepts, by name.
pub const PAPER_SIZES: &[&str] = &[
    "A0", "A1", "A2", "A3", "A4", "A5", "A6", "Legal", "Ledger", "Letter", "Tabloid",
];

/// Standard paper formats, as in upstream `Format`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    A0,
    A1,
    A2,
    A3,
    A4,
    A5,
    A6,
    Letter,
    Legal,
    Tabloid,
    Ledger,
}

impl Format {
    /// The name this format is known by, e.g. `A4`.
    pub fn name(self) -> &'static str {
        match self {
            Format::A0 => "A0",
            Format::A1 => "A1",
            Format::A2 => "A2",
            Format::A3 => "A3",
            Format::A4 => "A4",
            Format::A5 => "A5",
            Format::A6 => "A6",
            Format::Letter => "Letter",
            Format::Legal => "Legal",
            Format::Tabloid => "Tabloid",
            Format::Ledger => "Ledger",
        }
    }

    /// Parse a format name, case-insensitively. Returns `None` for
    /// anything not in [`PAPER_SIZES`].
    pub fn from_name(name: &str) -> Option<Self> {
        PAPER_SIZES
            .iter()
            .find(|size| size.eq_ignore_ascii_case(name))
            .and_then(|size| match *size {
                "A0" => Some(Format::A0),
                "A1" => Some(Format::A1),
                "A2" => Some(Format::A2),
                "A3" => Some(Format::A3),
                "A4" => Some(Format::A4),
                "A5" => Some(Format::A5),
                "A6" => Some(Format::A6),
                "Letter" => Some(Format::Letter),
                "Legal" => Some(Format::Legal),
                "Tabloid" => Some(Format::Tabloid),
                "Ledger" => Some(Format::Ledger),
                _ => None,
            })
    }
}

/// Page orientation, as in upstream `Orientation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

/// Length units for margins and custom paper sizes, as in upstream `Unit`.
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

/// What to render: raw HTML, a URL, or a framework view.
#[derive(Clone, Debug)]
pub enum PdfSource {
    /// Raw HTML, rendered through Browsershot as a data URL.
    Html(String),
    /// A URL (http(s), or `file://` with [`Pdf::allow_file_urls`]).
    Url(String),
    /// A MiniJinja view name plus its data, rendered to HTML first.
    View {
        name: String,
        data: serde_json::Value,
    },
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
    /// Equal margins on all sides.
    pub fn all(mm: f32) -> Self {
        Self {
            top: mm,
            right: mm,
            bottom: mm,
            left: mm,
        }
    }

    /// Margins from values in another unit.
    pub fn with_unit(top: f32, right: f32, bottom: f32, left: f32, unit: Unit) -> Self {
        Self {
            top: unit.to_mm(top),
            right: unit.to_mm(right),
            bottom: unit.to_mm(bottom),
            left: unit.to_mm(left),
        }
    }
}

/// Placeholder for the current page number inside header/footer HTML.
/// The CLI driver cannot substitute it (Chrome's print pipeline has no
/// CSS page counter), so it appears literally; see the Limitations
/// section in DOCUMENTATION.md.
pub const PAGE_NUMBER: &str = "PAGE_NUMBER";

/// Placeholder for the total page count inside header/footer HTML. Same
/// caveat as [`PAGE_NUMBER`].
pub const TOTAL_PAGES: &str = "TOTAL_PAGES";

/// Build a `data:` URI for an image, for use in headers, footers, and
/// views. The bytes and MIME type come from the caller: this helper never
/// reads a path or fetches a URL.
pub fn inlined_image(bytes: &[u8], mime: &str) -> Result<String, PdfError> {
    if !is_valid_mime(mime) {
        return Err(PdfError::InvalidArgument(format!(
            "MIME type must look like \"type/subtype\", got {mime:?}"
        )));
    }
    use base64::Engine;
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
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

/// The rendering service, configured from [`PdfConfig`].
///
/// Inject it into a handler or command, then build a [`Pdf`] from HTML, a
/// view, or a URL:
///
/// ```ignore
/// let bytes = renderer.html("<h1>Invoice</h1>").paper_size("A4").bytes().await?;
/// ```
#[derive(Clone, Debug)]
pub struct PdfRenderer {
    chrome_path: String,
    paper_size: String,
    landscape: bool,
    timeout_secs: u64,
    virtual_time_budget_ms: u64,
    no_sandbox: bool,
}

impl PdfRenderer {
    /// Build from the package config section.
    pub fn new(config: &PdfConfig) -> Self {
        Self {
            chrome_path: config.chrome_path.clone(),
            paper_size: config.paper_size.clone(),
            landscape: config.landscape,
            timeout_secs: config.timeout_secs,
            virtual_time_budget_ms: config.virtual_time_budget_ms,
            no_sandbox: config.no_sandbox,
        }
    }

    /// Defaults: auto-resolved Chrome binary, A4, portrait, 30s timeout.
    pub fn from_defaults() -> Self {
        Self {
            chrome_path: String::new(),
            paper_size: "A4".to_string(),
            landscape: false,
            timeout_secs: 30,
            virtual_time_budget_ms: 5000,
            no_sandbox: true,
        }
    }

    /// Start a PDF from raw HTML.
    pub fn html(&self, html: impl Into<String>) -> Pdf {
        Pdf::from_source(PdfSource::Html(html.into()), self)
    }

    /// Start a PDF from a URL.
    pub fn url(&self, url: impl Into<String>) -> Pdf {
        Pdf::from_source(PdfSource::Url(url.into()), self)
    }

    /// Start a PDF from a framework view, rendered to HTML first.
    /// `data` is any serializable value: `json!({...})` or a struct.
    pub fn view(&self, name: impl Into<String>, data: impl Serialize) -> Pdf {
        Pdf::from_source(
            PdfSource::View {
                name: name.into(),
                data: serde_json::to_value(data).unwrap_or(serde_json::Value::Null),
            },
            self,
        )
    }

    /// The configured browser binary, or the auto-resolved one when the
    /// configured path is empty. Resolution order: explicit path,
    /// `BROWSERSHOT_CHROME_BINARY`, `PATH`, well-known install paths.
    pub fn chrome_path(&self) -> String {
        if self.chrome_path.is_empty() {
            rupirate_browsershot::resolve_chrome_binary()
                .to_string_lossy()
                .into_owned()
        } else {
            self.chrome_path.clone()
        }
    }

    /// The configured default paper size.
    pub fn paper_size(&self) -> &str {
        &self.paper_size
    }
}

/// One PDF render: source + options, built fluently, executed with
/// [`Pdf::bytes`], [`Pdf::save`], [`Pdf::download`], or [`Pdf::inline`].
#[derive(Clone, Debug)]
pub struct Pdf {
    source: PdfSource,
    chrome_path: String,
    paper_size: String,
    custom_paper: Option<(f32, f32)>,
    landscape: bool,
    margins: Option<Margins>,
    header_html: Option<String>,
    footer_html: Option<String>,
    header_view: Option<(String, serde_json::Value)>,
    footer_view: Option<(String, serde_json::Value)>,
    scale: f32,
    timeout_secs: u64,
    virtual_time_budget_ms: u64,
    no_sandbox: bool,
    allow_private_network: bool,
    allow_file_urls: bool,
    user_agent: Option<String>,
    proxy_server: Option<String>,
    block_domains: Vec<String>,
    disk: Option<String>,
    name: Option<String>,
    page_ranges: Option<String>,
    tagged: bool,
    document_outline: bool,
    meta: Option<PdfMetadata>,
}

/// HTML the crate owns, ready to hand to Browsershot, or a URL to render.
enum ResolvedSource {
    Html(String),
    Url(String),
}

impl Pdf {
    fn from_source(source: PdfSource, renderer: &PdfRenderer) -> Self {
        Self {
            source,
            chrome_path: renderer.chrome_path.clone(),
            paper_size: renderer.paper_size.clone(),
            custom_paper: None,
            landscape: renderer.landscape,
            margins: None,
            header_html: None,
            footer_html: None,
            header_view: None,
            footer_view: None,
            scale: 1.0,
            timeout_secs: renderer.timeout_secs,
            virtual_time_budget_ms: renderer.virtual_time_budget_ms,
            no_sandbox: renderer.no_sandbox,
            allow_private_network: false,
            allow_file_urls: false,
            user_agent: None,
            proxy_server: None,
            block_domains: Vec::new(),
            disk: None,
            name: None,
            page_ranges: None,
            tagged: false,
            document_outline: false,
            meta: None,
        }
    }

    /// Start a PDF from raw HTML with default settings (no framework needed).
    pub fn from_html(html: impl Into<String>) -> Self {
        PdfRenderer::from_defaults().html(html)
    }

    /// Start a PDF from a URL with default settings (no framework needed).
    pub fn from_url(url: impl Into<String>) -> Self {
        PdfRenderer::from_defaults().url(url)
    }

    /// Start a PDF from a framework view with default settings. Rendering
    /// happens inside the application; it fails with [`PdfError::ViewRender`]
    /// when called outside one.
    pub fn from_view(name: impl Into<String>, data: impl Serialize) -> Self {
        PdfRenderer::from_defaults().view(name, data)
    }

    /// The source being rendered.
    pub fn source(&self) -> &PdfSource {
        &self.source
    }

    /// Paper size by name: one of `A0`, `A1`, `A2`, `A3`, `A4`, `A5`,
    /// `A6`, `Legal`, `Ledger`, `Letter`, `Tabloid`.
    pub fn paper_size(mut self, size: impl Into<String>) -> Self {
        self.paper_size = size.into();
        self.custom_paper = None;
        self
    }

    /// Paper format from the [`Format`] enum.
    pub fn format(mut self, format: Format) -> Self {
        self.paper_size = format.name().to_string();
        self.custom_paper = None;
        self
    }

    /// Custom paper size in the given unit. Upstream calls this
    /// `paper_size(width, height, unit)`; this crate already uses
    /// `paper_size` for named sizes, so the custom-size method has its
    /// own name.
    pub fn custom_paper_size(mut self, width: f32, height: f32, unit: Unit) -> Self {
        self.custom_paper = Some((unit.to_mm(width), unit.to_mm(height)));
        self
    }

    /// Landscape orientation.
    pub fn landscape(mut self, landscape: bool) -> Self {
        self.landscape = landscape;
        self
    }

    /// Page orientation from the [`Orientation`] enum.
    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.landscape = orientation == Orientation::Landscape;
        self
    }

    /// Page margins in millimetres.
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

    /// HTML rendered at the top of every page.
    pub fn header_html(mut self, html: impl Into<String>) -> Self {
        self.header_html = Some(html.into());
        self
    }

    /// HTML rendered at the bottom of every page.
    pub fn footer_html(mut self, html: impl Into<String>) -> Self {
        self.footer_html = Some(html.into());
        self
    }

    /// A view rendered as the header on every page.
    pub fn header_view(mut self, name: impl Into<String>, data: impl Serialize) -> Self {
        self.header_view = Some((
            name.into(),
            serde_json::to_value(data).unwrap_or(serde_json::Value::Null),
        ));
        self
    }

    /// A view rendered as the footer on every page.
    pub fn footer_view(mut self, name: impl Into<String>, data: impl Serialize) -> Self {
        self.footer_view = Some((
            name.into(),
            serde_json::to_value(data).unwrap_or(serde_json::Value::Null),
        ));
        self
    }

    /// Page scale (1.0 = 100%). Must be between 0.1 and 2.0.
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Seconds before the render is killed.
    pub fn timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }

    /// Milliseconds of virtual time Chrome waits for JS and network to
    /// settle before printing.
    pub fn virtual_time_budget_ms(mut self, ms: u64) -> Self {
        self.virtual_time_budget_ms = ms;
        self
    }

    /// The browser binary to shell out to. Empty means auto-resolve.
    pub fn chrome_path(mut self, path: impl Into<String>) -> Self {
        self.chrome_path = path.into();
        self
    }

    /// Pass `--no-sandbox` to Chrome. Default true: keep it on when the
    /// app runs in a container as root, where Chrome's sandbox cannot
    /// start.
    pub fn no_sandbox(mut self, no_sandbox: bool) -> Self {
        self.no_sandbox = no_sandbox;
        self
    }

    /// Allow `http(s)://` targets on loopback, private, and cloud
    /// metadata hosts. Default is deny: only set this when you trust
    /// every URL the PDF renders.
    pub fn allow_private_network(mut self, allow: bool) -> Self {
        self.allow_private_network = allow;
        self
    }

    /// Allow `file://` navigation targets and `file:` references inside
    /// HTML. Default is deny: only set this when you trust the HTML.
    pub fn allow_file_urls(mut self, allow: bool) -> Self {
        self.allow_file_urls = allow;
        self
    }

    /// User agent string sent to the rendered page.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    /// Proxy server for the rendered page, e.g. `http://proxy:8080`.
    pub fn proxy_server(mut self, proxy: impl Into<String>) -> Self {
        self.proxy_server = Some(proxy.into());
        self
    }

    /// Block a domain (and its subdomains) while rendering.
    pub fn block_domain(mut self, domain: impl Into<String>) -> Self {
        self.block_domains.push(domain.into());
        self
    }

    /// Block several domains (and their subdomains) while rendering.
    pub fn block_domains(mut self, domains: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.block_domains
            .extend(domains.into_iter().map(Into::into));
        self
    }

    /// Storage disk to write to in [`Pdf::save`], e.g. `local` or `s3`.
    /// Without a disk, `save()` writes to the plain filesystem.
    pub fn disk(mut self, disk: impl Into<String>) -> Self {
        self.disk = Some(disk.into());
        self
    }

    /// Filename for [`Pdf::download`] and [`Pdf::inline`]. Defaults to
    /// `document.pdf`.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Pages to include, e.g. `"1-3, 5"`. Recorded and validated, but the
    /// Chrome CLI cannot apply it: see [`Pdf::unsupported_options`].
    pub fn page_ranges(mut self, ranges: impl Into<String>) -> Self {
        self.page_ranges = Some(ranges.into());
        self
    }

    /// Generate a tagged (accessible) PDF. Recorded, but the Chrome CLI
    /// cannot apply it: see [`Pdf::unsupported_options`].
    pub fn tagged(mut self) -> Self {
        self.tagged = true;
        self
    }

    /// Generate a document outline (bookmarks) from the headings.
    /// Recorded, but the Chrome CLI cannot apply it: see
    /// [`Pdf::unsupported_options`].
    pub fn document_outline(mut self) -> Self {
        self.document_outline = true;
        self
    }

    /// Document metadata (title, author, subject, keywords, creator,
    /// creation date), patched into the finished PDF.
    pub fn meta(mut self, meta: PdfMetadata) -> Self {
        self.meta = Some(meta);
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

    /// The filename [`Pdf::download`] and [`Pdf::inline`] use.
    pub fn download_name(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| "document.pdf".to_string())
    }

    /// Whether `size` is a paper size this package knows.
    pub fn is_valid_paper_size(size: &str) -> bool {
        PAPER_SIZES.contains(&size)
    }

    /// Options set on this builder that the Chrome CLI cannot express.
    ///
    /// For HTML and view sources, paper size, orientation, margins, and
    /// header/footer are applied with injected CSS, so only `scale`,
    /// `page_ranges`, `tagged`, and `document_outline` remain. For URL
    /// sources the crate cannot rewrite the remote page, so the paper
    /// and header/footer options are listed too.
    pub fn unsupported_options(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if matches!(self.source, PdfSource::Url(_)) {
            if self.paper_size != "A4" || self.custom_paper.is_some() {
                out.push("paper_size");
            }
            if self.landscape {
                out.push("landscape");
            }
            if self.margins.is_some() {
                out.push("margins");
            }
            if self.header_html.is_some() || self.header_view.is_some() {
                out.push("header_html");
            }
            if self.footer_html.is_some() || self.footer_view.is_some() {
                out.push("footer_html");
            }
        }
        if self.scale != 1.0 {
            out.push("scale");
        }
        if self.page_ranges.is_some() {
            out.push("page_ranges");
        }
        if self.tagged {
            out.push("tagged");
        }
        if self.document_outline {
            out.push("document_outline");
        }
        out
    }

    /// Render the PDF and return its bytes.
    pub async fn bytes(&self) -> Result<Vec<u8>, PdfError> {
        self.validate()?;
        let source = self.resolve_source().await?;
        let shot = self.build_shot(source);
        // Browsershot runs Chrome synchronously; keep it off the async
        // executor thread.
        let mut bytes = tokio::task::spawn_blocking(move || shot.pdf_bytes())
            .await
            .map_err(|error| {
                PdfError::Io(std::io::Error::other(format!(
                    "render task failed: {error}"
                )))
            })??;
        if let Some(meta) = &self.meta {
            bytes = apply_metadata(&bytes, meta)?;
        }
        Ok(bytes)
    }

    /// Render the PDF and write it to `path`. Without a disk this is a
    /// plain filesystem path (parent directories are created); with
    /// [`Pdf::disk`] the path is relative to that disk. Returns the path
    /// written.
    pub async fn save(&self, path: impl AsRef<Path>) -> Result<PathBuf, PdfError> {
        let bytes = self.bytes().await?;
        let path = path.as_ref().to_path_buf();
        match &self.disk {
            Some(disk) => {
                storage::disk(disk)
                    .map_err(|error| PdfError::Storage(error.to_string()))?
                    .put(&path.to_string_lossy(), bytes)
                    .await
                    .map_err(|error| PdfError::Storage(error.to_string()))?;
            }
            None => {
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        tokio::fs::create_dir_all(parent).await?;
                    }
                }
                tokio::fs::write(&path, bytes).await?;
            }
        }
        Ok(path)
    }

    /// Render the PDF as a download response for a handler to return.
    pub async fn download(self) -> Result<Download, PdfError> {
        let name = self.download_name();
        let bytes = self.bytes().await?;
        Ok(Download::new(name, bytes))
    }

    /// Render the PDF as an inline response for a handler to return: the
    /// browser shows it instead of downloading it.
    pub async fn inline(self) -> Result<Response, PdfError> {
        let name = self.download_name();
        let bytes = self.bytes().await?;
        Ok(Response::new(bytes)
            .with_header("Content-Type", "application/pdf")
            .with_header("Content-Disposition", content_disposition_inline(&name)))
    }

    /// Render the PDF and return it base64-encoded.
    pub async fn base64(&self) -> Result<String, PdfError> {
        use base64::Engine;
        Ok(base64::engine::general_purpose::STANDARD.encode(self.bytes().await?))
    }

    /// Check every option before spawning Chrome, so a typo fails fast
    /// instead of producing a bad render.
    fn validate(&self) -> Result<(), PdfError> {
        if let Some((width, height)) = self.custom_paper {
            if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
                return Err(PdfError::InvalidPaperSize(format!(
                    "custom size {width}mm x {height}mm must be finite and positive"
                )));
            }
        } else if !Self::is_valid_paper_size(&self.paper_size) {
            return Err(PdfError::InvalidPaperSize(self.paper_size.clone()));
        }
        if !self.scale.is_finite() || !(0.1..=2.0).contains(&self.scale) {
            return Err(PdfError::InvalidScale(self.scale));
        }
        if let Some(margins) = self.margins {
            if ![margins.top, margins.right, margins.bottom, margins.left]
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0)
            {
                return Err(PdfError::InvalidMargins(format!(
                    "margins must be finite and not negative, got {margins:?}"
                )));
            }
        }
        if let Some(ranges) = &self.page_ranges {
            validate_page_ranges(ranges)?;
        }
        if let Some(name) = &self.name {
            validate_download_name(name)?;
        }
        Ok(())
    }

    /// Render views and inject print CSS, so Browsershot receives either
    /// finished HTML or a URL.
    async fn resolve_source(&self) -> Result<ResolvedSource, PdfError> {
        match &self.source {
            PdfSource::Url(url) => Ok(ResolvedSource::Url(url.clone())),
            PdfSource::Html(html) => Ok(ResolvedSource::Html(self.inject_print_css(html)?)),
            PdfSource::View { name, data } => {
                let html = render_view_source(name, data)?;
                Ok(ResolvedSource::Html(self.inject_print_css(&html)?))
            }
        }
    }

    /// Inject the `@page` rule and the header/footer divs into `html`.
    /// Header/footer views are rendered first; explicit HTML wins over a
    /// view when both are set.
    fn inject_print_css(&self, html: &str) -> Result<String, PdfError> {
        let header = match (&self.header_html, &self.header_view) {
            (Some(html), _) => Some(html.clone()),
            (None, Some((name, data))) => Some(render_view_source(name, data)?),
            (None, None) => None,
        };
        let footer = match (&self.footer_html, &self.footer_view) {
            (Some(html), _) => Some(html.clone()),
            (None, Some((name, data))) => Some(render_view_source(name, data)?),
            (None, None) => None,
        };
        Ok(inject_print_css(
            html,
            &PrintInjection {
                paper_size: &self.paper_size,
                custom_paper: self.custom_paper,
                landscape: self.landscape,
                margins: self.margins,
                header_html: header.as_deref(),
                footer_html: footer.as_deref(),
            },
        ))
    }

    /// Build the Browsershot capture for a resolved source.
    fn build_shot(&self, source: ResolvedSource) -> Browsershot {
        let mut shot = match source {
            ResolvedSource::Html(html) => Browsershot::html(html),
            ResolvedSource::Url(url) => Browsershot::url(url),
        };
        shot = shot
            .chrome_binary(self.resolved_chrome_path())
            .timeout_ms(self.timeout_secs.max(1).saturating_mul(1000))
            .delay_ms(self.virtual_time_budget_ms)
            .no_pdf_header_footer()
            .disable_dev_shm_usage()
            .allow_private_network(self.allow_private_network)
            .allow_file_urls(self.allow_file_urls);
        if self.no_sandbox {
            shot = shot.no_sandbox();
        }
        if let Some(user_agent) = &self.user_agent {
            shot = shot.user_agent(user_agent);
        }
        if let Some(proxy) = &self.proxy_server {
            shot = shot.proxy_server(proxy);
        }
        if !self.block_domains.is_empty() {
            shot = shot.block_domains(self.block_domains.iter().cloned());
        }
        shot
    }

    /// The Chrome binary to run: the explicit path, or the auto-resolved
    /// one when no path is configured.
    fn resolved_chrome_path(&self) -> String {
        if self.chrome_path.is_empty() {
            rupirate_browsershot::resolve_chrome_binary()
                .to_string_lossy()
                .into_owned()
        } else {
            self.chrome_path.clone()
        }
    }
}

/// Render a MiniJinja view to HTML. Fails cleanly outside the
/// application instead of panicking the way the framework's `view()`
/// helper does there.
fn render_view_source(name: &str, data: &serde_json::Value) -> Result<String, PdfError> {
    if Context::current().is_none() {
        return Err(PdfError::ViewRender(
            "views can only be rendered inside the application: while it handles a request or runs a command".to_string(),
        ));
    }
    render_view(name, data.clone())
        .render()
        .map(|html| html.into_string())
        .map_err(|error| PdfError::ViewRender(error.to_string()))
}

/// `Content-Disposition` for an inline PDF response. Non-ASCII names use
/// the RFC 5987 encoding so the filename survives the header.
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

/// Page ranges look like `"1-3, 5"`: comma-separated pages or ranges,
/// each starting at 1, each range low to high.
fn validate_page_ranges(ranges: &str) -> Result<(), PdfError> {
    let invalid = || PdfError::InvalidPageRanges(ranges.to_string());
    if ranges.trim().is_empty() {
        return Err(invalid());
    }
    for part in ranges.split(',') {
        let part = part.trim();
        let mut bounds = part.splitn(2, '-');
        let first: u32 = bounds
            .next()
            .and_then(|n| n.trim().parse().ok())
            .ok_or_else(invalid)?;
        if first == 0 {
            return Err(invalid());
        }
        if let Some(last) = bounds.next() {
            let last: u32 = last.trim().parse().map_err(|_| invalid())?;
            if last < first {
                return Err(invalid());
            }
        }
        if bounds.next().is_some() {
            return Err(invalid());
        }
    }
    Ok(())
}

/// A download name is one filename: no separators, no control
/// characters, not empty.
fn validate_download_name(name: &str) -> Result<(), PdfError> {
    if name.is_empty() || name.contains(['/', '\\', '\0']) || name.chars().any(|c| c.is_control()) {
        return Err(PdfError::InvalidName(name.to_string()));
    }
    Ok(())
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
        assert!(!Pdf::is_valid_paper_size("A6x"));
        assert!(!Pdf::is_valid_paper_size("a4"));
    }

    #[test]
    fn format_names_round_trip() {
        for format in [
            Format::A0,
            Format::A1,
            Format::A2,
            Format::A3,
            Format::A4,
            Format::A5,
            Format::A6,
            Format::Letter,
            Format::Legal,
            Format::Tabloid,
            Format::Ledger,
        ] {
            assert_eq!(Format::from_name(format.name()), Some(format));
        }
        assert_eq!(Format::from_name("a4"), Some(Format::A4));
        assert_eq!(Format::from_name("B5"), None);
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
    fn unsupported_options_depend_on_the_source() {
        // HTML sources get paper size, orientation, margins, and
        // header/footer applied with CSS, so only the CDP-only options
        // remain.
        let html = Pdf::from_html("x")
            .paper_size("Letter")
            .landscape(true)
            .margins(Margins::all(10.0))
            .header_html("<b>head</b>")
            .scale(0.9)
            .page_ranges("1-2")
            .tagged()
            .document_outline();
        assert_eq!(
            html.unsupported_options(),
            ["scale", "page_ranges", "tagged", "document_outline"]
        );
        // URL sources cannot be rewritten, so everything is listed.
        let url = Pdf::from_url("https://example.com")
            .paper_size("Letter")
            .landscape(true)
            .margins(Margins::all(10.0))
            .header_html("<b>head</b>")
            .scale(0.9);
        assert_eq!(
            url.unsupported_options(),
            ["paper_size", "landscape", "margins", "header_html", "scale"]
        );
        // Defaults: nothing unsupported for HTML, nothing for URL either.
        assert!(Pdf::from_html("x").unsupported_options().is_empty());
        assert!(Pdf::from_url("https://example.com")
            .unsupported_options()
            .is_empty());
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
    fn page_ranges_validate() {
        assert!(validate_page_ranges("1-3, 5").is_ok());
        assert!(validate_page_ranges("2").is_ok());
        assert!(validate_page_ranges("1 - 3 , 5").is_ok());
        for bad in ["", "0", "3-1", "1-2-3", "a", "1,", "-3", "1 - "] {
            assert!(validate_page_ranges(bad).is_err(), "{bad:?} passed");
        }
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
    fn validation_runs_before_spawning() {
        // A bad scale must fail even when no Chrome exists: validation
        // happens before any process is started.
        let pdf = Pdf::from_html("x").scale(f32::NAN);
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidScale(_))));
        let pdf = Pdf::from_html("x").scale(3.0);
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidScale(_))));
        let pdf = Pdf::from_html("x").margins(Margins::all(-1.0));
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidMargins(_))));
        let pdf = Pdf::from_html("x").paper_size("A6x");
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidPaperSize(_))));
        let pdf = Pdf::from_html("x").custom_paper_size(0.0, 10.0, Unit::Millimeter);
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidPaperSize(_))));
        let pdf = Pdf::from_html("x").page_ranges("3-1");
        assert!(matches!(
            pdf.validate(),
            Err(PdfError::InvalidPageRanges(_))
        ));
        let pdf = Pdf::from_html("x").name("../escape.pdf");
        assert!(matches!(pdf.validate(), Err(PdfError::InvalidName(_))));
    }

    #[tokio::test]
    async fn html_source_gets_print_css_injected() {
        let pdf = Pdf::from_html("<html><head></head><body><p>Hi</p></body></html>")
            .paper_size("Letter")
            .landscape(true)
            .margins(Margins::all(10.0))
            .header_html("<b>Head</b>");
        let resolved = pdf.resolve_source().await.unwrap();
        let ResolvedSource::Html(html) = resolved else {
            panic!("expected HTML source");
        };
        assert!(html.contains("@page { size: Letter landscape; margin: 10mm 10mm 10mm 10mm; }"));
        assert!(html.contains("position: fixed; top: 0;"));
    }
}
