# rupirate-pdf-to-text

Extract plain text from PDF files, in pure Rust with no external binary.

You point it at a PDF and get the text back: whole documents, single pages, page ranges, or layout-preserved tables. It is inspired by Spatie `spatie/pdf-to-text` for Laravel PHP, rebuilt natively in Rust on lopdf. It is not affiliated with Spatie or Laravel. You use it to index documents, pull text out of invoices, or feed PDF content into your own processing.

## Features

- Plain text extraction: whole document, single pages, page ranges, or one string per page.
- Layout-preserving extraction that re-assembles lines from text positions, so tables and multi-column pages keep their shape.
- Word positions: every word with an approximate bounding box, for search indexing and highlighting.
- One-call helpers: `extract_text` reads a file and returns its text in a single call.
- Password-protected PDFs: open them with a password, with a clear error when the password is missing or wrong.
- Size limits for untrusted input, so a huge file never reaches the parser.
- Document metadata (title, author, page count, version) without loading the whole file.
- No shelling out: the PDF is parsed in-process, so a file name can never become a command injection.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["pdf_to_text"] }
```

```bash
# Or with cargo:
cargo add rupirate --features pdf_to_text
```

Examples use the facade paths (`rupirate::pdf_to_text::`). If you installed the crate directly, use `rupirate_pdf_to_text::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-pdf-to-text = "0.2.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-pdf-to-text = { path = "../rupirate-pdf-to-text" }
```

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
println!("{} pages", pdf.page_count());
println!("{}", pdf.text().unwrap());

// A table that must keep its columns: re-assemble lines from positions.
let table = pdf.text_layout().unwrap();
println!("{table}");

// One word and where it sits on the page, for highlighting a hit.
let words = pdf.words().unwrap();
println!("{:?}", words.first().unwrap());

// A password-protected PDF opens with its password.
let locked = Pdf::from_path_with_password("invoice.pdf", "secret").unwrap();
println!("{}", locked.text().unwrap());

// Metadata without loading the whole document.
let meta = Pdf::metadata_from_path("invoice.pdf").unwrap();
println!("{:?} ({} pages)", meta.title, meta.page_count);

// Untrusted uploads: refuse anything over 10 MB before parsing.
let upload = std::fs::read("upload.pdf").unwrap();
let pdf = Pdf::from_bytes_limited(&upload, 10_000_000).unwrap();
println!("{} pages", pdf.page_count());
```

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything through the `Pdf` methods. Passwords and size limits are passed per call, not stored anywhere. There is no size limit by default: call `from_path_limited` or `from_bytes_limited` when the input is untrusted. See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf-to-text/DOCUMENTATION.md) for the defaults.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf-to-text/DOCUMENTATION.md) for the full guide.

## Limitations

- Scanned PDFs (pages that are images) have no text layer: those pages contribute no text, and this crate does no OCR.
- Text inside form XObjects is not extracted; only page content streams are walked.
- Layout positions are approximate: glyph widths are estimated, so column spacing may differ from `pdftotext -layout`.
- Encrypted PDFs need the password; there is no way to open one without it.

## License

MIT
