# rupirate-pdf-to-text

[![crates.io](https://img.shields.io/crates/v/rupirate-pdf-to-text.svg)](https://crates.io/crates/rupirate-pdf-to-text)
[![downloads](https://img.shields.io/crates/d/rupirate-pdf-to-text.svg)](https://crates.io/crates/rupirate-pdf-to-text)
[![license](https://img.shields.io/crates/l/rupirate-pdf-to-text.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf-to-text/LICENSE)
[![docs.rs](https://docs.rs/rupirate-pdf-to-text/badge.svg)](https://docs.rs/rupirate-pdf-to-text)

Pdf-to-text extracts the text layer of a PDF: whole documents, single pages, page ranges, layout-preserved tables, word positions, and metadata. It parses the PDF in-process in pure Rust, so there is no external binary to install, no shell, and no way for a file name to become a command injection. Use it to index documents, pull text out of invoices, or feed PDF content into your own processing.

## Features

- Plain text extraction: whole document, single pages, page ranges, or one string per page.
- Layout-preserving extraction that re-assembles lines from text positions, so tables and multi-column pages keep their shape.
- Word positions: every word with an approximate bounding box, for search indexing and highlighting.
- One-call helpers: `extract_text` reads a file and returns its text in a single call.
- Password-protected PDFs: open them with a password, with a clear error when the password is missing or wrong.
- Read limits for untrusted input: input bytes, pages, extracted text, and words, checked before or during extraction.
- Document metadata (title, author, page count, version) without loading the whole file.
- No shelling out and no system packages. The PDF is parsed in-process.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["pdf_to_text"] }
```

```bash
cargo add rupirate --features pdf_to_text
```

Or install the crate directly:

```toml
[dependencies]
rupirate-pdf-to-text = "0.3.0"
```

Examples use the facade paths (`rupirate::pdf_to_text::`). If you installed the crate directly, use `rupirate_pdf_to_text::` instead.

There is no provider to register, no migration, and no config file.

**Note:** This package reads PDFs that already exist. Generating PDFs from HTML is `rupirate-pdf`.

## Quick Start

Load an invoice PDF and read its text, its layout, and its words:

```rust
use rupirate::pdf_to_text::{Pdf, PdfToTextError};

fn main() -> Result<(), PdfToTextError> {
    let pdf = Pdf::from_path("invoice.pdf")?;
    println!("{} pages", pdf.page_count());
    println!("{}", pdf.text()?);

    // A table that must keep its columns: re-assemble lines from positions.
    let table = pdf.text_layout()?;
    println!("{table}");

    // Words and where they sit on the page, for highlighting a hit.
    for word in pdf.words()? {
        if word.text == "Total" {
            println!(
                "Total is on page {} at ({}, {}) to ({}, {})",
                word.page, word.x0, word.y0, word.x1, word.y1
            );
        }
    }
    Ok(())
}
```

A password-protected PDF opens with its password, and metadata reads without loading the whole document:

```rust
use rupirate::pdf_to_text::{Pdf, PdfToTextError};

fn main() -> Result<(), PdfToTextError> {
    let locked = Pdf::from_path_with_password("invoice.pdf", "secret")?;
    println!("{}", locked.text()?);

    let meta = Pdf::metadata_from_path("invoice.pdf")?;
    println!("{:?} ({} pages)", meta.title, meta.page_count);
    Ok(())
}
```

For untrusted uploads, bound the input before it reaches the parser:

```rust
use rupirate::pdf_to_text::{Pdf, PdfToTextError, ReadLimits};

fn main() -> Result<(), PdfToTextError> {
    let pdf = Pdf::from_path_with_limits(
        "upload.pdf",
        ReadLimits::untrusted(),
        None,
    )?;
    println!("{} pages", pdf.page_count());
    Ok(())
}
```

`ReadLimits::untrusted()` allows 32 MiB of input, 1,000 pages, 16 MiB of extracted text, and 1,000,000 words. Tune it with the `with_*` methods.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf-to-text/DOCUMENTATION.md) for the full guide: extraction forms, layout, words, passwords, limits, metadata, errors, and the API reference.

## Limitations

- Scanned PDFs have no text layer. Those pages contribute no text, and this crate does no OCR.
- Text inside form XObjects is not extracted. Only page content streams are walked.
- Layout positions and word boxes are approximate. Glyph widths are estimated, so column spacing may differ from other extractors, and rotated text is placed by its start point only.
- Encrypted PDFs need the password. There is no way to open one without it, and a missing password is an error, never an empty string.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf-to-text/LICENSE).
