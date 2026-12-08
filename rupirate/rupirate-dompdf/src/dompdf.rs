//! The `Dompdf` service: HTML in, PDF bytes out.
//!
//! Rendering uses [printpdf](https://crates.io/crates/printpdf)'s HTML
//! engine (kuchiki + fontconfig), so PDFs render with no browser and no
//! Chrome — the difference from Spatie's PDF package, which drives
//! headless Chrome.
//!
//! `Dompdf` is a stateless factory (the provider registers one). Each
//! `load_html` / `load_view` / `load_file` call returns a fresh
//! [`Document`], so two requests never share a document's state:
//!
//! ```ignore
//! let pdf = app.resolve::<Dompdf>().await;
//! let mut document = pdf.load_html("<h1>Invoice</h1><p>Thank you.</p>");
//! let bytes = document.render()?;
//! ```
//!
//! Remote resources are never fetched: the renderer has no HTTP client,
//! so an `<img src="https://...">` is skipped silently. Images come
//! from the HTML itself (base64 data URIs) or from bytes the application
//! registers with [`Document::add_image`]. That matches upstream dompdf
//! 3.x, where remote access is disabled by default.

use std::collections::BTreeMap;
use std::path::Path;

use laravel::http::Response;
use printpdf::{
    Base64OrRaw, CustomPdfConformance, GeneratePdfOptions, PdfConformance,
    PdfDocument as PrintPdfDocument, PdfSaveOptions,
};
use serde::Serialize;

use crate::config::DompdfConfig;
use crate::paper::{Orientation, PaperSize};

/// The PDF factory, registered as a singleton by the provider.
pub struct Dompdf {
    config: DompdfConfig,
}

impl Dompdf {
    pub fn new(config: DompdfConfig) -> Self {
        Self { config }
    }

    /// The package's configuration.
    pub fn config(&self) -> &DompdfConfig {
        &self.config
    }

    /// Load HTML into a fresh document.
    pub fn load_html(&self, html: impl Into<String>) -> Document {
        Document::new(self.config.clone(), html.into())
    }

    /// Load an HTML file from disk into a fresh document. Returns an
    /// error when the file cannot be read. Only load files the
    /// application trusts: the file's contents end up in the PDF.
    pub fn load_file(&self, path: impl AsRef<Path>) -> laravel::Result<Document> {
        let html = std::fs::read_to_string(path)?;
        Ok(Document::new(self.config.clone(), html))
    }

    /// Render a MiniJinja view with `data` and load the resulting HTML
    /// into a fresh document. Needs an application context (a handler, a
    /// command, or a test), because views resolve through the container.
    pub fn load_view<T: Serialize>(&self, name: &str, data: T) -> laravel::Result<Document> {
        let html = laravel::view(name, data).render()?.into_string();
        Ok(Document::new(self.config.clone(), html))
    }
}

/// Metadata written into the PDF's info dictionary. Every field is
/// optional; fields left unset keep whatever the renderer already set
/// (the HTML `<title>` becomes the document title when no title is set
/// here).
#[derive(Clone, Debug, Default)]
pub struct DocumentMetadata {
    /// The document title.
    pub title: Option<String>,
    /// The document author.
    pub author: Option<String>,
    /// The document subject.
    pub subject: Option<String>,
    /// Keywords for the document.
    pub keywords: Vec<String>,
    /// The application that created the document.
    pub creator: Option<String>,
}

