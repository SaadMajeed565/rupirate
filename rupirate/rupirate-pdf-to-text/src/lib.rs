//! Extract plain text from PDF files.
//!
//! One small job, done well: extract the text layer of a PDF. The
//! crate parses the PDF itself with lopdf, so there is no external
//! binary to install, no shell, and no way for a file name or an
//! option to become a command injection.
//!
//! [`Pdf::from_path`] loads a PDF and [`Pdf::text`] returns the text of
//! every page, in page order, using lopdf's content-stream text
//! extraction. [`Pdf::text_layout`] does the same but re-assembles lines
//! from the text positions, so tables and multi-column pages keep their
//! shape. [`Pdf::words`] returns every word with an approximate bounding
//! box, for search indexing and highlighting.
//!
//! Encrypted PDFs and PDFs whose text is stored as images (scanned pages)
//! cannot be read: an encrypted PDF without a password returns
//! [`PdfToTextError::Encrypted`], never an empty string, and a scanned
//! page contributes no text.
//!
//! ```rust
//! use rupirate_pdf_to_text::Pdf;
//!
//! // let pdf = Pdf::from_path("document.pdf").unwrap();
//! // println!("{}", pdf.text().unwrap());
//! ```

mod layout;

use std::collections::HashSet;
use std::path::Path;

use lopdf::{Dictionary, Object};
use thiserror::Error;

/// Errors that can occur while reading a PDF.
#[derive(Debug, Error)]
pub enum PdfToTextError {
    /// The file could not be read.
    #[error("could not read PDF {path}: {source}")]
    Unreadable {
        /// The PDF path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not a valid PDF, or lopdf could not parse it.
    #[error("could not parse PDF: {0}")]
    InvalidPdf(#[from] lopdf::Error),
    /// The PDF is encrypted and no password was given. Load it with
    /// [`Pdf::from_path_with_password`] or [`Pdf::from_bytes_with_password`].
    #[error("PDF is encrypted; provide the password with from_path_with_password or from_bytes_with_password")]
    Encrypted,
    /// The password given for an encrypted PDF is wrong.
    #[error("wrong password for encrypted PDF")]
    WrongPassword,
    /// The PDF is larger than the limit passed to a `*_limited` loader.
    #[error("PDF is {size} bytes, over the {limit} byte limit")]
    TooLarge {
        /// The size that was found, in bytes.
        size: u64,
        /// The limit that was passed, in bytes.
        limit: u64,
    },
    /// The document or its extracted text passes a `ReadLimits` cap.
    #[error("{kind} is {found}, over the {limit} limit")]
    LimitExceeded {
        /// What was counted: `"pages"`, `"text bytes"`, or `"words"`.
        kind: &'static str,
        /// The count that was found.
        found: usize,
        /// The limit that was passed.
        limit: usize,
    },
}

/// Limits for PDFs from untrusted sources. Every field is off
/// (`None`) by default in `ReadLimits::new()`; use
/// `ReadLimits::untrusted()` for a bounded starting point, then tune.
///
/// The byte limit is checked before parsing. The page limit is
/// checked right after loading. Text and word limits are checked on
/// extraction, so they bound what your code receives; the parser's
/// own decompression is bounded by the byte limit and lopdf itself,
/// so always set `max_bytes` for untrusted files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadLimits {
    /// Refuse inputs larger than this many bytes.
    pub max_bytes: Option<u64>,
    /// Refuse documents with more pages than this.
    pub max_pages: Option<usize>,
    /// Refuse extractions producing more text than this many bytes.
    pub max_text_bytes: Option<usize>,
    /// Refuse word extractions producing more words than this.
    pub max_words: Option<usize>,
}

impl ReadLimits {
    /// No limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// Bounded defaults for untrusted uploads: 32 MiB input, 1,000
    /// pages, 16 MiB of extracted text, 1,000,000 words.
    pub fn untrusted() -> Self {
        Self {
            max_bytes: Some(32 * 1024 * 1024),
            max_pages: Some(1_000),
            max_text_bytes: Some(16 * 1024 * 1024),
            max_words: Some(1_000_000),
        }
    }

