# rupirate-pdf

PDF generation from HTML, a file, a MiniJinja view, or a URL — one fluent builder, two engines: headless Chrome for browser-exact rendering, or in-process printpdf when there is no browser.

The crate is inspired by Spatie `spatie/laravel-pdf` and `barryvdh/laravel-dompdf` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie, barryvdh, dompdf, or Laravel. Since 0.4.0 there is one package and one vocabulary for PDF generation in rupirate: the former `rupirate-dompdf` lives here as the `printpdf` engine feature, and the Chrome engine is the `chrome` feature. The engine is an implementation choice, not a different API. See the migration notes below if you used either predecessor.

Which one should you use? `rupirate-pdf` **generates** PDFs from HTML, a file, a view, or a URL (Chrome or printpdf engine). `rupirate-pdf-to-text` does the opposite job: it **extracts** text, layout, word positions, and metadata from PDFs that already exist. They share no API because they share no task; depend on the one whose direction you need, or both. `rupirate-browsershot` is the low-level headless-Chrome capture engine: screenshots and PDFs you drive yourself. This crate builds on it (its `chrome` feature) with a document-shaped builder — paper, margins, headers/footers, metadata — and adds the no-browser `printpdf` engine. Use browsershot for screenshots; use pdf for documents.

## Features

- PDFs from raw HTML, an HTML file, a MiniJinja view (`laravel` feature), or a URL (Chrome engine).
- Two engines behind one builder: `chrome` (browser-exact, header/footer HTML, SSRF guards) and `printpdf` (no browser, real page numbers, registered images/fonts, PDF/A-3 marking). Pick per document with `.engine(..)` or by config with `PDF_ENGINE`.
- Fifteen paper sizes (A0–A6, B4, B5, Letter, Legal, Executive, Folio, Tabloid, Ledger), custom sizes, landscape, margins.
- Headers and footers: HTML or views on Chrome, text plus real page numbers on printpdf. An option the selected engine cannot honour is an error, never a silent no-op.
- One metadata type for both engines (title, author, subject, keywords, creator, creation date), with the HTML `<title>` as the title fallback.
- Save to a file or a storage disk, download, inline display, base64, or bytes with renderer warnings.
- A plain install is the framework-free core only: no engine, no Laravel Rust. Framework integration is opt-in, never default.
- `pdf:make` console command (`laravel` feature), with `--engine`.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
# `pdf` is the Chrome engine; `pdf_printpdf` is the no-browser engine.
rupirate = { version = "0.5", features = ["pdf"] }
# rupirate = { version = "0.5", features = ["pdf_printpdf"] }
```

```bash
# Or with cargo:
cargo add rupirate --features pdf
```

Examples use the facade paths (`rupirate::pdf::`). If you installed the crate directly, use `rupirate_pdf::` instead.

```toml
# Or install the crate directly. A plain install is the core only and
# renders nothing: enable an engine, and `laravel` for the provider,
# views, disks, and download/inline responses.
[dependencies]
rupirate-pdf = { version = "0.4", features = ["chrome", "laravel"] }
# No-browser instead:
# rupirate-pdf = { version = "0.4", features = ["printpdf", "laravel"] }
# Framework-free, both engines:
# rupirate-pdf = { version = "0.4", features = ["chrome", "printpdf"] }
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-pdf = { path = "../rupirate-pdf", features = ["printpdf"] }
```

Register the provider in `src/app.rs` (with the `laravel` feature):

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::pdf::PdfServiceProvider);
})
```

The Chrome engine also needs a headless Chromium or Chrome binary where the app runs. The crate never downloads one. Set its path with `PDF_CHROME_PATH`, or leave it empty and let the crate resolve it from `BROWSERSHOT_CHROME_BINARY`, `PATH`, or a well-known install path. The printpdf engine needs no binary.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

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
use serde_json::json;

async fn download_invoice(renderer: Inject<PdfRenderer>) -> laravel::Result<laravel::http::Download> {
    let response = renderer
        .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
        .paper(rupirate::pdf::PaperSize::A4)
        .name("invoice-42.pdf")
        .download()
        .await?;
    Ok(response)
}
```

Framework-free, choosing the engine per document:

```rust
use rupirate::pdf::{Engine, Pdf};

let bytes = Pdf::from_html("<h1>Hello</h1>")
    .engine(Engine::PrintPdf)
    .bytes()
    .await?;
