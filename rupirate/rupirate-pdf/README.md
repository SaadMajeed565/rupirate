# rupirate-pdf

PDF from HTML, a MiniJinja view, or a URL via headless Chrome, for Laravel Rust.

The crate renders a PDF with a headless Chromium or Chrome binary and gives you a fluent builder for the result. It is inspired by Spatie `spatie/laravel-pdf` for Laravel PHP and its Rust port, rebuilt natively in Rust on top of `rupirate-browsershot`. It is not affiliated with Spatie or Laravel.

## Features

- PDFs from raw HTML, a MiniJinja view, or a public URL.
- Paper formats A0 to A6, Letter, Legal, Tabloid, and Ledger, plus custom sizes.
- Landscape orientation, margins, and page scale.
- Headers and footers from HTML or views, repeated on every page.
- PDF metadata (title, author, subject, keywords, creator, creation date).
- Save to a file or a storage disk, download, inline display, or base64.
- SSRF guards on URLs and embedded links, with opt-in overrides.
- `pdf:make` console command.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["pdf"] }
```

```bash
# Or with cargo:
cargo add rupirate --features pdf
```

Examples use the facade paths (`rupirate::pdf::`). If you installed the crate directly, use `rupirate_pdf::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-pdf = "0.2.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-pdf = { path = "../rupirate-pdf" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::pdf::PdfServiceProvider);
})
```

You also need a headless Chromium or Chrome binary where the app runs. The crate never downloads one. Set its path with `PDF_CHROME_PATH`, or leave it empty and let the crate resolve it from `BROWSERSHOT_CHROME_BINARY`, `PATH`, or a well-known install path.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::container::Inject;
use rupirate::pdf::PdfRenderer;

async fn invoice(renderer: Inject<PdfRenderer>) -> laravel::Result<Vec<u8>> {
    let bytes = renderer
        .html("<h1>Invoice #42</h1><p>For Acme Corp</p>")
        .paper_size("A4")
        .margins(rupirate::pdf::Margins::all(15.0))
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
        .format(rupirate::pdf::Format::A4)
        .name("invoice-42.pdf")
        .download()
        .await?;
    Ok(response)
}
```

From the console:

```bash
laravel pdf:make https://example.com/report --output report.pdf
laravel pdf:make pdf.invoice --view --data '{"number": 42}' --output invoice.pdf
```

## Configuration

| Setting | Env | Default |
|---|---|---|
| `chrome_path` | `PDF_CHROME_PATH` | empty (auto-resolve) |
| `paper_size` | `PDF_PAPER_SIZE` | `A4` |
| `landscape` | `PDF_LANDSCAPE` | `false` |
| `timeout_secs` | `PDF_TIMEOUT_SECS` | `30` |
| `virtual_time_budget_ms` | `PDF_VIRTUAL_TIME_BUDGET_MS` | `5000` |
| `no_sandbox` | `PDF_NO_SANDBOX` | `true` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pdf/DOCUMENTATION.md) for the full guide: views, headers and footers, metadata, disks, browser options, testing, and limitations.

## Limitations

- No runnable Chrome means no PDF. Live rendering is untested on this machine; the suite proves the render path against a fake Chrome instead.
- Paper size, orientation, margins, and header/footer apply to HTML and view sources only. For URL sources the crate cannot rewrite the remote page, so those options are recorded but not applied.
- Page ranges, tagged PDFs, and document outlines are recorded but not applied: the Chrome CLI has no flags for them.
- `PAGE_NUMBER` and `TOTAL_PAGES` in headers and footers are not substituted by the CLI driver and appear literally.

## License

MIT