    /// Set the input byte limit.
    pub fn with_max_bytes(mut self, max: u64) -> Self {
        self.max_bytes = Some(max);
        self
    }

    /// Set the page limit.
    pub fn with_max_pages(mut self, max: usize) -> Self {
        self.max_pages = Some(max);
        self
    }

    /// Set the extracted-text byte limit.
    pub fn with_max_text_bytes(mut self, max: usize) -> Self {
        self.max_text_bytes = Some(max);
        self
    }

    /// Set the word limit.
    pub fn with_max_words(mut self, max: usize) -> Self {
        self.max_words = Some(max);
        self
    }

    fn check_text(&self, text: &str) -> Result<(), PdfToTextError> {
        if let Some(max) = self.max_text_bytes {
            if text.len() > max {
                return Err(PdfToTextError::LimitExceeded {
                    kind: "text bytes",
                    found: text.len(),
                    limit: max,
                });
            }
        }
        Ok(())
    }
}

/// Map a lopdf error to this crate's error type. A wrong password and an
/// encrypted document that needs one become their own variants so callers
/// can tell them apart from a corrupt file.
pub(crate) fn map_error(err: lopdf::Error) -> PdfToTextError {
    match err {
        lopdf::Error::InvalidPassword => PdfToTextError::WrongPassword,
        // lopdf reports a password-less metadata load of an encrypted PDF
        // as Unimplemented with this message. The message is matched
        // deliberately and is pinned by a test; other Unimplemented errors
        // (unsupported filters, inline images) stay InvalidPdf.
        lopdf::Error::Unimplemented(message) if message.contains("PDF is encrypted") => {
            PdfToTextError::Encrypted
        }
        other => PdfToTextError::InvalidPdf(other),
    }
}

/// Document metadata from the PDF's Info dictionary, plus the page count
/// and the PDF version. All Info fields are optional: a PDF that carries
/// no Info dictionary yields `None` for every field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    /// Document title from the Info dictionary.
    pub title: Option<String>,
    /// Document author from the Info dictionary.
    pub author: Option<String>,
    /// Document subject from the Info dictionary.
    pub subject: Option<String>,
    /// Document keywords from the Info dictionary.
    pub keywords: Option<String>,
    /// Application that created the document.
    pub creator: Option<String>,
    /// Application that produced the document.
    pub producer: Option<String>,
    /// Document creation date, in PDF date format
    /// (`D:YYYYMMDDHHmmSSOHH'mm'`), when present.
    pub creation_date: Option<String>,
    /// Document modification date, in PDF date format, when present.
    pub modification_date: Option<String>,
    /// Number of pages in the document.
    pub page_count: u32,
    /// PDF version string, for example `"1.4"`.
    pub version: String,
}

/// A version string is a few characters (`1.4`); cap a hostile
/// header's version like every other metadata field.
fn cap_version(version: String) -> String {
    version.chars().take(32).collect()
}

fn cap_metadata_field(value: Option<String>) -> Option<String> {
    value.map(|mut v| {
        if v.len() > 8192 {
            let mut cut = 8192;
            while !v.is_char_boundary(cut) {
                cut -= 1;
            }
            v.truncate(cut);
        }
        v
    })
}

impl From<lopdf::PdfMetadata> for Metadata {
    fn from(meta: lopdf::PdfMetadata) -> Self {
        Self {
            title: cap_metadata_field(meta.title),
            author: cap_metadata_field(meta.author),
            subject: cap_metadata_field(meta.subject),
            keywords: cap_metadata_field(meta.keywords),
            creator: cap_metadata_field(meta.creator),
            producer: cap_metadata_field(meta.producer),
            creation_date: cap_metadata_field(meta.creation_date),
            modification_date: cap_metadata_field(meta.modification_date),
            page_count: meta.page_count,
            version: cap_version(meta.version),
        }
    }
}

/// One word of extracted text with an approximate bounding box, in PDF
/// points with the origin at the bottom-left of the page. The box is
/// derived from the text baseline and the font size, not from glyph
/// outlines, so it is an estimate: good enough to highlight a hit, not
/// exact enough to crop a glyph.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// The 1-based page the word is on.
    pub page: u32,
    /// The word itself.
    pub text: String,
    /// Left edge of the box.
    pub x0: f32,
    /// Bottom edge of the box.
    pub y0: f32,
    /// Right edge of the box.
    pub x1: f32,
    /// Top edge of the box.
    pub y1: f32,
}