```

From the console:

```bash
laravel pdf:make https://example.com/report --output report.pdf
laravel pdf:make "<h1>Hello</h1>" --html --engine printpdf --output hello.pdf
laravel pdf:make pdf.invoice --view --data '{"number": 42}' --output invoice.pdf
```

## Configuration

| Setting | Env | Default |
|---|---|---|
| `engine` | `PDF_ENGINE` | empty (Chrome when compiled, else printpdf) |
| `chrome_path` | `PDF_CHROME_PATH` | empty (auto-resolve) |
| `paper_size` | `PDF_PAPER_SIZE` | `A4` |
| `landscape` | `PDF_LANDSCAPE` | `false` |
| `timeout_secs` | `PDF_TIMEOUT_SECS` | `30` |
| `virtual_time_budget_ms` | `PDF_VIRTUAL_TIME_BUDGET_MS` | `5000` |
| `no_sandbox` | `PDF_NO_SANDBOX` | `true` |
| `max_html_bytes` | `PDF_MAX_HTML_BYTES` | `10000000` |
| `default_font` | `PDF_DEFAULT_FONT` | empty |

## Migrating from rupirate-dompdf

`rupirate-dompdf` is removed in favour of this crate's `printpdf` engine (facade: the `dompdf` feature becomes `pdf_printpdf`). One vocabulary survives, so the `set_*` builder is gone:

| dompdf | rupirate-pdf |
|---|---|
| `Dompdf::load_html/load_view/load_file` | `PdfRenderer::html/view/file`, or `Pdf::from_html/from_file` standalone |
| `document.set_paper(p, o)` | `.paper(p).orientation(o)` |
| `set_paper_by_name("a4", "landscape")` | `.paper_size("A4").landscape(true)` (unknown names now error) |
| `set_paper_custom_mm(w, h)` | `.custom_paper_size(w, h, Unit::Millimeter)` |
| `set_margins_mm(t, r, b, l)` | `.margins(Margins::new(t, r, b, l))` |
| `set_header_text` / `set_footer_text` / `set_page_numbers` / `set_skip_first_page_header_footer` | same names without `set_` |
| `set_metadata(DocumentMetadata)` | `.metadata(PdfMetadata)` |
| `set_default_font` / `set_pdf_a` / `add_image` / `add_font` | `.default_font(..)` / `.pdf_a(..)` / `.add_image(..)` / `.add_font(..)` |
| `set_max_html_bytes(n)` | `.max_html_bytes(n)` |
| `set_warnings(..)` / `warnings()` | dropped / `.bytes_with_warnings().await` |
| `set_font_embedding(..)` | dropped (it was a no-op; printpdf always embeds) |
| `render()` / `output()` | `.bytes().await` |
| `save(path)` | `.save(path).await` (now returns the path) |
| `download(name)` | `.name(name).download().await` (names are validated, not sanitized) |
| `stream(name)` | `.name(name).inline().await` |
| `laravel::Result` errors | `Result<_, PdfError>` (`?` into `laravel::Result` still works) |
| `DOMPDF_PAPER` / `DOMPDF_ORIENTATION` | `PDF_PAPER_SIZE` / `PDF_LANDSCAPE` |
| `DOMPDF_DEFAULT_FONT` / `DOMPDF_MAX_HTML_BYTES` | `PDF_DEFAULT_FONT` / `PDF_MAX_HTML_BYTES` |
| `DOMPDF_FONT_EMBEDDING` | dropped |

Outputs are async now, the builder consumes itself fluently, and `"ledger"` means Ledger (Tabloid rotated), not dompdf's portrait-Tabloid alias.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf/DOCUMENTATION.md) for the full guide: engines, views, headers and footers, images and fonts, metadata, disks, browser options, testing, and limitations.

## Limitations

- A plain install renders nothing: enable `chrome` and/or `printpdf`. With no engine compiled in, `bytes()` returns `PdfError::NoEngine`.
- The Chrome engine needs a runnable Chrome binary. Live rendering is untested on the build machine; the suite proves the render path against a fake Chrome instead.
- The printpdf engine's CSS support is approximate: JavaScript does not run, and flexbox, grid, and absolute positioning render approximately or not at all. Remote images are never fetched; register their bytes with `add_image`. PDF/A-3 marking is unvalidated by a conformance checker.
- Paper, margins, and header/footer options set explicitly on a Chrome URL render are errors (the remote page cannot be rewritten), as is any option used with the wrong engine.

## License

MIT
