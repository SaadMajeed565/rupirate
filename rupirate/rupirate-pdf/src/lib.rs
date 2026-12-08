//! PDF: HTML, views, or URLs to PDF via a headless browser for Laravel Rust.
//!
//! Browsershot-style fluent API, Spatie `spatie/laravel-pdf` style. The
//! crate is a thin wrapper over `rupirate-browsershot`: rendering shells
//! out to a headless Chromium/Chrome binary (configurable with
//! `PDF_CHROME_PATH`, auto-resolved when empty).
//!
//! ```ignore
//! use rupirate_pdf::PdfRenderer;
//!
//! let pdf = renderer
//!     .html("<h1>Hello</h1>")
//!     .paper_size("A4")
//!     .landscape(false)
//!     .save("invoice.pdf")
//!     .await?;
//! ```
//!
//! For HTML and view sources, paper size, orientation, margins, and
//! header/footer are applied with injected print CSS (`@page` and
//! fixed-position divs). For URL sources the crate cannot rewrite the
//! remote page, so those options are recorded but not applied; see
//! [`Pdf::unsupported_options`].

pub mod commands;
pub mod config;
pub mod meta;
pub mod page_css;
pub mod pdf;
pub mod provider;

pub use config::PdfConfig;
pub use meta::PdfMetadata;
pub use pdf::{
    inlined_image, Format, Margins, Orientation, Pdf, PdfError, PdfRenderer, PdfSource, Unit,
    PAGE_NUMBER, TOTAL_PAGES,
};
pub use provider::PdfServiceProvider;