/// A loaded PDF document.
pub struct Pdf {
    document: lopdf::Document,
    limits: ReadLimits,
}

impl std::fmt::Debug for Pdf {
    /// Page count and version only: never the document content.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pdf")
            .field("page_count", &self.page_count())
            .field("version", &self.document.version)
            .finish_non_exhaustive()
    }
}

impl Pdf {
    /// Load a PDF from a file.
    ///
    /// An encrypted PDF returns [`PdfToTextError::Encrypted`]; lopdf loads
    /// such a file without complaining and yields zero pages, so this
    /// crate refuses it here rather than handing back an empty document.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, PdfToTextError> {
        let path = path.as_ref();
        let document = lopdf::Document::load(path).map_err(|e| match e {
            lopdf::Error::IO(io_err) => PdfToTextError::Unreadable {
                path: path.display().to_string(),
                source: io_err,
            },
            other => map_error(other),
        })?;
        Self::from_document(document)
    }

    /// Load a PDF from a file, with the password for an encrypted PDF.
    /// The password is ignored when the PDF is not encrypted. A wrong
    /// password returns [`PdfToTextError::WrongPassword`].
    pub fn from_path_with_password(
        path: impl AsRef<Path>,
        password: &str,
    ) -> Result<Self, PdfToTextError> {
        let path = path.as_ref();
        let document =
            lopdf::Document::load_with_options(path, lopdf::LoadOptions::with_password(password))
                .map_err(|e| match e {
                lopdf::Error::IO(io_err) => PdfToTextError::Unreadable {
                    path: path.display().to_string(),
                    source: io_err,
                },
                other => map_error(other),
            })?;
        Self::from_document(document)
    }

    /// Load a PDF from a file, refusing files larger than `max_bytes`.
    /// The size is checked from the file metadata before parsing, so a
    /// huge untrusted file never reaches the parser. A file that cannot
    /// be statted is loaded normally, and its read error is reported as
    /// [`PdfToTextError::Unreadable`].
    pub fn from_path_limited(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> Result<Self, PdfToTextError> {
        // Read through the capped reader: a stat-then-load check
        // races a file that grows or is swapped after the stat.
        Self::from_path_with_limits(path, ReadLimits::new().with_max_bytes(max_bytes), None)
    }

    /// Load a PDF from bytes in memory.
    ///
    /// An encrypted PDF returns [`PdfToTextError::Encrypted`]; see
    /// [`Pdf::from_path`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PdfToTextError> {
        let document = lopdf::Document::load_mem(bytes).map_err(map_error)?;
        Self::from_document(document)
    }

    /// Load a PDF from bytes in memory, with the password for an encrypted
    /// PDF. The password is ignored when the PDF is not encrypted. A wrong
    /// password returns [`PdfToTextError::WrongPassword`].
    pub fn from_bytes_with_password(bytes: &[u8], password: &str) -> Result<Self, PdfToTextError> {
        let document = lopdf::Document::load_mem_with_options(
            bytes,
            lopdf::LoadOptions::with_password(password),
        )
        .map_err(map_error)?;
        Self::from_document(document)
    }

    /// Load a PDF from bytes in memory, refusing inputs larger than
    /// `max_bytes`. Use this for bytes from an untrusted source so a huge
    /// upload cannot exhaust memory in the parser.
    pub fn from_bytes_limited(bytes: &[u8], max_bytes: u64) -> Result<Self, PdfToTextError> {
        if bytes.len() as u64 > max_bytes {
            return Err(PdfToTextError::TooLarge {
                size: bytes.len() as u64,
                limit: max_bytes,
            });
        }
        Self::from_bytes(bytes)
    }

    /// Reject a document lopdf loaded while still encrypted, and keep the
    /// rest. lopdf's load returns `Ok` for an encrypted PDF opened without
    /// a password and yields an empty page list; that silent empty result
    /// is worse than an error, so it becomes
    /// [`PdfToTextError::Encrypted`] here.
    fn from_document(document: lopdf::Document) -> Result<Self, PdfToTextError> {
        Self::from_document_with_limits(document, ReadLimits::default())
    }

    fn from_document_with_limits(
        document: lopdf::Document,
        limits: ReadLimits,
    ) -> Result<Self, PdfToTextError> {
        if document.is_encrypted() {
            return Err(PdfToTextError::Encrypted);
        }
        if let Some(max) = limits.max_pages {
            let pages = document.get_pages().len();
            if pages > max {
                return Err(PdfToTextError::LimitExceeded {
                    kind: "pages",
                    found: pages,
                    limit: max,
                });
            }
        }
        Ok(Self { document, limits })
    }

    /// Load a PDF from bytes with explicit limits and an optional
    /// password. The byte limit is checked before parsing.
    pub fn from_bytes_with_limits(
        bytes: &[u8],
        limits: ReadLimits,
        password: Option<&str>,
    ) -> Result<Self, PdfToTextError> {
        if let Some(max) = limits.max_bytes {
            if bytes.len() as u64 > max {
                return Err(PdfToTextError::TooLarge {
                    size: bytes.len() as u64,
                    limit: max,
                });
            }
        }
        let document = match password {
            Some(password) => lopdf::Document::load_mem_with_options(
                bytes,
                lopdf::LoadOptions::with_password(password),
            ),
            None => lopdf::Document::load_mem(bytes),
        }
        .map_err(map_error)?;
        Self::from_document_with_limits(document, limits)
    }

    /// Load a PDF from a file with explicit limits and an optional
    /// password. The file is read through a capped reader when a
    /// byte limit is set, so it cannot grow past the limit between
    /// a size check and the read.
    pub fn from_path_with_limits(
        path: impl AsRef<Path>,
        limits: ReadLimits,
        password: Option<&str>,
    ) -> Result<Self, PdfToTextError> {
        use std::io::Read;
        let path = path.as_ref();
        let mut file = std::fs::File::open(path).map_err(|e| PdfToTextError::Unreadable {
            path: path.display().to_string(),
            source: e,
        })?;
        let mut bytes = Vec::new();
        match limits.max_bytes {
            Some(max) => {
                file.take(max.saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map_err(|e| PdfToTextError::Unreadable {
                        path: path.display().to_string(),
                        source: e,
                    })?;
                if bytes.len() as u64 > max {
                    return Err(PdfToTextError::TooLarge {
                        size: bytes.len() as u64,
                        limit: max,
                    });
                }
            }
            None => {
                file.read_to_end(&mut bytes)
                    .map_err(|e| PdfToTextError::Unreadable {
                        path: path.display().to_string(),
                        source: e,
                    })?;
            }
        }
        Self::from_bytes_with_limits(&bytes, limits, password)
    }

    /// The limits this document was loaded with.
    pub fn limits(&self) -> ReadLimits {
        self.limits
    }

    /// Number of pages in the document.
    pub fn page_count(&self) -> usize {
        self.document.get_pages().len()
    }

    /// The text of every page, joined with newlines, in page order.
    /// Pages with no extractable text contribute nothing.
    pub fn text(&self) -> Result<String, PdfToTextError> {
        let pages: Vec<u32> = self.document.get_pages().keys().copied().collect();
        self.text_of_pages(&pages)
    }

    /// The text of the given pages (1-based page numbers), in the order
    /// given. Unknown page numbers are skipped.
    fn check_page_request(&self, pages: &[u32]) -> Result<(), PdfToTextError> {
        // Duplicate page numbers repeat the extraction work; the
        // request itself is bounded by the page limit.
        if let Some(max) = self.limits.max_pages {
            if pages.len() > max {
                return Err(PdfToTextError::LimitExceeded {
                    kind: "pages",
                    found: pages.len(),
                    limit: max,
                });
            }
        }
        Ok(())
    }

    pub fn text_of_pages(&self, pages: &[u32]) -> Result<String, PdfToTextError> {
        self.check_page_request(pages)?;
        let known: HashSet<u32> = self.document.get_pages().keys().copied().collect();
        // Page by page, checking the cumulative size as we go, so a
        // decompression bomb aborts at the limit instead of after
        // the whole document has been materialized.
        let mut text = String::new();
        for page in pages.iter().copied().filter(|p| known.contains(p)) {
            if let Some(max) = self.limits.max_text_bytes {
                // Check the page's content-stream size before
                // lopdf materializes the page text: a single page
                // must not allocate unbounded text only to fail
                // the limit check afterwards.
                let remaining = max.saturating_sub(text.len());
                if let Some(page_id) = self.document.get_pages().get(&page) {
                    if let Ok(content) = self.document.get_page_content(*page_id) {
                        let content_cap = remaining.saturating_mul(16).max(1_048_576);
                        if content.len() > content_cap {
                            return Err(PdfToTextError::LimitExceeded {
                                kind: "text bytes",
                                found: content.len(),
                                limit: max,
                            });
                        }
                    }
                }
            }
            let page_text = self.document.extract_text(&[page]).map_err(map_error)?;
            text.push_str(&page_text);
            self.limits.check_text(&text)?;
        }
        Ok(text)
    }

    /// The text of a single page (1-based). An unknown page number yields
    /// an empty string.
    pub fn text_of_page(&self, page: u32) -> Result<String, PdfToTextError> {
        self.text_of_pages(&[page])
    }

    /// The text of an inclusive page range (1-based), for example
    /// `text_of_page_range(2, 5)`. Pages outside the document are skipped,
    /// and an empty or reversed range yields an empty string. This is the
    /// `pdftotext -f first -l last` equivalent.
    pub fn text_of_page_range(&self, first: u32, last: u32) -> Result<String, PdfToTextError> {
        if first > last {
            return Ok(String::new());
        }
        let pages: Vec<u32> = self
            .document
            .get_pages()
            .keys()
            .copied()
            .filter(|p| *p >= first && *p <= last)
            .collect();
        self.text_of_pages(&pages)
    }

    /// The text of every page, one entry per page, in page order. Pages
    /// with no extractable text contribute an empty string.
    pub fn text_per_page(&self) -> Result<Vec<String>, PdfToTextError> {
        let pages: Vec<u32> = self.document.get_pages().keys().copied().collect();
        let mut out = Vec::with_capacity(pages.len());
        let mut total = 0usize;
        for page in pages {
            let text = self.text_of_page(page)?;
            total = total.saturating_add(text.len());
            if let Some(max) = self.limits.max_text_bytes {
                if total > max {
                    return Err(PdfToTextError::LimitExceeded {
                        kind: "text bytes",
                        found: total,
                        limit: max,
                    });
                }
            }
            out.push(text);
        }
        Ok(out)
    }

    /// The text of every page with the layout preserved: lines are
    /// re-assembled from the text positions, top to bottom and left to
    /// right, so tables and multi-column pages keep their shape. This is
    /// the `pdftotext -layout` equivalent. See `src/layout.rs` for the
    /// approximations involved.
    pub fn text_layout(&self) -> Result<String, PdfToTextError> {
        let pages: Vec<u32> = self.document.get_pages().keys().copied().collect();
        self.text_layout_of_pages(&pages)
    }

    /// The layout-preserved text of the given pages (1-based page numbers),
    /// in the order given. Unknown page numbers are skipped.
    pub fn text_layout_of_pages(&self, pages: &[u32]) -> Result<String, PdfToTextError> {
        self.check_page_request(pages)?;
        let text = layout::extract_layout(&self.document, pages, self.limits.max_text_bytes)?;
        self.limits.check_text(&text)?;
        Ok(text)
    }

    /// The layout-preserved text of a single page (1-based). An unknown
    /// page number yields an empty string.
    pub fn text_layout_of_page(&self, page: u32) -> Result<String, PdfToTextError> {
        self.text_layout_of_pages(&[page])
    }

    /// The layout-preserved text of an inclusive page range (1-based).
    /// Pages outside the document are skipped, and an empty or reversed
    /// range yields an empty string.
    pub fn text_layout_of_page_range(
        &self,
        first: u32,
        last: u32,
    ) -> Result<String, PdfToTextError> {
        if first > last {
            return Ok(String::new());
        }
        let pages: Vec<u32> = self
            .document
            .get_pages()
            .keys()
            .copied()
            .filter(|p| *p >= first && *p <= last)
            .collect();
        self.text_layout_of_pages(&pages)
    }

    /// Every word in the document, in page order, with an approximate
    /// bounding box. Useful for search indexing and for highlighting hits.
    pub fn words(&self) -> Result<Vec<Word>, PdfToTextError> {
        let pages: Vec<u32> = self.document.get_pages().keys().copied().collect();
        self.words_of_pages(&pages)
    }

    /// Every word on the given pages (1-based page numbers), in the order
    /// given. Unknown page numbers are skipped.
    pub fn words_of_pages(&self, pages: &[u32]) -> Result<Vec<Word>, PdfToTextError> {
        self.check_page_request(pages)?;
        let words = layout::extract_words(&self.document, pages, self.limits.max_words)?;
        if let Some(max) = self.limits.max_words {
            if words.len() > max {
                return Err(PdfToTextError::LimitExceeded {
                    kind: "words",
                    found: words.len(),
                    limit: max,
                });
            }
        }
        Ok(words)
    }

    /// Every word on a single page (1-based). An unknown page number
    /// yields an empty list.
    pub fn words_of_page(&self, page: u32) -> Result<Vec<Word>, PdfToTextError> {
        self.words_of_pages(&[page])
    }

    /// The metadata of this loaded document, read from its Info
    /// dictionary. This re-reads nothing: it uses the document already in
    /// memory.
    pub fn metadata(&self) -> Metadata {
        let mut meta = Metadata {
            page_count: self.page_count() as u32,
            version: cap_version(self.document.version.clone()),
            ..Default::default()
        };
        if let Some(info) = self.info_dict() {
            let fields: [(&[u8], &mut Option<String>); 8] = [
                (b"Title", &mut meta.title),
                (b"Author", &mut meta.author),
                (b"Subject", &mut meta.subject),
                (b"Keywords", &mut meta.keywords),
                (b"Creator", &mut meta.creator),
                (b"Producer", &mut meta.producer),
                (b"CreationDate", &mut meta.creation_date),
                (b"ModDate", &mut meta.modification_date),
            ];
            for (key, field) in fields {
                if let Ok(value) = info.get(key).and_then(|obj| self.decode_info_string(obj)) {
                    *field = cap_metadata_field(Some(value));
                }
            }
        }
        meta
    }

    /// Read the metadata of a PDF file without loading the whole document.
    /// This is the fast path when only the title, author, and page count
    /// are needed for a large PDF.
    pub fn metadata_from_path(path: impl AsRef<Path>) -> Result<Metadata, PdfToTextError> {
        let path = path.as_ref();
        let meta = lopdf::Document::load_metadata(path).map_err(|e| match e {
            lopdf::Error::IO(io_err) => PdfToTextError::Unreadable {
                path: path.display().to_string(),
                source: io_err,
            },
            other => map_error(other),
        })?;
        Ok(Metadata::from(meta))
    }

    /// Read the metadata of a PDF file without loading the whole document,
    /// with the password for an encrypted PDF. A wrong password returns
    /// [`PdfToTextError::WrongPassword`].
    pub fn metadata_from_path_with_password(
        path: impl AsRef<Path>,
        password: &str,
    ) -> Result<Metadata, PdfToTextError> {
        let path = path.as_ref();
        let meta =
            lopdf::Document::load_metadata_with_password(path, password).map_err(|e| match e {
                lopdf::Error::IO(io_err) => PdfToTextError::Unreadable {
                    path: path.display().to_string(),
                    source: io_err,
                },
                other => map_error(other),
            })?;
        Ok(Metadata::from(meta))
    }

    /// Read the metadata of a PDF in memory without loading the whole
    /// document.
    pub fn metadata_from_bytes(bytes: &[u8]) -> Result<Metadata, PdfToTextError> {
        let meta =
            lopdf::Document::load_metadata_from(std::io::Cursor::new(bytes)).map_err(map_error)?;
        Ok(Metadata::from(meta))
    }

    /// Read the metadata of a PDF in memory without loading the whole
    /// document, with the password for an encrypted PDF. A wrong password
    /// returns [`PdfToTextError::WrongPassword`].
    pub fn metadata_from_bytes_with_password(
        bytes: &[u8],
        password: &str,
    ) -> Result<Metadata, PdfToTextError> {
        let meta = lopdf::Document::load_metadata_from_with_password(
            std::io::Cursor::new(bytes),
            password,
        )
        .map_err(map_error)?;
        Ok(Metadata::from(meta))
    }

    /// Read the metadata of a PDF file, refusing files larger than
    /// `max_bytes`. The size is checked before parsing.
    pub fn metadata_from_path_limited(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> Result<Metadata, PdfToTextError> {
        use std::io::Read;
        let path = path.as_ref();
        let file = std::fs::File::open(path).map_err(|e| PdfToTextError::Unreadable {
            path: path.display().to_string(),
            source: e,
        })?;
        let mut bytes = Vec::new();
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| PdfToTextError::Unreadable {
                path: path.display().to_string(),
                source: e,
            })?;
        if bytes.len() as u64 > max_bytes {
            return Err(PdfToTextError::TooLarge {
                size: bytes.len() as u64,
                limit: max_bytes,
            });
        }
        Self::metadata_from_bytes(&bytes)
    }

    /// The document's Info dictionary, when the trailer points at one.
    fn info_dict(&self) -> Option<&Dictionary> {
        let info = self.document.trailer.get(b"Info").ok()?;
        match info.as_reference() {
            Ok(id) => self.document.get_object(id).ok()?.as_dict().ok(),
            Err(_) => info.as_dict().ok(),
        }
    }

    /// Decode one Info value, resolving a single indirect reference first.
    /// lopdf's `decode_text_string` handles the UTF-16BE BOM that PDF
    /// producers write for non-ASCII titles.
    fn decode_info_string(&self, obj: &Object) -> Result<String, lopdf::Error> {
        match obj {
            Object::Reference(id) => {
                let resolved = self.document.get_object(*id)?;
                lopdf::decode_text_string(resolved)
            }
            other => lopdf::decode_text_string(other),
        }
    }
}

