# rupirate-pdf

[![crates.io](https://img.shields.io/crates/v/rupirate-pdf.svg)](https://crates.io/crates/rupirate-pdf)
[![downloads](https://img.shields.io/crates/d/rupirate-pdf.svg)](https://crates.io/crates/rupirate-pdf)
[![license](https://img.shields.io/crates/l/rupirate-pdf.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf/LICENSE)
[![docs.rs](https://docs.rs/rupirate-pdf/badge.svg)](https://docs.rs/rupirate-pdf)

Pdf generates PDFs from HTML, an HTML file, a MiniJinja view, or a URL, with one fluent builder and two engines. The `chrome` engine renders through headless Chrome, so the PDF matches Chrome exactly. The `printpdf` engine renders in-process with no browser, so it runs anywhere. The engine is an implementation choice, not a different API: you pick it per document or by configuration, and the builder vocabulary stays the same.

## Features

- PDFs from raw HTML, an HTML file, a MiniJinja view (`laravel` feature), or a URL (Chrome engine).
- Two engines behind one builder: `chrome` for browser-exact rendering, header and footer HTML, and SSRF guards. `printpdf` for no-browser rendering, real page numbers, registered images and fonts, and PDF/A-3 marking.
- Fifteen paper sizes (A0 to A6, B4, B5, Letter, Legal, Executive, Folio, Tabloid, Ledger), custom sizes, landscape, and margins.
- Headers and footers: HTML or views on Chrome, text plus real page numbers on printpdf. An option the selected engine cannot honour is an error, never a silent no-op.
- One metadata type for both engines: title, author, subject, keywords, creator, creation date, with the HTML `<title>` as the title fallback.
- Save to a file or a storage disk, download, inline display, base64, or bytes with renderer warnings.
- A plain install is the framework-free core only: no engine, no Laravel Rust, and a light dependency tree. Framework integration is opt-in, never default.
- A `pdf:make` console command (`laravel` feature), with `--engine`.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable. The `pdf` facade feature enables the Chrome engine and the Laravel Rust integration. The `pdf_printpdf` facade feature adds the in-process printpdf engine as well, so both engines are available:

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["pdf"] }
# Both engines:
# rupirate = { version = "0.6.0", features = ["pdf_printpdf"] }
```

```bash
cargo add rupirate --features pdf
```

Examples use the facade paths (`rupirate::pdf::`). If you installed the crate directly, use `rupirate_pdf::` instead.

Or install the crate directly. A plain install is the core only and renders nothing: enable an engine, and `laravel` for the provider, views, disks, and download and inline responses:

```toml
[dependencies]
rupirate-pdf = { version = "0.5.0", features = ["chrome", "laravel"] }
# No browser instead:
# rupirate-pdf = { version = "0.5.0", features = ["printpdf", "laravel"] }
# Framework-free, both engines:
# rupirate-pdf = { version = "0.5.0", features = ["chrome", "printpdf"] }
```

Register the provider, with the `laravel` feature:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::pdf::PdfServiceProvider);
});
```

There are no migrations. The Chrome engine also needs a headless Chromium or Chrome binary where the app runs. The crate never downloads one. Set its path with `PDF_CHROME_PATH`, or leave it empty and let the crate resolve it from `BROWSERSHOT_CHROME_BINARY`, `PATH`, or a well-known install path. The printpdf engine needs no binary.

**Note:** This package generates PDFs. Extracting text from PDFs that already exist is `rupirate-pdf-to-text`. Screenshots are `rupirate-browsershot`.

## Quick Start

Inject `PdfRenderer` into a handler and build a PDF from HTML:

```rust
use laravel::container::Inject;
use rupirate::pdf::{Margins, PdfRenderer};

async fn invoice(renderer: Inject<PdfRenderer>) -> laravel::Result<Vec<u8>> {
    let bytes = renderer
        .html("<h1>Invoice #42</h1><p>For Acme Corp</p>")
        .paper_size("A4")
        .margins(Margins::all(15.0))
        .bytes()
        .await?;
    Ok(bytes)
}
```

From a view, straight to a download:

```rust
use laravel::container::Inject;
use rupirate::pdf::{PaperSize, PdfRenderer};
use serde_json::json;

async fn download_invoice(
    renderer: Inject<PdfRenderer>,
) -> laravel::Result<laravel::http::Download> {
    let response = renderer
        .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
        .paper(PaperSize::A4)
        .name("invoice-42.pdf")
        .download()
        .await?;
    Ok(response)
}
```

Framework-free, choosing the engine per document:

```rust
use rupirate::pdf::{Engine, Pdf, PdfError};

async fn hello() -> Result<Vec<u8>, PdfError> {
    let bytes = Pdf::from_html("<h1>Hello</h1>")
        .engine(Engine::PrintPdf)
        .bytes()
        .await?;
    Ok(bytes)
}
```

From the console:

```bash
laravel pdf:make https://example.com/report --output report.pdf
laravel pdf:make "<h1>Hello</h1>" --html --engine printpdf --output hello.pdf
laravel pdf:make pdf.invoice --view --data '{"number": 42}' --output invoice.pdf
```

## Configuration

With the `laravel` feature, settings come from the environment. Without it, `PdfConfig` is a plain struct with the same defaults.

| Env var | Default | Description |
|---|---|---|
| `PDF_ENGINE` | `` (empty) | Default engine, `chrome` or `printpdf`. Empty means Chrome when compiled, otherwise printpdf. |
| `PDF_CHROME_PATH` | `` (empty) | Path to the Chrome binary. Empty means auto-resolve. |
| `PDF_PAPER_SIZE` | `A4` | Default paper size by name. |
| `PDF_LANDSCAPE` | `false` | Default orientation. `true` is landscape. |
| `PDF_TIMEOUT_SECS` | `30` | Seconds before a Chrome render is killed. |
| `PDF_VIRTUAL_TIME_BUDGET_MS` | `5000` | Milliseconds of virtual time Chrome waits for JavaScript and network to settle. |
| `PDF_NO_SANDBOX` | `false` | Pass `--no-sandbox` to Chrome. |
| `PDF_MAX_HTML_BYTES` | `10000000` | Largest HTML input a render accepts, in bytes. `0` disables the limit. |
| `PDF_DEFAULT_FONT` | `` (empty) | Default font family on the printpdf engine. Empty means the built-in default. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf/DOCUMENTATION.md) for the full guide: engines, sources, paper and margins, headers and footers, images and fonts, metadata, PDF/A, outputs, browser options, the console command, testing, configuration, and the API reference.

## Limitations

- A plain install renders nothing. Enable `chrome` and/or `printpdf`. With no engine compiled in, `bytes()` returns `PdfError::NoEngine`.
- The Chrome engine needs a runnable Chrome binary where the app runs. A missing binary fails with `PdfError::BrowserNotFound`.
- The printpdf engine's CSS support is approximate. JavaScript does not run, and flexbox, grid, and absolute positioning render approximately or not at all. Remote images are never fetched. Register their bytes with `add_image`. PDF/A-3 marking is unvalidated by a conformance checker.
- Paper, margins, and header and footer options set explicitly on a Chrome URL render are errors, because the remote page cannot be rewritten. Any option used with the wrong engine is an error too.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf/LICENSE).
