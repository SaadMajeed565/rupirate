//! PDFs from HTML for Laravel Rust, in the spirit of
//! barryvdh/laravel-dompdf.
//!
//! Rendering uses printpdf's HTML engine, so PDFs render with **no
//! browser and no Chrome** — the difference from Spatie's PDF package,
//! which drives headless Chrome.
//!
//! ```ignore
//! let pdf = app.resolve::<Dompdf>().await;
//! let mut document = pdf.load_html("<h1>Invoice</h1><p>Thank you for your order.</p>");
//! let bytes = document.render()?;
//! ```
//!
//! Or render a MiniJinja view, set the paper, and respond with a download:
//!
//! ```ignore
//! let pdf = app.resolve::<Dompdf>().await;
//! let mut document = pdf.load_view("invoices.show", invoice)?;
//! document.set_paper(PaperSize::A4, Orientation::Portrait);
//! return document.download("invoice.pdf");
//! ```

pub mod config;
pub mod dompdf;
pub mod paper;
pub mod provider;

pub use config::DompdfConfig;
pub use dompdf::{Document, DocumentMetadata, Dompdf};
pub use paper::{Orientation, PaperSize};
pub use provider::DompdfServiceProvider;
