# rupirate-pdf-to-text

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Extracting text](#extracting-text)
  - [The whole document](#the-whole-document)
  - [Single pages and page ranges](#single-pages-and-page-ranges)
  - [One string per page](#one-string-per-page)
- [Layout-preserving extraction](#layout-preserving-extraction)
  - [How the layout is built](#how-the-layout-is-built)
  - [Column gaps](#column-gaps)
- [Words with boxes](#words-with-boxes)
- [Password-protected PDFs](#password-protected-pdfs)
  - [Opening with a password](#opening-with-a-password)
  - [What happens without one](#what-happens-without-one)
- [Size limits](#size-limits)
- [Metadata](#metadata)
  - [The fast path](#the-fast-path)
  - [Metadata from a loaded document](#metadata-from-a-loaded-document)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to extract the text layer of a PDF. You load a document once and read its text, its layout, its word positions, or its metadata from the loaded copy.

The core pieces are:

- `Pdf` in `src/lib.rs`: the loaded document and every extraction method.
- `PdfToTextError` in `src/lib.rs`: the error type, with one variant per failure mode.
- `Metadata` in `src/lib.rs`: title, author, and the other Info fields, plus page count and version.
- `Word` in `src/lib.rs`: one word with an approximate bounding box.
- The layout walker in `src/layout.rs`: the position-aware extraction behind `text_layout` and `words`.

The running example in this guide is an invoice PDF, `invoice.pdf`: two pages, a line-items table on page 1, and totals on page 2. Every example reads that file.

This crate parses PDFs in-process with lopdf. It never shells out to `pdftotext`, so there is no binary to install and no way for a file name to become a command injection. Generating PDFs is the opposite job and a separate package, `rupirate-pdf`. This package only reads PDFs that already exist.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["pdf_to_text"] }
```

```bash
cargo add rupirate --features pdf_to_text
```

Or install the crate directly:

```toml
[dependencies]
rupirate-pdf-to-text = "0.2.1"
```

Examples use the facade paths (`rupirate::pdf_to_text::`). If you installed the crate directly, use `rupirate_pdf_to_text::` instead.

There is no provider to register, no migration, no config file, and no system package to install. The crate parses PDFs in-process.

## Getting Started

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
println!("{} pages", pdf.page_count());
println!("{}", pdf.text().unwrap());
```

You load the file with `Pdf::from_path` and read its text with `text`. The text comes back as one string, pages in order. When the file is already in memory, use `Pdf::from_bytes` instead. For a single call with no `Pdf` value, use the `extract_text` helper.

## Extracting Text

`Pdf` in `src/lib.rs` holds the extraction methods. They all return the text in content-stream order, which is the reading order for ordinary prose.

### The whole document

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
let text = pdf.text().unwrap();
println!("{text}");
```

`text` returns every page joined in page order. Each page usually ends with a newline, so the result reads like the document. Pages with no extractable text, such as scanned pages, contribute nothing.

### Single pages and page ranges

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
let first = pdf.text_of_page(1).unwrap();
let both = pdf.text_of_pages(&[2, 1]).unwrap();
let last_page = pdf.text_of_page_range(2, 2).unwrap();
```

Page numbers are 1-based. `text_of_page` reads one page, and an unknown page number yields an empty string instead of an error. `text_of_pages` reads the given pages in the order you give them, so `&[2, 1]` returns page 2 first, and a repeated page appears twice. `text_of_page_range` reads an inclusive range, the `pdftotext -f first -l last` equivalent. Pages outside the document are skipped, and a reversed range yields an empty string.

### One string per page

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
let pages = pdf.text_per_page().unwrap();
assert_eq!(pages.len(), pdf.page_count());
println!("{}", pages[0]);
```

`text_per_page` returns one string per page, in page order. A page with no extractable text contributes an empty string. This is the form to use when you index a document page by page.

## Layout-Preserving Extraction

`text_layout` in `src/lib.rs`, backed by the walker in `src/layout.rs`, re-assembles lines from the text positions instead of the content-stream order. Use it for the invoice table: the plain `text` call may return the cells column by column, while `text_layout` returns them row by row.

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
let table = pdf.text_layout().unwrap();
println!("{table}");
```

The output keeps one line per visual row, with the columns separated by spaces. The same page, range, and single-page forms exist as `text_layout_of_pages`, `text_layout_of_page`, and `text_layout_of_page_range`, with the same page-number rules as the plain methods.

### How the layout is built

The walker reads each page content stream and tracks the text matrix, the current transformation matrix, and the current font, following the PDF text-positioning operators (`BT`, `ET`, `Tf`, `Td`, `TD`, `Tm`, `T*`, `TL`, `Tj`, `TJ`, `'`, `"`, `cm`, `q`, `Q`). It records every shown string with its page position, groups strings with nearly equal baselines into lines, and orders the lines top to bottom and the strings in each line left to right.

Blank lines are not preserved: a line only appears when it holds text. Pages are joined with a newline between non-empty pages. Rotated text is placed by its start point only, so a rotated run may land in stream order rather than reading order. Text inside form XObjects is not walked, so it does not appear in the layout output.

### Column gaps

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
let lines: Vec<&str> = pdf.text_layout().unwrap().lines().collect();
assert!(lines[0].starts_with("Item"));
assert!(lines[0].ends_with("Amount"));
```

A gap between two runs on one line becomes spaces. The count grows with the gap and is capped at 16 spaces, so wide columns stay readable without producing very long lines. Glyph widths are estimated as half the font size, because real glyph widths need the font width table, which lopdf does not expose. Column spacing is therefore approximate and may differ from `pdftotext -layout`, which inserts a small fixed number of spaces for a gap. The row and column structure is preserved either way.

## Words With Boxes

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
let words = pdf.words().unwrap();
for word in &words {
    if word.text == "Total" {
        println!("Total is on page {} at {:?}", word.page, (word.x0, word.y0, word.x1, word.y1));
    }
}
```

`words` returns every word in the document, in page order, as `Word` values. Each word carries its 1-based page and a bounding box in PDF points, with the origin at the bottom-left of the page. The box is derived from the text baseline and the font size: the bottom edge sits a quarter of the font size below the baseline and the top edge three quarters above it. The box is an estimate, good enough to highlight a hit, not exact enough to crop a glyph. `words_of_pages` and `words_of_page` take the same page arguments as the text methods, and an unknown page yields an empty list.

## Password-Protected PDFs

### Opening with a password

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path_with_password("invoice.pdf", "secret").unwrap();
println!("{}", pdf.text().unwrap());
```

`from_path_with_password` and `from_bytes_with_password` open an encrypted PDF with its password. The user password and the owner password both work. The password is ignored when the PDF is not encrypted. The one-call helper `extract_text_with_password` does the same in a single call. Metadata has matching password forms: `metadata_from_path_with_password` and `metadata_from_bytes_with_password`.

### What happens without one

```rust
use rupirate::pdf_to_text::{Pdf, PdfToTextError};

let err = Pdf::from_path("invoice.pdf").unwrap_err();
assert!(matches!(err, PdfToTextError::Encrypted));
```

An encrypted PDF opened without a password returns `PdfToTextError::Encrypted`. This matters because lopdf loads such a file without complaining and reports zero pages, which would otherwise come back as an empty string and look like a document with no text. A wrong password returns `PdfToTextError::WrongPassword` instead, so the two cases stay distinct. There is no way to open an encrypted PDF without its password.

**Warning:** Do not log the password, and do not put it in an error message. The error variants never contain the password.

## Size Limits

```rust
use rupirate::pdf_to_text::Pdf;

let bytes = std::fs::read("upload.pdf").unwrap();
let pdf = Pdf::from_bytes_limited(&bytes, 10_000_000).unwrap();
println!("{} pages", pdf.page_count());
```

`from_bytes_limited` refuses inputs larger than `max_bytes` before parsing, so a huge upload cannot exhaust memory in the parser. `from_path_limited` does the same for files: it checks the file size from the file metadata first, and a file that cannot be statted is loaded normally, with its read error reported as `Unreadable`. An oversized input returns `PdfToTextError::TooLarge`, which carries both the size found and the limit. There is no size limit by default: use the `*_limited` loaders whenever the input comes from an untrusted source. For page, text, and word caps as well, load with `Pdf::from_bytes_with_limits` or `Pdf::from_path_with_limits` and a `ReadLimits` value; `ReadLimits::untrusted()` is a bounded starting point (32 MiB input, 1,000 pages, 16 MiB of text, 1,000,000 words), and both loaders also take an optional password, so limits and passwords combine. `extract_text_limited` and `Pdf::metadata_from_path_limited` cover the one-call shapes. A document or extraction past a cap returns `PdfToTextError::LimitExceeded`.

## Metadata

### The Fast Path

```rust
use rupirate::pdf_to_text::Pdf;

let meta = Pdf::metadata_from_path("invoice.pdf").unwrap();
println!("{:?} ({} pages)", meta.title, meta.page_count);
```

`metadata_from_path` and `metadata_from_bytes` read the title, author, and page count without loading the whole document. This is the fast path when only those fields are needed for a large PDF. The password forms are `metadata_from_path_with_password` and `metadata_from_bytes_with_password`.

The `Metadata` value holds these fields:

| Field | Source |
| --- | --- |
| `title` | Info dictionary `Title` |
| `author` | Info dictionary `Author` |
| `subject` | Info dictionary `Subject` |
| `keywords` | Info dictionary `Keywords` |
| `creator` | Info dictionary `Creator` |
| `producer` | Info dictionary `Producer` |
| `creation_date` | Info dictionary `CreationDate`, in PDF date format |
| `modification_date` | Info dictionary `ModDate`, in PDF date format |
| `page_count` | Page tree |
| `version` | PDF header, for example `"1.4"` |

Every Info field is optional: a PDF with no Info dictionary yields `None` for each one. Titles stored as UTF-16BE with a byte order mark are decoded. Custom Info entries outside the standard set are not exposed.

### Metadata from a loaded document

```rust
use rupirate::pdf_to_text::Pdf;

let pdf = Pdf::from_path("invoice.pdf").unwrap();
let meta = pdf.metadata();
assert_eq!(meta.page_count as usize, pdf.page_count());
```

`metadata` on a loaded `Pdf` reads the same fields from the document already in memory, so it re-reads nothing. It returns the same `Metadata` value as the fast path for the same file.

## Errors

`PdfToTextError` in `src/lib.rs` has one variant per failure mode:

| Variant | Meaning |
| --- | --- |
| `Unreadable { path, source }` | The file could not be read: missing file, permission denied, or a directory passed as a path. |
| `InvalidPdf` | The file is not a valid PDF, or lopdf could not parse it. The wrapped lopdf error is available through `source`. |
| `Encrypted` | The PDF is encrypted and no password was given. |
| `WrongPassword` | The password given for an encrypted PDF is wrong. |
| `TooLarge { size, limit }` | The input exceeded the limit passed to a `*_limited` loader. |
| `LimitExceeded { kind, found, limit }` | The document or extraction passed a `ReadLimits` cap. |

Malformed input returns an error, never a panic: empty input, truncated files, a broken cross-reference table, and a startxref pointing past the end of the file all come back as `InvalidPdf`. A directory passed as a path comes back as `Unreadable`.

**Note:** Plain `text` inserts spaces around TJ arrays: lopdf adds a space for a kern below -100 and another after the array, so a kerned word can read `"Hel lo "` from `text` while `text_layout` reads `"Hello"`. Prefer the layout form when kerned words matter.

## Configuration

This crate has no environment variables, no config file, and no service provider. Passwords and limits are arguments to the loading methods, and nothing is stored between calls.

`ReadLimits` is the one configuration type. Every field is off (`None`) by default. `ReadLimits::untrusted()` is a bounded starting point for uploads, and the `with_*` methods tune one field at a time:

| Field | `ReadLimits::untrusted()` | Checked |
|---|---|---|
| `max_bytes` | 32 MiB | Before parsing. The input is refused with `TooLarge`. |
| `max_pages` | 1,000 | Right after loading. Refused with `LimitExceeded`. |
| `max_text_bytes` | 16 MiB | On extraction, against the text your code would receive. |
| `max_words` | 1,000,000 | On word extraction. |

```rust
use rupirate::pdf_to_text::{Pdf, ReadLimits};

let limits = ReadLimits::untrusted().with_max_pages(100);
let pdf = Pdf::from_path_with_limits("upload.pdf", limits, None).unwrap();
assert_eq!(pdf.limits(), limits);
```

The byte limit is the one that bounds the parser itself. Text and word limits bound what your code receives, and the page limit bounds the document shape, but decompression inside the parser is bounded by the input size and lopdf. Always set `max_bytes` for untrusted files.

## API Reference

### Loading

| Method | Effect |
|---|---|
| `Pdf::from_path(path)` / `Pdf::from_bytes(bytes)` | Load a PDF from a file or from memory. |
| `Pdf::from_path_with_password(path, password)` / `Pdf::from_bytes_with_password(bytes, password)` | Load an encrypted PDF. The password is ignored when the PDF is not encrypted. |
| `Pdf::from_path_limited(path, max_bytes)` / `Pdf::from_bytes_limited(bytes, max_bytes)` | Load, refusing inputs over the byte limit before parsing. |
| `Pdf::from_path_with_limits(path, limits, password)` / `Pdf::from_bytes_with_limits(bytes, limits, password)` | Load with a `ReadLimits` value and an optional password. |
| `extract_text(path)` | Load a file and return its text in one call. |
| `extract_text_limited(path, limits)` / `extract_text_with_password(path, password)` | The one-call forms with limits or a password. |

### Extraction

| Method | Returns |
|---|---|
| `pdf.page_count()` | Number of pages. |
| `pdf.text()` | The text of every page, in page order. |
| `pdf.text_of_page(page)` / `pdf.text_of_pages(&[pages])` / `pdf.text_of_page_range(first, last)` | Plain text for one page, given pages, or an inclusive range. Page numbers are 1-based. |
| `pdf.text_per_page()` | One string per page, in page order. |
| `pdf.text_layout()` and its `text_layout_of_page`, `text_layout_of_pages`, and `text_layout_of_page_range` forms | Layout-preserved text, lines re-assembled from positions. |
| `pdf.words()` / `pdf.words_of_page(page)` / `pdf.words_of_pages(&[pages])` | Every word with its page and approximate bounding box. |
| `pdf.metadata()` | Metadata from the loaded document. |
| `Pdf::metadata_from_path(path)` / `Pdf::metadata_from_bytes(bytes)` | Metadata without loading the whole document. Password and limited forms exist for the path variant, and a password form for bytes. |
| `pdf.limits()` | The `ReadLimits` the document was loaded with. |

Unknown page numbers are skipped, never errors. An unknown single page yields an empty string, and a reversed range yields an empty string.

## Limitations

- Scanned PDFs have no text layer: those pages contribute no text, and this crate does no OCR.
- Text inside form XObjects is not extracted; only page content streams are walked.
- Layout positions are approximate: glyph widths are estimated as half the font size, column spacing may differ from `pdftotext -layout`, and rotated text is placed by its start point only.
- Word boxes are estimates from the baseline and the font size, not glyph outlines.
- There is no size limit by default: use the `*_limited` loaders for untrusted input.
- The size limit bounds the input bytes, not the decompressed content: a small compressed file can expand into a large content stream inside the parser.
- Custom Info dictionary entries outside the standard set are not exposed in `Metadata`.
- The `pdftotext -bbox` output format is not supported: word boxes come back as `Word` values, not XHTML.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf-to-text/LICENSE).
