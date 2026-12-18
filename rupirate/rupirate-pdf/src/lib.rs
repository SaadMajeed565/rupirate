//! PDF generation: HTML, a file, a view, or a URL to PDF, with one
//! builder vocabulary and two engines.
//!
//! Which one should you use? `rupirate-pdf` **generates** PDFs from
//! HTML, a file, a view, or a URL. Pick the engine per document or
//! by configuration: the `chrome` feature renders through headless
//! Chrome, so the PDF matches Chrome exactly and gains URL sources
//! and header/footer HTML, at the cost of needing a Chrome binary;
//! the `printpdf` feature (the former `rupirate-dompdf`) renders
//! in-process with no browser, so it runs anywhere, but its CSS
//! support is approximate. `rupirate-pdf-to-text` does the opposite
//! job: it **extracts** text, layout, word positions, and metadata
//! from PDFs that already exist. They share no API because they
//! share no task; depend on the one whose direction you need, or
//! both. `rupirate-browsershot` is the low-level headless-Chrome
//! capture engine under this crate's `chrome` feature: screenshots
//! and PDFs you drive yourself. Use browsershot for screenshots;
//! use pdf for documents.
//!
//! A plain install is the framework-free core only — builder,
//! types, and a plain [`PdfConfig`] — with no engine and no Laravel
//! Rust compiled in. Enable `chrome` and/or `printpdf` to render,
//! and `laravel` for the service provider, view sources, storage
//! disks, download/inline responses, and the `pdf:make` command.
//! Framework integration is never a default feature.
//!
//! ```ignore
//! use rupirate_pdf::{Engine, Pdf};
//!
//! let bytes = Pdf::from_html("<h1>Invoice #42</h1>")
//!     .engine(Engine::PrintPdf) // or Engine::Chrome
//!     .paper_size("A4")
//!     .landscape(false)
//!     .bytes()
//!     .await?;
//! ```
//!
//! Options only one engine can honour are named for what they are
//! (`header_html` vs `header_text`, `page_numbers`, `add_font`)
//! and using one with the wrong engine is
//! [`PdfError::UnsupportedForEngine`] at render time, never a
//! silent no-op.

#[cfg(feature = "chrome")]
mod chrome;
#[cfg(feature = "laravel")]
pub mod commands;
mod config;
mod meta;
#[cfg(any(feature = "chrome", test))]
mod page_css;
mod paper;
mod pdf;
#[cfg(feature = "printpdf")]
mod printpdf_engine;
#[cfg(feature = "laravel")]
mod provider;

pub use config::PdfConfig;
pub use meta::PdfMetadata;
pub use paper::{Orientation, PaperSize};
pub use pdf::{inlined_image, Engine, Margins, Pdf, PdfError, PdfRenderer, PdfSource, Unit};
#[cfg(feature = "laravel")]
pub use provider::PdfServiceProvider;