impl DocumentMetadata {
    /// Start building metadata.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the document title.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the document author.
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    /// Set the document subject.
    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// Set the document keywords.
    pub fn keywords(mut self, keywords: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Set the creating application.
    pub fn creator(mut self, creator: impl Into<String>) -> Self {
        self.creator = Some(creator.into());
        self
    }
}

/// One PDF document being built, in the spirit of barryvdh/laravel-dompdf.
pub struct Document {
    html: String,
    paper: PaperSize,
    orientation: Orientation,
    font_embedding: bool,
    default_font: String,
    max_html_bytes: usize,
    warnings_enabled: bool,
    pdf_a: bool,
    metadata: DocumentMetadata,
    images: BTreeMap<String, Vec<u8>>,
    fonts: BTreeMap<String, Vec<u8>>,
    warnings: Vec<String>,
}

impl Document {
    fn new(config: DompdfConfig, html: String) -> Self {
        let paper = PaperSize::from_name(&config.paper).unwrap_or(PaperSize::A4);
        let orientation = Orientation::from_name(&config.orientation);
        let font_embedding = config.font_embedding;
        let default_font = config.default_font.clone();
        let max_html_bytes = config.max_html_bytes;
        Self {
            html,
            paper,
            orientation,
            font_embedding,
            default_font,
            max_html_bytes,
            warnings_enabled: true,
            pdf_a: false,
            metadata: DocumentMetadata::default(),
            images: BTreeMap::new(),
            fonts: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }

    /// Replace the document's HTML.
    pub fn load_html(&mut self, html: impl Into<String>) -> &mut Self {
        self.html = html.into();
        self
    }

    /// Replace the document's HTML with the contents of a file on disk.
    /// Returns an error when the file cannot be read. Only load files
    /// the application trusts: the file's contents end up in the PDF.
    pub fn load_file(&mut self, path: impl AsRef<Path>) -> laravel::Result<&mut Self> {
        self.html = std::fs::read_to_string(path)?;
        Ok(self)
    }

    /// Set the paper size and orientation for the next render.
    pub fn set_paper(&mut self, paper: PaperSize, orientation: Orientation) -> &mut Self {
        self.paper = paper;
        self.orientation = orientation;
        self
    }

    /// Set the paper size and orientation by name (`a4`, `landscape`, ...).
    /// Unknown names keep the current values.
    pub fn set_paper_by_name(&mut self, paper: &str, orientation: &str) -> &mut Self {
        if let Some(paper) = PaperSize::from_name(paper) {
            self.paper = paper;
        }
        self.orientation = Orientation::from_name(orientation);
        self
    }

    /// Whether to embed fonts in the PDF.
    pub fn set_font_embedding(&mut self, embed: bool) -> &mut Self {
        self.font_embedding = embed;
        self
    }

    /// Override the default font family for this document only. The name
    /// is sanitized before it is injected as CSS (see
    /// [`Self::render`]), so quotes and style-breaking characters are
    /// dropped rather than interpreted.
    pub fn set_default_font(&mut self, font: impl Into<String>) -> &mut Self {
        self.default_font = font.into();
        self
    }

    /// Whether `warnings()` keeps the renderer's warnings. Off matches
    /// upstream `setWarnings(false)`: warnings are dropped instead of
    /// stored. On by default.
    pub fn set_warnings(&mut self, enabled: bool) -> &mut Self {
        self.warnings_enabled = enabled;
        self
    }

    /// Set the largest HTML input `render` accepts for this document, in
    /// bytes. `0` disables the limit. Defaults to the configured
    /// `DOMPDF_MAX_HTML_BYTES`.
    pub fn set_max_html_bytes(&mut self, max: usize) -> &mut Self {
        self.max_html_bytes = max;
        self
    }

    /// Set the PDF metadata (title, author, subject, keywords, creator).
    /// Unset fields keep whatever the renderer already set.
    pub fn set_metadata(&mut self, metadata: DocumentMetadata) -> &mut Self {
        self.metadata = metadata;
        self
    }

    /// Mark the PDF as PDF/A-3. The file carries an ICC output intent and
    /// XMP metadata with the `PDF/A-3:2012` identifier. This is a marking,
    /// not a validated claim: no conformance checker has been run against
    /// the output, so verify with a validator before promising archival
    /// compliance to anyone.
    pub fn set_pdf_a(&mut self, enabled: bool) -> &mut Self {
        self.pdf_a = enabled;
        self
    }

    /// Register image bytes under the `src` the HTML uses for them, for
    /// example `document.add_image("logo.png", png_bytes)` with
    /// `<img src="logo.png">` in the HTML. Registered images win over
    /// data URIs with the same `src`. Supported formats are PNG, JPEG,
    /// GIF, WebP, and BMP. Remote `http(s)` images are never fetched;
    /// register their bytes here instead.
    pub fn add_image(&mut self, src: impl Into<String>, bytes: Vec<u8>) -> &mut Self {
        self.images.insert(src.into(), bytes);
        self
    }

    /// Register a font (TTF or OTF bytes) under a family name the HTML
    /// can use, for example `document.add_font("Invoice", ttf_bytes)`
    /// with `font-family: Invoice` in the CSS. The family name is matched
    /// exactly as written.
    pub fn add_font(&mut self, family: impl Into<String>, bytes: Vec<u8>) -> &mut Self {
        self.fonts.insert(family.into(), bytes);
        self
    }

    /// Render the loaded HTML to PDF bytes. Returns an error when
    /// printpdf cannot render the HTML, or when the HTML is larger than
    /// the configured maximum.
    pub fn render(&mut self) -> laravel::Result<Vec<u8>> {
        if self.max_html_bytes > 0 && self.html.len() > self.max_html_bytes {
            return Err(laravel::Error::msg(format!(
                "HTML input of {} bytes exceeds the maximum of {} bytes",
                self.html.len(),
                self.max_html_bytes
            )));
        }
        let html = self.apply_default_font(&self.html.clone());
        let (paper_w, paper_h) = self.paper.dimensions_mm();
        let (width, height) = self.orientation.apply(paper_w, paper_h);
        let options = GeneratePdfOptions {
            font_embedding: Some(self.font_embedding),
            page_width: Some(width),
            page_height: Some(height),
            ..Default::default()
        };

        let images = self.image_map();
        let fonts: BTreeMap<String, Base64OrRaw> = self
            .fonts
            .iter()
            .map(|(name, bytes)| (name.clone(), Base64OrRaw::Raw(bytes.clone())))
            .collect();

        let mut print_warnings = Vec::new();
        let mut document =
            PrintPdfDocument::from_html(&html, &images, &fonts, &options, &mut print_warnings)
                .map_err(laravel::Error::msg)?;
        self.apply_metadata(&mut document);
        if self.pdf_a {
            document.metadata.info.conformance = PdfConformance::Custom(CustomPdfConformance {
                identifier: "PDF/A-3:2012".to_string(),
                requires_xmp_metadata: true,
                requires_icc_profile: true,
                allows_default_fonts: false,
                allows_embedded_javascript: false,
                allows_3d_content: false,
                allows_video_content: false,
                allows_audio_content: false,
                allows_jpeg_content: true,
                allows_pdf_layers: false,
            });
        }

        let warnings: Vec<String> = print_warnings
            .iter()
            .map(|warning| format!("{warning:?}"))
            .collect();
        let mut save_warnings = Vec::new();
        let bytes = document.save(&PdfSaveOptions::default(), &mut save_warnings);
        self.warnings = if self.warnings_enabled {
            warnings
                .into_iter()
                .chain(save_warnings.iter().map(|warning| format!("{warning:?}")))
                .collect()
        } else {
            Vec::new()
        };
        Ok(bytes)
    }

    /// Render the loaded HTML to PDF bytes. This is the upstream
    /// `output()` name for the same operation as [`Self::render`].
    pub fn output(&mut self) -> laravel::Result<Vec<u8>> {
        self.render()
    }

    /// Render and write the PDF to `path`, creating parent directories.
    pub fn save(&mut self, path: impl AsRef<Path>) -> laravel::Result<()> {
        let bytes = self.render()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(path, bytes)?;
        Ok(())
    }

    /// Render and respond with the PDF as a download (`Content-Disposition:
    /// attachment`). The filename is sanitized: quotes, carriage returns,
    /// line feeds, and control characters are dropped, so a hostile
    /// filename cannot break out of the header value.
    pub fn download(&mut self, filename: &str) -> laravel::Result<Response> {
        let bytes = self.render()?;
        let filename = sanitize_filename(filename);
        Ok(Response::new(bytes)
            .with_header("content-type", "application/pdf")
            .with_header(
                "content-disposition",
                format!("attachment; filename=\"{filename}\""),
            ))
    }

    /// Render and respond with the PDF inline, for the browser's PDF viewer.
    /// The filename is sanitized the same way as in [`Self::download`].
    pub fn stream(&mut self, filename: &str) -> laravel::Result<Response> {
        let bytes = self.render()?;
        let filename = sanitize_filename(filename);
        Ok(Response::new(bytes)
            .with_header("content-type", "application/pdf")
            .with_header(
                "content-disposition",
                format!("inline; filename=\"{filename}\""),
            ))
    }

    /// Warnings printpdf reported for the last render (image decoding
    /// notes, ...). Empty when nothing was rendered yet, or when
    /// warnings were disabled with [`Self::set_warnings`]. A skipped
    /// remote image produces no warning, because the renderer never
    /// attempts the fetch.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Apply the configured default font as a `body` font-family rule.
    /// The rule is inserted before any author styles, so an author's own
    /// `body` font-family wins; without a configured font the HTML is
    /// returned unchanged. The font name is sanitized first: quotes,
    /// semicolons, braces, angle brackets, backslashes, and control
    /// characters are dropped, so a hostile font name cannot break out of
    /// the injected `<style>` element.
    fn apply_default_font(&self, html: &str) -> String {
        let font: String = self
            .default_font
            .trim()
            .chars()
            .filter(|c| {
                !matches!(
                    c,
                    '\'' | '"' | ';' | '{' | '}' | '<' | '>' | '\\' | '\0'..='\u{1f}' | '\u{7f}'
                )
            })
            .collect();
        if font.is_empty() {
            return html.to_owned();
        }
        let style = format!("<style>body {{ font-family: '{font}'; }}</style>");
        match html.find("<head>") {
            Some(index) => {
                let at = index + "<head>".len();
                let mut out = String::with_capacity(html.len() + style.len());
                out.push_str(&html[..at]);
                out.push_str(&style);
                out.push_str(&html[at..]);
                out
            }
            None => format!("{style}{html}"),
        }
    }

    /// Copy the document metadata into the rendered PDF's info
    /// dictionary, overriding what the renderer set from the HTML.
    fn apply_metadata(&self, document: &mut PrintPdfDocument) {
        let info = &mut document.metadata.info;
        if let Some(title) = &self.metadata.title {
            info.document_title = title.clone();
        }
        if let Some(author) = &self.metadata.author {
            info.author = author.clone();
        }
        if let Some(subject) = &self.metadata.subject {
            info.subject = subject.clone();
        }
        if !self.metadata.keywords.is_empty() {
            info.keywords = self.metadata.keywords.clone();
        }
        if let Some(creator) = &self.metadata.creator {
            info.creator = creator.clone();
        }
    }

    /// Build the image map printpdf renders from: base64 data-URI images
    /// found in the HTML, keyed by their exact `src`, plus the images
    /// registered with [`Self::add_image`], which win on a clash. Remote
    /// `http(s)` sources are never added, so they can never be fetched.
    fn image_map(&self) -> BTreeMap<String, Base64OrRaw> {
        let mut images: BTreeMap<String, Base64OrRaw> = BTreeMap::new();
        for src in extract_data_uri_sources(&self.html) {
            images.insert(src.clone(), Base64OrRaw::B64(src));
        }
        for (src, bytes) in &self.images {
            images.insert(src.clone(), Base64OrRaw::Raw(bytes.clone()));
        }
        images
    }
}

/// Drop every character that can break out of a quoted
/// `Content-Disposition` filename: the closing quote, CR/LF, and control
/// characters. Anything else, including non-ASCII, is kept. An empty
/// result falls back to `document.pdf`.
fn sanitize_filename(filename: &str) -> String {
    let cleaned: String = filename
        .chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n' | '\0'..='\u{1f}' | '\u{7f}'))
        .collect();
    if cleaned.is_empty() {
        "document.pdf".to_string()
    } else {
        cleaned
    }
}

/// Find base64 data-URI image sources in the HTML, so they can be handed
/// to the renderer keyed by their exact `src` value. Only `data:image/`
/// URIs with a `;base64,` marker are collected; anything else (remote
/// URLs, plain filenames) is left for the caller to register.
///
/// The scan works on bytes, never slicing the string at a non-boundary,
/// so non-ASCII text anywhere in the HTML cannot panic the render.
fn extract_data_uri_sources(html: &str) -> Vec<String> {
    let bytes = html.as_bytes();
    let mut sources = Vec::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        if !bytes[i..i + 3].eq_ignore_ascii_case(b"src") {
            i += 1;
            continue;
        }
        // `src` must start an attribute, not continue one (`data-src`,
        // `srcset`): the previous byte cannot be a name character.
        if i > 0
            && (bytes[i - 1].is_ascii_alphanumeric()
                || bytes[i - 1] == b'-'
                || bytes[i - 1] == b'_')
        {
            i += 1;
            continue;
        }
        let mut j = i + 3;
        while j < bytes.len() && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'=' {
            i += 1;
            continue;
        }
        j += 1;
        while j < bytes.len() && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || (bytes[j] != b'"' && bytes[j] != b'\'') {
            i += 1;
            continue;
        }
        let quote = bytes[j];
        let start = j + 1;
        let mut end = start;
        while end < bytes.len() && bytes[end] != quote {
            end += 1;
        }
        if end >= bytes.len() {
            break;
        }
        // `start` and `end` sit on ASCII quote bytes, so they are char
        // boundaries and this slice cannot panic.
        let src = &html[start..end];
        if src.len() > "data:image/".len()
            && src[..11].eq_ignore_ascii_case("data:image/")
            && src.contains(";base64,")
        {
            sources.push(src.to_string());
        }
        i = end + 1;
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> DompdfConfig {
        DompdfConfig {
            paper: "a4".to_owned(),
            orientation: "portrait".to_owned(),
            default_font: String::new(),
            font_embedding: true,
            max_html_bytes: 10_000_000,
        }
    }

    #[test]
    fn default_font_is_injected_after_head() {
        let mut cfg = config();
        cfg.default_font = "Noto Sans".to_owned();
        let document = Document::new(
            cfg,
            "<html><head><title>t</title></head><body>Hi</body></html>".to_owned(),
        );
        let out = document.apply_default_font(&document.html);
        assert!(out.contains("<head><style>body { font-family: 'Noto Sans'; }</style>"));
    }

    #[test]
    fn default_font_is_prepended_without_head() {
        let mut cfg = config();
        cfg.default_font = "Noto Sans".to_owned();
        let document = Document::new(cfg, "<p>Hi</p>".to_owned());
        let out = document.apply_default_font(&document.html);
        assert!(out.starts_with("<style>body { font-family: 'Noto Sans'; }</style>"));
    }

    #[test]
    fn empty_default_font_leaves_html_alone() {
        let document = Document::new(config(), "<p>Hi</p>".to_owned());
        assert_eq!(document.apply_default_font(&document.html), "<p>Hi</p>");
    }

    #[test]
    fn hostile_default_font_cannot_break_out_of_style() {
        let mut cfg = config();
        cfg.default_font = "x'; }</style><script>alert(1)</script>".to_owned();
        let document = Document::new(cfg, "<p>Hi</p>".to_owned());
        let out = document.apply_default_font(&document.html);
        assert_eq!(
            out.matches("</style>").count(),
            1,
            "only the injected style closes"
        );
        assert!(!out.contains("<script>"), "no script tag survives: {out}");
        assert_eq!(
            out.matches('\'').count(),
            2,
            "only the wrapping quotes remain"
        );
    }

    #[test]
    fn hostile_filename_is_sanitized() {
        assert_eq!(sanitize_filename("in\"voice\r\n.pdf"), "invoice.pdf");
        assert_eq!(sanitize_filename("a/b\\c.pdf"), "a/b\\c.pdf");
        assert_eq!(sanitize_filename("\""), "document.pdf");
        assert_eq!(sanitize_filename(""), "document.pdf");
        assert_eq!(sanitize_filename("caf\u{e9}.pdf"), "caf\u{e9}.pdf");
    }

    #[test]
    fn data_uri_sources_are_extracted() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p><img src=\"{png}\"><img src='data:image/jpeg;base64,BBBB'><img src=\"logo.png\"><img src=\"http://example.invalid/x.png\"></p>");
        let sources = extract_data_uri_sources(&html);
        assert_eq!(
            sources,
            vec![png.to_string(), "data:image/jpeg;base64,BBBB".to_string()]
        );
    }

    #[test]
    fn data_uri_extraction_ignores_non_image_data() {
        let html =
            "<p><img src=\"data:text/html;base64,AAAA\"><img src=\"data:image/png,AAAA\"></p>";
        assert!(extract_data_uri_sources(html).is_empty());
    }

    #[test]
    fn data_uri_extraction_survives_non_ascii_html() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p>café ☃ ünïcode</p><img src=\"{png}\">");
        assert_eq!(extract_data_uri_sources(&html), vec![png.to_string()]);
    }

    #[test]
    fn data_uri_extraction_matches_uppercase_src() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p><img SRC = '{png}'></p>");
        assert_eq!(extract_data_uri_sources(&html), vec![png.to_string()]);
    }

    #[test]
    fn data_uri_extraction_ignores_data_src_and_srcset() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p><img data-src=\"{png}\" srcset=\"{png}\"></p>");
        assert!(extract_data_uri_sources(&html).is_empty());
    }
}
