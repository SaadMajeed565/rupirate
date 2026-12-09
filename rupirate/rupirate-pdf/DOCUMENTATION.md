# rupirate-pdf

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Rendering from HTML](#rendering-from-html)
- [Rendering from a view](#rendering-from-a-view)
- [Rendering from a URL](#rendering-from-a-url)
- [Paper size and orientation](#paper-size-and-orientation)
  - [Named formats](#named-formats)
  - [Custom paper size](#custom-paper-size)
  - [Orientation](#orientation)
- [Margins](#margins)
- [Headers and footers](#headers-and-footers)
  - [Header and footer HTML](#header-and-footer-html)
  - [Header and footer views](#header-and-footer-views)
  - [Images in headers and footers](#images-in-headers-and-footers)
  - [Page numbers](#page-numbers)
  - [Making room for headers and footers](#making-room-for-headers-and-footers)
- [Scale](#scale)
- [Page ranges, tagged PDFs, and outlines](#page-ranges-tagged-pdfs-and-outlines)
- [Metadata](#metadata)
- [Saving, downloading, and inline responses](#saving-downloading-and-inline-responses)
  - [Saving to a file](#saving-to-a-file)
  - [Saving to a storage disk](#saving-to-a-storage-disk)
  - [Downloads and inline display](#downloads-and-inline-display)
- [Base64 output](#base64-output)
- [Conditional formatting](#conditional-formatting)
- [Browser options](#browser-options)
- [Choosing the Chrome binary](#choosing-the-chrome-binary)
- [The console command](#the-console-command)
- [Testing](#testing)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You render a PDF from HTML, a MiniJinja view, or a URL. You build the render with a fluent builder, then you call `bytes()`, `save()`, `download()`, `inline()`, or `base64()` to get the result.

The crate shells out to a headless Chromium or Chrome binary through `rupirate-browsershot`. It never downloads a browser and it never runs JavaScript itself. The builder records every option you set; options the Chrome CLI cannot express are listed by `unsupported_options()` instead of being silently dropped.

You use one running example through this guide: an invoice PDF for Acme Corp, invoice number 42. The view is `pdf.invoice`, the header view is `pdf.header`, and the footer view is `pdf.footer`.

## Installation

You add the crate and register its provider. The crate needs no migration and ships no database tables.

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.2", features = ["pdf"] }
```

```bash
# Or with cargo:
cargo add rupirate --features pdf
```

Examples use the facade paths (`rupirate::pdf::`). If you installed the crate directly, use `rupirate_pdf::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-pdf = "0.1.3"
```

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::pdf::PdfServiceProvider);
})
```

You also install a headless Chromium or Chrome binary where the app runs. The crate finds it as described in [Choosing the Chrome binary](#choosing-the-chrome-binary).

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

You inject `PdfRenderer` into a handler and build a PDF from HTML. `src/pdf.rs` holds the builder, `src/config.rs` holds the configuration, and `src/provider.rs` holds the service provider.

```rust
use laravel::container::Inject;
use rupirate::pdf::PdfRenderer;

async fn invoice(renderer: Inject<PdfRenderer>) -> laravel::Result<Vec<u8>> {
    let bytes = renderer
        .html("<h1>Invoice #42</h1><p>For Acme Corp</p>")
        .paper_size("A4")
        .bytes()
        .await?;
    Ok(bytes)
}
```

You can skip the framework entirely. `Pdf::from_html`, `Pdf::from_url`, and `Pdf::from_view` build a PDF with default settings.

```rust
use rupirate::pdf::Pdf;

let bytes = Pdf::from_html("<h1>Hello</h1>").bytes().await?;
Pdf::from_url("https://example.com").save("out.pdf").await?;
```

## Rendering from HTML

You pass raw HTML to `html()`. The crate applies your paper size, orientation, margins, and header/footer with injected print CSS, as described in `src/page_css.rs`, then hands the finished HTML to Browsershot as a data URL.

```rust
let bytes = renderer
    .html("<h1>Invoice #42</h1><p>For Acme Corp</p>")
    .paper_size("A4")
    .bytes()
    .await?;
```

The injected `<style>` block goes first in `<head>`, so CSS in your own HTML wins over the builder options. If your HTML already sets an `@page` size, yours applies and the builder size does not.

## Rendering from a view

You pass a view name and its data to `view()`. The crate renders the view to HTML with MiniJinja, then renders that HTML the same way as a raw HTML source. `data` accepts any serializable value: a `json!` object or a struct.

```rust
use serde_json::json;

let bytes = renderer
    .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
    .paper_size("A4")
    .bytes()
    .await?;
```

```html
<h1>Invoice {{ number }}</h1>
<p>For {{ customer }}</p>
```

Views render inside the application only: in a handler or a command. Outside the application, `bytes()` returns `PdfError::ViewRender` instead of panicking. The view must exist in `resources/views`, and the app must have the MiniJinja engine enabled, which a standard Laravel Rust app does.

## Rendering from a URL

You pass a public URL to `url()`. Chrome fetches the page and prints it.

```rust
let bytes = renderer
    .url("https://example.com/report")
    .bytes()
    .await?;
```

Private URLs are blocked by default: loopback, RFC1918, link-local, and cloud metadata hosts all fail with `PdfError::UnsafeTarget`. You lift the block with `allow_private_network(true)` only when you trust every URL you render. `file://` URLs are blocked the same way, and `allow_file_urls(true)` lifts that block.

Paper size, orientation, margins, and header/footer do not apply to URL sources. The crate cannot rewrite a remote page, so it records those options and lists them in `unsupported_options()`. See [Limitations](#limitations).

## Paper size and orientation

### Named formats

You pick a format with `format()` and the `Format` enum, or with `paper_size()` and a name. Both set the same option. The default is A4.

```rust
use rupirate::pdf::Format;

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .format(Format::A4);
```

The formats are A0, A1, A2, A3, A4, A5, A6, Letter, Legal, Tabloid, and Ledger. `Format::from_name("a4")` parses a name case-insensitively and returns `None` for anything unknown. `Pdf::is_valid_paper_size("A4")` answers the same question for a string.

### Custom paper size

You set an exact width and height with `custom_paper_size()`. Upstream calls this `paper_size(width, height, unit)`; this crate already uses `paper_size` for named sizes, so the custom-size method has its own name.

```rust
use rupirate::pdf::Unit;

let pdf = renderer
    .html("<h1>Receipt</h1>")
    .custom_paper_size(57.0, 500.0, Unit::Millimeter);
```

The `Unit` enum is Millimeter, Centimeter, Inch, Pixel, and Point. Width and height must be finite and positive, or the render fails with `PdfError::InvalidPaperSize` before Chrome starts.

### Orientation

You switch to landscape with `landscape(true)` or with `orientation()` and the `Orientation` enum. The default is portrait.

```rust
use rupirate::pdf::Orientation;

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .orientation(Orientation::Landscape);
```

## Margins

You set margins with `margins()` in millimetres, or with `margins_unit()` in another unit. The default is Chrome's own print margin.

```rust
use rupirate::pdf::{Margins, Unit};

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .margins(Margins::all(15.0));

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .margins_unit(0.9, 0.39, 0.6, 0.39, Unit::Inch);
```

Margins must be finite and not negative. A bad margin fails with `PdfError::InvalidMargins` before Chrome starts. For URL sources, margins do not apply; see [Limitations](#limitations).

## Headers and footers

You set a header and a footer that repeat on every page. For HTML and view sources the crate wraps your HTML in fixed-position divs, which Chrome's print pipeline repeats on every page. The header and footer live in the same document as the content, so they inherit the page's fonts and CSS.

### Header and footer HTML

You pass raw HTML with `header_html()` and `footer_html()`.

```rust
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .header_html("<div>Acme Corp</div>")
    .footer_html("<div>Thank you for your business</div>");
```

### Header and footer views

You pass a view name and its data with `header_view()` and `footer_view()`. The views render the same way the main view does, and they fail with `PdfError::ViewRender` outside the application.

```rust
use serde_json::json;

let pdf = renderer
    .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
    .header_view("pdf.header", json!({}))
    .footer_view("pdf.footer", json!({}));
```

Explicit HTML wins over a view when you set both for the same slot.

### Images in headers and footers

You embed an image with `inlined_image()`. You load the bytes yourself, through your own authorized file or HTTP adapter, and pass the bytes and the MIME type. The helper returns a `data:` URI and never reads a path or fetches a URL on its own. `src/pdf.rs` holds the helper.

```rust
use rupirate::pdf::inlined_image;

let logo = std::fs::read("public/assets/logo.png")?;
let image = inlined_image(&logo, "image/png")?;
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .header_html(format!("<img src=\"{image}\" alt=\"Acme\">"));
```

### Page numbers

You can write `PAGE_NUMBER` and `TOTAL_PAGES` in header and footer HTML. The crate exports both as constants. The CLI driver cannot substitute them: Chrome's print pipeline has no CSS page counter, so they appear literally in the PDF. Page numbers need the DevTools protocol, which this crate does not speak.

```rust
use rupirate::pdf::{PAGE_NUMBER, TOTAL_PAGES};

let footer = format!("<div>Page {PAGE_NUMBER} of {TOTAL_PAGES}</div>");
```

### Making room for headers and footers

Chrome draws the header inside the top margin and the footer inside the bottom margin. It does not enlarge those margins for you, so a margin smaller than the rendered header or footer overlaps your content. You raise the top and bottom margins until there is enough room.

```rust
use rupirate::pdf::{Margins, Unit};

let pdf = renderer
    .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
    .margins_unit(0.9, 0.39, 0.6, 0.39, Unit::Inch)
    .header_view("pdf.header", json!({}))
    .footer_view("pdf.footer", json!({}));
```

The header and footer span the full page width. The left and right margins apply to the main content, not to the header and footer, so you add matching horizontal padding inside the header and footer HTML when you want them lined up with the content.

## Scale

You scale the content with `scale()`. The value must be between 0.1 and 2.0. A value outside that range, or a non-finite value, fails with `PdfError::InvalidScale` before Chrome starts.

```rust
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .scale(0.75);
```

Scale is recorded but not applied: the Chrome CLI has no scale flag, and CSS injection only works on HTML the crate owns. `unsupported_options()` lists it for every source.

## Page ranges, tagged PDFs, and outlines

You select pages with `page_ranges()`, request a tagged PDF with `tagged()`, and request a document outline with `document_outline()`. All three are recorded and validated, and all three are listed by `unsupported_options()`, because the Chrome CLI cannot apply any of them. They need the DevTools protocol.

```rust
let pdf = renderer
    .html("<h1>Report</h1>")
    .page_ranges("1-3, 5")
    .tagged()
    .document_outline();
```

Page ranges look like `"1-3, 5"`: comma-separated pages or ranges, each starting at 1, each range low to high. A malformed range fails with `PdfError::InvalidPageRanges` before Chrome starts.

## Metadata

You set document metadata with `meta()` and `PdfMetadata`. `src/meta.rs` holds the metadata writer. Every field is optional, and only the fields you set are written.

```rust
use rupirate::pdf::PdfMetadata;

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .meta(PdfMetadata {
        title: Some("Invoice #42".into()),
        author: Some("Acme Corp".into()),
        subject: Some("April invoice".into()),
        keywords: Some("invoice, acme, april".into()),
        creator: Some("My Application".into()),
        ..Default::default()
    });
```

The metadata is patched into the finished PDF as an incremental update: the crate appends a new Info dictionary, a new xref subsection, and a new trailer. The original bytes stay untouched. Creation dates use raw PDF date strings, so you format application dates first.

```rust
use rupirate::pdf::PdfMetadata;

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .meta(PdfMetadata {
        title: Some("Invoice #42".into()),
        creation_date: Some("D:20261208090000Z".into()),
        ..Default::default()
    });
```

A creation date must start with `D:` and hold only digits and the timezone markers `Z`, `+`, `-`, and `'`. Anything else fails with `PdfError::Metadata`. Encrypted PDFs and PDFs with an xref stream are rejected the same way instead of being mangled.

## Saving, downloading, and inline responses

### Saving to a file

You write the PDF to a file with `save()`. Parent directories are created for you. The method returns the path written.

```rust
let path = renderer
    .html("<h1>Invoice #42</h1>")
    .save("storage/app/invoice-42.pdf")
    .await?;
```

### Saving to a storage disk

You write through a configured storage disk with `disk()`. The path is relative to that disk. Without a disk, `save()` writes to the plain filesystem.

```rust
let path = renderer
    .html("<h1>Invoice #42</h1>")
    .disk("local")
    .save("invoices/invoice-42.pdf")
    .await?;
```

A missing disk or a failed write fails with `PdfError::Storage`.

### Downloads and inline display

You return the PDF from a handler with `download()` or `inline()`. `download()` returns a `laravel::http::Download`, which the browser saves as an attachment. `inline()` returns a `laravel::http::Response` with an inline disposition, which the browser shows instead of downloading. Both use the name from `name()`, or `document.pdf` when you set none.

```rust
use serde_json::json;

async fn download_invoice(renderer: Inject<PdfRenderer>) -> laravel::Result<laravel::http::Download> {
    let response = renderer
        .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
        .name("invoice-42.pdf")
        .download()
        .await?;
    Ok(response)
}

async fn show_invoice(renderer: Inject<PdfRenderer>) -> laravel::Result<laravel::http::Response> {
    let response = renderer
        .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
        .name("invoice-42.pdf")
        .inline()
        .await?;
    Ok(response)
}
```

A download name is one filename: it must not be empty and must not contain `/`, `\`, a NUL byte, or a control character. A bad name fails with `PdfError::InvalidName` before Chrome starts. Non-ASCII names use the RFC 5987 encoding in the inline disposition.

## Base64 output

You get the PDF as a base64 string with `base64()`. You use it when the caller wants text, for example to embed the PDF in JSON.

```rust
let encoded = renderer
    .html("<h1>Invoice #42</h1>")
    .base64()
    .await?;
```

## Conditional formatting

You apply options conditionally with `when()` and `unless()`. The closure receives the builder and returns it, so the chain keeps reading the same way.

```rust
use rupirate::pdf::Format;

let pdf = renderer
    .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
    .format(Format::A4)
    .when(is_landscape, |pdf| pdf.landscape(true))
    .unless(is_compact, |pdf| pdf.margins(rupirate::pdf::Margins::all(15.0)));
```

## Browser options

You pass browser-level options on the builder. Each one maps to a Browsershot option of the same meaning.

```rust
let pdf = renderer
    .url("https://example.com/report")
    .user_agent("AcmeBot/1.0")
    .proxy_server("http://proxy:8080")
    .block_domains(["tracker.example", "ads.example"])
    .timeout_secs(60)
    .virtual_time_budget_ms(10_000);
```

| Method | Effect |
|---|---|
| `user_agent(..)` | User agent string sent to the page. |
| `proxy_server(..)` | Proxy server for the page, e.g. `http://proxy:8080`. |
| `block_domain(..)` / `block_domains(..)` | Block a domain and its subdomains while rendering. |
| `timeout_secs(..)` | Seconds before the render is killed. At least 1. |
| `virtual_time_budget_ms(..)` | Milliseconds of virtual time Chrome waits for JS and network to settle. |
| `chrome_path(..)` | Browser binary override. Empty means auto-resolve. |
| `no_sandbox(..)` | Pass `--no-sandbox` to Chrome. Default true. |
| `allow_private_network(..)` | Allow loopback, private, and metadata hosts. Default false. |
| `allow_file_urls(..)` | Allow `file://` targets and `file:` references in HTML. Default false. |

> [!WARNING]
> `--no-sandbox` is on by default, so Chrome runs without its sandbox. That matches how the crate behaved before, and it is what containers running as root need, because Chrome's sandbox cannot start there. Rendering untrusted HTML with the sandbox off gives a compromised renderer the app's privileges, so turn it off with `no_sandbox(false)` whenever the sandbox is available.

## Choosing the Chrome binary

You set the binary with `PDF_CHROME_PATH`, or with `chrome_path()` on the builder. When the configured path is empty, the crate resolves the binary the way `rupirate-browsershot` does: `BROWSERSHOT_CHROME_BINARY`, then a search of `PATH` for `google-chrome`, `google-chrome-stable`, `chromium`, `chromium-browser`, `chrome`, and `headless_shell`, then well-known install paths, then the platform default.

```rust
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .chrome_path("/usr/bin/chromium");
```

A missing binary fails with `PdfError::BrowserNotFound`, which names the path it tried. `PdfRenderer::chrome_path()` returns the configured path, or the resolved one when nothing is configured.

## The console command

You render from the console with `pdf:make`. `src/commands.rs` holds the command. The source is a URL, raw HTML with `--html`, or a view name with `--view` and `--data` JSON.

```bash
laravel pdf:make https://example.com/report --output report.pdf
laravel pdf:make "<h1>Hello</h1>" --html --output hello.pdf --paper-size Letter --landscape
laravel pdf:make pdf.invoice --view --data '{"number": 42}' --output invoice.pdf --disk local
laravel pdf:make https://internal.example/report --allow-private-network --output report.pdf
```

| Option | Effect |
|---|---|
| `--html` | Treat the source as raw HTML. |
| `--view` | Treat the source as a view name. |
| `--data` | JSON data for the view. Defaults to `{}`. |
| `--output` | Output path. Defaults to `output.pdf`. |
| `--paper-size` | Paper size by name. |
| `--format` | Paper format by name, same names as `--paper-size`. |
| `--landscape` | Landscape orientation. |
| `--disk` | Storage disk to write to instead of the filesystem. |
| `--allow-private-network` | Allow private-network URLs. |

The command warns you when the render has options the Chrome CLI cannot apply, then renders with Chrome's defaults for those.

## Testing

You test PDF handlers without a real Chrome by pointing `PDF_CHROME_PATH` at a stub script. The crate's own suite does this with `tests/stub-chrome.sh`: the script honors the CLI contract (`--print-to-pdf=OUT` writes a minimal valid PDF) and records the argv it received, so tests assert on the flags and on the HTML Chrome got.

```bash
PDF_CHROME_PATH=tests/stub-chrome.sh cargo test
```

A stub proves the render path, the option handling, and the error paths. It does not prove that real Chrome honors the injected `@page` rule or repeats the fixed header and footer divs. Those behaviors are implemented per the CSS paged-media rules Chrome follows, and they are listed under [Limitations](#limitations) until a real Chrome confirms them.

## Configuration

You configure the package with env vars. The provider reads them into `PdfConfig` in `src/config.rs`, and `PdfRenderer::new` takes the defaults from there. Builder methods override the configured defaults per render.

| Setting | Env | Default |
|---|---|---|
| `chrome_path` | `PDF_CHROME_PATH` | empty (auto-resolve) |
| `paper_size` | `PDF_PAPER_SIZE` | `A4` |
| `landscape` | `PDF_LANDSCAPE` | `false` |
| `timeout_secs` | `PDF_TIMEOUT_SECS` | `30` |
| `virtual_time_budget_ms` | `PDF_VIRTUAL_TIME_BUDGET_MS` | `5000` |
| `no_sandbox` | `PDF_NO_SANDBOX` | `true` |

## Limitations

- Chrome must be installed where the app runs. A missing binary fails with `PdfError::BrowserNotFound`.
- Paper size, orientation, margins, and header/footer apply to HTML and view sources only. For URL sources the crate cannot rewrite the remote page, so those options are recorded but not applied, and `unsupported_options()` lists them.
- Scale, page ranges, tagged PDFs, and document outlines are recorded but not applied for any source: the Chrome CLI has no flags for them.
- `PAGE_NUMBER` and `TOTAL_PAGES` in headers and footers are not substituted and appear literally.
- The injected `@page` rule and the repeating fixed header/footer divs are implemented per the CSS rules Chrome's print pipeline follows, but no runnable Chrome exists on this machine, so real Chrome has not confirmed them here. The suite proves the injection and the render path against a fake Chrome instead.
- Metadata patching is verified against `pdfinfo` on hand-built minimal PDFs, not on real Chrome output. Chrome's writer uses classic xref tables, which is what the patcher expects, but that has not been confirmed against a real Chrome PDF here.
- The hostname guard cannot see through DNS. A hostname that resolves to a private IP is not blocked, so you only render URLs you trust, or you run Chrome behind network egress controls.
- HTML that contains a literal `file:` anywhere, including in prose, is rejected unless `allow_file_urls(true)` is set. Browsershot's scan is intentionally strict, because the same text can be a link target once the page renders.
- Large HTML travels to Chrome as a data URL, which has a length limit in Chrome. Very large documents should render from a URL or a file instead.
- Drivers other than Chrome (Cloudflare, Gotenberg, WeasyPrint, DOMPDF) are out of scope. This crate is the Chrome driver. `rupirate-dompdf` is a separate crate.
- There is no fake driver for tests. Point `PDF_CHROME_PATH` at a stub script instead, as described in [Testing](#testing).

## License

MIT