/// Convenience: extract the text of a PDF file in one call.
pub fn extract_text(path: impl AsRef<Path>) -> Result<String, PdfToTextError> {
    Pdf::from_path(path)?.text()
}

/// Convenience: extract the text of a PDF file in one call, with
/// limits for untrusted files.
pub fn extract_text_limited(
    path: impl AsRef<Path>,
    limits: ReadLimits,
) -> Result<String, PdfToTextError> {
    Pdf::from_path_with_limits(path, limits, None)?.text()
}

/// Convenience: extract the text of a PDF file in one call, with the
/// password for an encrypted PDF.
pub fn extract_text_with_password(
    path: impl AsRef<Path>,
    password: &str,
) -> Result<String, PdfToTextError> {
    Pdf::from_path_with_password(path, password)?.text()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal one-page PDF containing `text` as a literal
    /// string in a content stream. Offsets are computed, not guessed.
    fn minimal_pdf(text: &str) -> Vec<u8> {
        minimal_pdf_stream(&format!(
            "BT /F1 24 Tf 100 700 Td ({}) Tj ET\n",
            escape_pdf_string(text)
        ))
    }

    fn minimal_pdf_stream(stream: &str) -> Vec<u8> {
        let mut pdf = Vec::new();
        let mut offsets: Vec<usize> = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        // 1: catalog
        offsets.push(pdf.len());
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        // 2: pages
        offsets.push(pdf.len());
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        // 3: page
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n",
        );
        // 4: content stream
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "4 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n",
                stream.len(),
                stream
            )
            .as_bytes(),
        );
        // 5: font
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        );
        // xref
        let xref_pos = pdf.len();
        pdf.extend_from_slice("xref\n0 6\n0000000000 65535 f \n".to_string().as_bytes());
        for off in &offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    fn escape_pdf_string(s: &str) -> String {
        s.replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)")
    }

    #[test]
    fn extracts_text_from_a_minimal_pdf() {
        let bytes = minimal_pdf("Hello, PDF world!");
        let pdf = Pdf::from_bytes(&bytes).unwrap();
        assert_eq!(pdf.page_count(), 1);
        let text = pdf.text().unwrap();
        assert!(
            text.contains("Hello, PDF world!"),
            "extracted text was: {text:?}"
        );
    }

    #[test]
    fn single_page_extraction() {
        let bytes = minimal_pdf("Only page");
        let pdf = Pdf::from_bytes(&bytes).unwrap();
        assert!(pdf.text_of_page(1).unwrap().contains("Only page"));
        // Unknown page numbers are skipped, not errors.
        assert_eq!(pdf.text_of_page(99).unwrap(), "");
    }

    #[test]
    fn invalid_bytes_are_an_error() {
        assert!(matches!(
            Pdf::from_bytes(b"this is not a pdf").unwrap_err(),
            PdfToTextError::InvalidPdf(_)
        ));
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(matches!(
            Pdf::from_path("/tmp/definitely-not-a-pdf-xyz.pdf").unwrap_err(),
            PdfToTextError::Unreadable { .. }
        ));
    }

    #[test]
    fn extract_text_convenience_reads_a_file() {
        let path = std::env::temp_dir().join("rupirate-pdf-test.pdf");
        std::fs::write(&path, minimal_pdf("From disk")).unwrap();
        let text = extract_text(&path).unwrap();
        assert!(text.contains("From disk"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn security_text_per_page_respects_aggregate_limit() {
        // Two pages sharing one page object, each under the limit,
        // together over it.
        let mut bytes = minimal_pdf("0123456789");
        let text = String::from_utf8_lossy(&bytes)
            .into_owned()
            .replace("/Kids [3 0 R] /Count 1", "/Kids [3 0 R 3 0 R]   ");
        bytes = text.into_bytes();
        let limits = ReadLimits::new().with_max_text_bytes(15);
        let pdf = Pdf::from_bytes_with_limits(&bytes, limits, None).unwrap();
        assert_eq!(pdf.page_count(), 2);
        assert!(
            pdf.text_per_page().is_err(),
            "aggregate text must respect the limit"
        );
    }

    #[test]
    fn security_duplicate_page_requests_are_capped() {
        let bytes = minimal_pdf("hello world");
        let limits = ReadLimits::untrusted();
        let pdf = Pdf::from_bytes_with_limits(&bytes, limits, None).unwrap();
        let pages = vec![1u32; 100_000];
        assert!(pdf.text_of_pages(&pages).is_err());
        assert!(pdf.words_of_pages(&pages).is_err());
        assert!(pdf.text_layout_of_pages(&pages).is_err());
    }

    #[test]
    fn security_metadata_fields_are_capped() {
        let meta = Metadata::from(lopdf::PdfMetadata {
            title: Some("t".repeat(100_000)),
            author: None,
            subject: None,
            keywords: None,
            creator: None,
            producer: None,
            creation_date: None,
            modification_date: None,
            custom: Default::default(),
            page_count: 1,
            version: "9".repeat(100_000),
        });
        assert!(meta.title.unwrap().len() <= 8192);
        assert!(meta.version.len() <= 32);
    }

    #[test]
    fn security_huge_content_stream_refused_before_text_extract() {
        // >1MiB of non-text operators plus a tiny string: with a
        // small text limit the content-stream pre-check refuses
        // before lopdf materializes the page.
        let mut stream = "0 0 m ".repeat(300_000);
        stream.push_str("BT /F1 24 Tf 100 700 Td (hi) Tj ET\n");
        let bytes = minimal_pdf_stream(&stream);
        let limits = ReadLimits::new().with_max_text_bytes(10);
        let pdf = Pdf::from_bytes_with_limits(&bytes, limits, None).unwrap();
        assert!(pdf.text_of_page(1).is_err());
        assert!(pdf.text_layout_of_page(1).is_err());
    }

    #[test]
    fn security_tj_array_text_budget_enforced() {
        let items = "(aaaa) 0 ".repeat(100);
        let stream = format!("BT /F1 24 Tf 100 700 Td [{items}] TJ ET\n");
        let bytes = minimal_pdf_stream(&stream);
        let limits = ReadLimits::new().with_max_text_bytes(10);
        let pdf = Pdf::from_bytes_with_limits(&bytes, limits, None).unwrap();
        assert!(pdf.text_layout_of_page(1).is_err());
    }
}
