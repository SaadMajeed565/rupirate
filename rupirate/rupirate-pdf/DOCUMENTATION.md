# rupirate-pdf

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Engines](#engines)
- [Rendering from HTML](#rendering-from-html)
- [Rendering from a file](#rendering-from-a-file)
- [Rendering from a view](#rendering-from-a-view)
- [Rendering from a URL](#rendering-from-a-url)
- [Paper size and orientation](#paper-size-and-orientation)
- [Margins](#margins)
- [Headers, footers, and page numbers](#headers-footers-and-page-numbers)
- [Images and fonts](#images-and-fonts)
- [Metadata](#metadata)
- [PDF/A](#pdfa)
- [Saving, downloading, and inline responses](#saving-downloading-and-inline-responses)
- [Base64 output and warnings](#base64-output-and-warnings)
- [Conditional formatting](#conditional-formatting)
- [Browser options](#browser-options)
- [Choosing the Chrome binary](#choosing-the-chrome-binary)
- [The console command](#the-console-command)
- [Testing](#testing)
- [Configuration](#configuration)
- [Migrating from rupirate-dompdf](#migrating-from-rupirate-dompdf)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You render a PDF from HTML, an HTML file, a MiniJinja view, or a URL. You build the render with one fluent builder, then you call `bytes()`, `save()`, `download()`, `inline()`, or `base64()` to get the result. Outputs are async on both engines.

Which one should you use? `rupirate-pdf` **generates** PDFs from HTML, a file, a view, or a URL (Chrome or printpdf engine). `rupirate-pdf-to-text` does the opposite job: it **extracts** text, layout, word positions, and metadata from PDFs that already exist. They share no API because they share no task; depend on the one whose direction you need, or both. `rupirate-browsershot` is the low-level headless-Chrome capture engine: screenshots and PDFs you drive yourself. This crate builds on it (its `chrome` feature) with a document-shaped builder — paper, margins, headers/footers, metadata — and adds the no-browser `printpdf` engine. Use browsershot for screenshots; use pdf for documents.

Since 0.4.0 there is one package and one vocabulary for PDF generation in rupirate. The former `rupirate-dompdf` is the `printpdf` engine feature of this crate; the former Chrome-only `rupirate-pdf` is the `chrome` engine feature. Chrome versus printpdf is an implementation difference, not a purpose difference, so it is a feature and a per-document choice, not two crates with two builders.

You use one running example through this guide: an invoice PDF for Acme Corp, invoice number 42. The view is `pdf.invoice`, the header view is `pdf.header`, and the footer view is `pdf.footer`.

## Installation

You add the crate, enable an engine, and — for the Laravel Rust integration — register the provider. The crate needs no migration and ships no database tables.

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
# Or install the crate directly. A plain install is the framework-free
# core only (builder, types, plain PdfConfig) and renders nothing:
# enable an engine, and `laravel` for the provider, views, disks,
# download/inline responses, and the pdf:make command.
[dependencies]
rupirate-pdf = { version = "0.4", features = ["chrome", "laravel"] }
# No-browser instead:
# rupirate-pdf = { version = "0.4", features = ["printpdf", "laravel"] }
# Framework-free, both engines:
# rupirate-pdf = { version = "0.4", features = ["chrome", "printpdf"] }
```

| Feature | What it adds |
|---|---|
| `chrome` | Headless Chrome engine via `rupirate-browsershot`: browser-exact rendering, URL sources, header/footer HTML, SSRF guards. Needs a Chrome/Chromium binary where the app runs. |
| `printpdf` | In-process printpdf engine: no browser, approximate CSS, real page numbers, registered images/fonts, PDF/A-3 marking. |
| `laravel` | `PdfServiceProvider`, the environment-backed `PdfConfig` section, view sources, header/footer views, storage disks, download/inline responses, the `pdf:make` command. Never a default. |

There is no `all` feature. A plain install compiles the builder and types with no engine and no framework; `bytes()` then returns `PdfError::NoEngine`.

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::pdf::PdfServiceProvider);
})
```

For the Chrome engine you also install a headless Chromium or Chrome binary where the app runs. The crate finds it as described in [Choosing the Chrome binary](#choosing-the-chrome-binary) and never downloads one.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

You inject `PdfRenderer` into a handler and build a PDF from HTML. The provider registers the renderer as a singleton; each call returns a fresh builder, so two requests never share a document's state.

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

You can skip the framework entirely. `Pdf::from_html`, `Pdf::from_file`, and `Pdf::from_url` build a PDF with default settings, and `Pdf::from_view` does the same for a view inside the application.

```rust
use rupirate::pdf::{Engine, Pdf};

let bytes = Pdf::from_html("<h1>Hello</h1>")
    .engine(Engine::PrintPdf)
    .bytes()
    .await?;
Pdf::from_url("https://example.com").save("out.pdf").await?;
```

Errors are `Result<_, PdfError>`. With the `laravel` feature, `PdfError` converts into `laravel::Error`, so `?` in a handler returning `laravel::Result` keeps working.

## Engines

The engine is selected per document with `.engine(..)`, or for every document by configuration (`PDF_ENGINE=chrome|printpdf`). With neither, the default is Chrome when the `chrome` feature is compiled, otherwise printpdf. Naming an engine whose feature is not compiled in is a render-time `PdfError::EngineNotCompiled`, never a panic. `Engine::compiled()` lists what this build has, and `PdfRenderer::engine()` reports the configured default.

| | Chrome (`chrome`) | printpdf (`printpdf`) |
|---|---|---|
| Rendering | Headless Chrome: the PDF matches Chrome exactly, JavaScript runs | In-process printpdf: everyday HTML/CSS, no JavaScript, flexbox/grid/absolute positioning approximate or absent |
| Needs | A Chrome/Chromium binary | Nothing; runs anywhere |
| Sources | HTML, file, view, URL | HTML, file, view (URL is an error) |
| Headers/footers | HTML and views, repeated per page | Text stamps, real page numbers, skip-first-page |
| Images | Whatever Chrome loads, plus `inlined_image` data URIs | Data URIs and `add_image` bytes; remote images are never fetched |
| Fonts | System fonts and web fonts Chrome can load | System fonts via fontconfig, `add_font`, `default_font` |
| Extras | SSRF guards, user agent, proxy, domain blocking | PDF/A-3 marking, renderer warnings |

Options only one engine can honour are named for what they are (`header_html` vs `header_text`), and using one with the wrong engine is `PdfError::UnsupportedForEngine` at render time — never a silent no-op. That includes the old recorded-but-ignored options: `scale`, `page_ranges`, `tagged`, and `document_outline` are gone entirely until an engine can actually do them, and the `PAGE_NUMBER` / `TOTAL_PAGES` header placeholders (which Chrome printed literally) are gone in favour of printpdf's real `page_numbers(true)`.

Only options you set explicitly on the builder are wrong-engine errors. Configuration values for the other engine (a `PDF_CHROME_PATH` while printpdf renders, a `PDF_DEFAULT_FONT` while Chrome renders) are simply not used, so one config can serve both engines.

The printpdf engine renders synchronously inside the async output methods: CPU-bound work on the executor thread, as the former dompdf blocked the handler. Wrap hot paths in `spawn_blocking` if that matters. The Chrome engine already renders on a blocking thread.

## Rendering from HTML

You pass raw HTML to `html()`. On the Chrome engine the crate applies your paper size, orientation, margins, and header/footer with injected print CSS, then hands the finished HTML to Browsershot as a data URL. The injected `<style>` block goes first in `<head>`, so CSS in your own HTML wins over the builder options; if your HTML already sets an `@page` size, yours applies and the builder size does not. On the printpdf engine the same options go to the renderer's page setup directly.

```rust
let bytes = renderer
    .html("<h1>Invoice #42</h1><p>For Acme Corp</p>")
    .paper_size("A4")
    .bytes()
    .await?;
```

HTML input is capped (`PDF_MAX_HTML_BYTES`, default 10,000,000 bytes; `.max_html_bytes(n)` per render, `0` disables). Oversized input fails with `PdfError::InvalidArgument` before rendering. The printpdf engine also rejects HTML nested over 512 levels deep and unbounded registered images/fonts, instead of risking a stack overflow or memory exhaustion.

## Rendering from a file

You pass a path to `file()` (or `Pdf::from_file`). The file is read at render time, refusing while streaming when it passes the HTML size cap, and must be valid UTF-8. Both engines render file sources. Only load files the application trusts: the contents end up in the PDF.

```rust
let bytes = renderer.file("storage/templates/invoice.html").bytes().await?;
```

A missing file is `PdfError::Io`. Note the timing change from dompdf, whose `load_file` read immediately: here every source resolves inside the async output call, so the error surfaces from `bytes()` / `save()` / `download()`.

## Rendering from a view

With the `laravel` feature, you pass a view name and its data to `view()`. The crate renders the view to HTML with MiniJinja, then renders that HTML the same way as a raw HTML source, on either engine. `data` accepts any serializable value: a `json!` object or a struct. Data that fails to serialize is an error at render time instead of silently becoming `null`.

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

Views render inside the application only: in a handler or a command. Outside the application, `bytes()` returns `PdfError::ViewRender` instead of panicking. The `laravel` feature enables `laravel-rust`'s `minijinja` feature, so view rendering does not depend on the host app enabling it.

## Rendering from a URL

Chrome engine only: you pass a public URL to `url()`, Chrome fetches the page and prints it. On the printpdf engine a URL source is `PdfError::UnsupportedForEngine`.

```rust
let bytes = renderer
    .url("https://example.com/report")
    .bytes()
    .await?;
```

Private URLs are blocked by default: loopback, RFC1918, link-local, and cloud metadata hosts all fail with `PdfError::UnsafeTarget`. You lift the block with `allow_private_network(true)` only when you trust every URL you render. `file://` URLs are blocked the same way, and `allow_file_urls(true)` lifts that block.

The crate cannot rewrite a remote page, so paper size, orientation, margins, and header/footer cannot apply to URL sources. Setting any of them explicitly on a URL render is `PdfError::UnsupportedForEngine` instead of the old record-and-ignore. Configured defaults are not errors; they are simply not applied to a page the crate does not own.

## Paper size and orientation

One paper vocabulary for both engines: fifteen sizes. You pick one with `paper()` and the `PaperSize` enum, or with `paper_size()` and a name. Both set the same option. The default is A4.

```rust
use rupirate::pdf::PaperSize;

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .paper(PaperSize::A4);
```

The sizes are A0, A1, A2, A3, A4, A5, A6, B4, B5, Letter, Legal, Executive, Folio, Tabloid, and Ledger. `PaperSize::from_name("a4")` parses a name case-insensitively (both predecessors' aliases work: `us-letter`, `us-legal`, `us-executive`) and returns `None` for anything unknown. `PaperSize::ALL` lists every size, `name()` gives the canonical name (`A4`, `Letter`), and `dimensions_mm()` the portrait millimetres. An unknown name on the builder is `PdfError::InvalidPaperSize` at render time, never silently kept. `Pdf::is_valid_paper_size("A4")` answers the same question for a string.

`Ledger` is Tabloid rotated (431.8 × 279.4 mm). The former dompdf treated the name `"ledger"` as an alias of portrait Tabloid; that alias is gone, so migrating dompdf users who asked for `"ledger"` now get the rotated page the name describes.

You set an exact width and height with `custom_paper_size()`:

```rust
use rupirate::pdf::Unit;

let pdf = renderer
    .html("<h1>Receipt</h1>")
    .custom_paper_size(57.0, 500.0, Unit::Millimeter);
```

The `Unit` enum is Millimeter, Centimeter, Inch, Pixel, and Point. Width and height must be finite, positive, and at most 5,080 mm (the PDF page-size ceiling), or the render fails with `PdfError::InvalidPaperSize` before rendering.

You switch to landscape with `landscape(true)` or with `orientation()` and the `Orientation` enum (`Orientation::from_name` / `try_from_name` parse names). The default is portrait, or `PDF_LANDSCAPE`.

On the Chrome engine, sizes CSS names directly (A3/A4/A5/B4/B5/Letter/Legal/Ledger) go into the `@page` rule by name; the rest are emitted as millimetre dimensions, which Chrome honours for every size.

## Margins

You set margins with `margins()` in millimetres, or with `margins_unit()` in another unit. `Margins::all(mm)` sets every side, `Margins::new(top, right, bottom, left)` sets each side, and the fields are public.

```rust
use rupirate::pdf::{Margins, Unit};

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .margins(Margins::all(15.0));

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .margins_unit(0.9, 0.39, 0.6, 0.39, Unit::Inch);
```

Margins must be finite, not negative, and fit inside the oriented page. A bad margin fails with `PdfError::InvalidMargins` before rendering, on both engines.

## Headers, footers, and page numbers

The header/footer slot is the same on both engines; the payload is not, because neither engine can do the other's. The method names say which is which, and the wrong one for the selected engine is an error.

Chrome engine: HTML or views, repeated on every page. For HTML, file, and view sources the crate wraps your HTML in fixed-position divs, which Chrome's print pipeline repeats on every page. The header and footer live in the same document as the content, so they inherit the page's fonts and CSS.

```rust
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .header_html("<div>Acme Corp</div>")
    .footer_html("<div>Thank you for your business</div>");
```

With the `laravel` feature, `header_view()` and `footer_view()` take a view name and data. The views render the same way the main view does and fail with `PdfError::ViewRender` outside the application. Explicit HTML wins over a view when you set both for the same slot.

```rust
use serde_json::json;

let pdf = renderer
    .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
    .header_view("pdf.header", json!({}))
    .footer_view("pdf.footer", json!({}));
```

Chrome draws the header inside the top margin and the footer inside the bottom margin. It does not enlarge those margins for you, so a margin smaller than the rendered header or footer overlaps your content; raise the top and bottom margins until there is enough room. The header and footer span the full page width: the left and right margins apply to the main content, not to them, so add matching horizontal padding inside the header and footer HTML when you want them lined up with the content.

printpdf engine: text stamps and real page numbers.

```rust
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .header_text("Acme Corp")
    .footer_text("Thank you for your business")
    .page_numbers(true)
    .skip_first_page_header_footer(true);
```

`page_numbers(true)` prints real page numbers in the footer — the capability the Chrome CLI cannot express, which is why there is no header placeholder constant any more.

## Images and fonts

You embed an image in any source with `inlined_image()`. You load the bytes yourself, through your own authorized file or HTTP adapter, and pass the bytes and the MIME type. The helper returns a `data:` URI and never reads a path or fetches a URL on its own. Both engines embed data-URI images.

```rust
use rupirate::pdf::inlined_image;

let logo = std::fs::read("public/assets/logo.png")?;
let image = inlined_image(&logo, "image/png")?;
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .header_html(format!("<img src=\"{image}\" alt=\"Acme\">"));
```

printpdf engine: remote resources are never fetched — the renderer has no HTTP client, so an `<img src="https://...">` is skipped silently. Register image bytes under the `src` the HTML uses instead. Registered images win over data URIs with the same `src`. Supported formats are PNG, JPEG, GIF, WebP, and BMP.

```rust
let pdf = renderer
    .html("<img src=\"logo.png\">")
    .add_image("logo.png", logo_bytes);
```

Register a font (TTF or OTF bytes) under a family name the HTML can use, matched exactly as written:

```rust
let pdf = renderer
    .html("<p style=\"font-family: Invoice\">Hello</p>")
    .add_font("Invoice", ttf_bytes);
```

`default_font("Noto Sans")` (or `PDF_DEFAULT_FONT`) sets the document's default font family. The name is sanitized before it is injected as CSS, so quotes and style-breaking characters are dropped rather than interpreted, and an author's own `body` font-family still wins. printpdf always embeds subset fonts; there is no font-embedding toggle (the former dompdf `set_font_embedding` was a no-op and is gone).

## Metadata

You set document metadata with `metadata()` and `PdfMetadata`, one type for both engines. Every field is optional, and only the fields you set are written. Keywords are a list; the Chrome patcher joins them with `", "`.

```rust
use rupirate::pdf::PdfMetadata;

let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .metadata(
        PdfMetadata::new()
            .title("Invoice #42")
            .author("Acme Corp")
            .subject("April invoice")
            .keywords(["invoice", "acme", "april"])
            .creator("My Application")
            .creation_date("D:20261208090000Z"),
    );
```

When no title is set, the HTML `<title>` becomes the document title on both engines.

The printpdf engine writes metadata into the info dictionary directly. Chrome's CLI has no metadata flags, so on that engine the metadata is patched into the finished PDF as an incremental update: the crate appends a new Info dictionary, a new xref subsection, and a new trailer. The original bytes stay untouched. Encrypted PDFs and PDFs with an xref stream are rejected with `PdfError::Metadata` instead of being mangled — but only when you set metadata explicitly; a title taken only from the HTML `<title>` fallback is best-effort, so an unpatchable PDF still renders.

Creation dates use raw PDF date strings (`D:...`), so you format application dates first. A malformed date fails with `PdfError::Metadata` before rendering, on both engines.

## PDF/A

printpdf engine: `pdf_a(true)` marks the PDF as PDF/A-3. The file carries an ICC output intent and XMP metadata with the pdfaid part-3 identification. This is a marking, not a validated claim: no conformance checker has been run against the output, so verify with a validator before promising archival compliance to anyone.

## Saving, downloading, and inline responses

You write the PDF to a file with `save()`. Parent directories are created for you. The method returns the path written.

```rust
let path = renderer
    .html("<h1>Invoice #42</h1>")
    .save("storage/app/invoice-42.pdf")
    .await?;
```

With the `laravel` feature, you write through a configured storage disk with `disk()`. The path is relative to that disk; without a disk, `save()` writes to the plain filesystem. The disk only receives the finished bytes, so it works with either engine. A missing disk or a failed write fails with `PdfError::Storage`.

```rust
let path = renderer
    .html("<h1>Invoice #42</h1>")
    .disk("local")
    .save("invoices/invoice-42.pdf")
    .await?;
```

With the `laravel` feature, you return the PDF from a handler with `download()` or `inline()`. `download()` returns a `laravel::http::Download`, which the browser saves as an attachment. `inline()` returns a `laravel::http::Response` with an inline disposition, which the browser shows instead of downloading. Both use the name from `name()`, or `document.pdf` when you set none. Both consume the builder; clone it first if you need the document twice.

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

A download name is one filename: it must not be empty and must not contain `/`, `\`, a quote, a NUL byte, or a control character. A bad name fails with `PdfError::InvalidName` before rendering. Names are validated, not sanitized — the former dompdf silently dropped hostile characters; the unified builder errors instead, so a hostile name can never reach a header. Non-ASCII names use the RFC 5987 encoding in the inline disposition.

## Base64 output and warnings

You get the PDF as a base64 string with `base64()`, for callers that want text, for example to embed the PDF in JSON. Both engines.

```rust
let encoded = renderer
    .html("<h1>Invoice #42</h1>")
    .base64()
    .await?;
```

`bytes_with_warnings()` returns the bytes with the renderer's warnings (image decoding notes and the like from the printpdf engine; always empty for Chrome, which reports failures as errors). This replaces dompdf's `warnings()` state and `set_warnings` toggle: warnings come back with the render that produced them.

```rust
let (bytes, warnings) = renderer
    .html("<h1>Invoice #42</h1>")
    .bytes_with_warnings()
    .await?;
```

## Conditional formatting

You apply options conditionally with `when()` and `unless()`. The closure receives the builder and returns it, so the chain keeps reading the same way.

```rust
use rupirate::pdf::PaperSize;

let pdf = renderer
    .view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
    .paper(PaperSize::A4)
    .when(is_landscape, |pdf| pdf.landscape(true))
    .unless(is_compact, |pdf| pdf.margins(rupirate::pdf::Margins::all(15.0)));
```

## Browser options

Chrome engine: you pass browser-level options on the builder. Each one maps to a Browsershot option of the same meaning. Setting one and rendering with printpdf is `PdfError::UnsupportedForEngine`.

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
| `timeout_secs(..)` | Seconds before the render is killed. 1 to 3600. |
| `virtual_time_budget_ms(..)` | Milliseconds of virtual time Chrome waits for JS and network to settle. |
| `chrome_path(..)` | Browser binary override. Empty means auto-resolve. |
| `no_sandbox(..)` | Pass `--no-sandbox` to Chrome. Default true. |
| `allow_private_network(..)` | Allow loopback, private, and metadata hosts. Default false. |
| `allow_file_urls(..)` | Allow `file://` targets and `file:` references in HTML. Default false. |

> [!WARNING]
> `--no-sandbox` is on by default, so Chrome runs without its sandbox. That is what containers running as root need, because Chrome's sandbox cannot start there. Rendering untrusted HTML with the sandbox off gives a compromised renderer the app's privileges, so turn it off with `no_sandbox(false)` whenever the sandbox is available.

`Pdf` debug output redacts the source HTML, the proxy URL, and the user agent.

## Choosing the Chrome binary

You set the binary with `PDF_CHROME_PATH`, or with `chrome_path()` on the builder. When the configured path is empty, the crate resolves the binary the way `rupirate-browsershot` does: `BROWSERSHOT_CHROME_BINARY`, then a search of `PATH` for `google-chrome`, `google-chrome-stable`, `chromium`, `chromium-browser`, `chrome`, and `headless_shell`, then well-known install paths, then the platform default.

```rust
let pdf = renderer
    .html("<h1>Invoice #42</h1>")
    .chrome_path("/usr/bin/chromium");
```

A missing binary fails with `PdfError::BrowserNotFound`, which names the path it tried. `PdfRenderer::chrome_path()` returns the configured path, or the resolved one when nothing is configured.

## The console command

With the `laravel` feature, you render from the console with `pdf:make`. The source is a URL, raw HTML with `--html`, a file path with `--file`, or a view name with `--view` and `--data` JSON. `--engine` selects `chrome` or `printpdf`; without it the configured `PDF_ENGINE` (or the compiled default) applies.

```bash
laravel pdf:make https://example.com/report --output report.pdf
laravel pdf:make "<h1>Hello</h1>" --html --engine printpdf --output hello.pdf
laravel pdf:make "<h1>Hello</h1>" --html --output hello.pdf --paper-size Letter --landscape
laravel pdf:make templates/invoice.html --file --output invoice.pdf
laravel pdf:make pdf.invoice --view --data '{"number": 42}' --output invoice.pdf --disk local
laravel pdf:make https://internal.example/report --allow-private-network --output report.pdf
```

| Option | Effect |
|---|---|
| `--html` | Treat the source as raw HTML. |
| `--view` | Treat the source as a view name. |
| `--file` | Treat the source as an HTML file path. |
| `--data` | JSON data for the view. Defaults to `{}`. |
| `--output` | Output path. Defaults to `output.pdf`. |
| `--engine` | `chrome` or `printpdf`. |
| `--paper-size` | Paper size by name (all fifteen sizes). |
| `--landscape` | Landscape orientation. |
| `--disk` | Storage disk to write to instead of the filesystem. |
| `--allow-private-network` | Allow private-network URLs (Chrome engine). |

The old `--format` flag is gone; `--paper-size` covers every size. Options the selected engine cannot honour fail the command with the render error instead of warning and rendering with defaults.

## Testing

You test printpdf handlers directly: the engine is in-process and deterministic, no stub needed. You test Chrome handlers without a real Chrome by pointing `PDF_CHROME_PATH` at a stub script. The crate's own suite does this with `tests/stub-chrome.sh`: the script honors the CLI contract (`--print-to-pdf=OUT` writes a minimal valid PDF) and records the argv it received, so tests assert on the flags and on the HTML Chrome got.

```bash
PDF_CHROME_PATH=tests/stub-chrome.sh cargo test --features chrome,laravel
cargo test --features printpdf
```

A stub proves the render path, the option handling, and the error paths. It does not prove that real Chrome honors the injected `@page` rule or repeats the fixed header and footer divs. Those behaviors are implemented per the CSS paged-media rules Chrome follows, and they are listed under [Limitations](#limitations) until a real Chrome confirms them. There is no fake driver; the stub script and the printpdf engine are the test doubles.

## Configuration

With the `laravel` feature you configure the package with env vars. The provider reads them into `PdfConfig`, and `PdfRenderer::new` takes the defaults from there. Without the feature, `PdfConfig` is a plain struct with the same defaults (`PdfConfig::default()`), and `PdfRenderer::new(&config)` builds from it directly. Builder methods override the configured defaults per render.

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

Config values for the engine that is not selected are ignored, so one config serves both engines. An unknown `PDF_ENGINE`, or one whose feature is not compiled in, is a render-time error.

## Migrating from rupirate-dompdf

`rupirate-dompdf` is removed in favour of this crate's `printpdf` engine (facade: the `dompdf` feature becomes `pdf_printpdf`). One vocabulary survives, so the `set_*` builder, `Dompdf`, `Document`, and `DocumentMetadata` are gone. The builder now consumes itself fluently and outputs are async.

| dompdf | rupirate-pdf |
|---|---|
| `Dompdf::load_html/load_view/load_file` | `PdfRenderer::html/view/file`, or `Pdf::from_html/from_file` standalone (dompdf had no standalone entry point) |
| `Document::load_html/load_file` (replace) | Build a new `Pdf` from the new source |
| `set_paper(p, o)` | `.paper(p).orientation(o)` |
| `set_paper_by_name("a4", "landscape")` | `.paper_size("A4").landscape(true)` — unknown names now error instead of keeping current values |
| `set_paper_custom_mm(w, h)` | `.custom_paper_size(w, h, Unit::Millimeter)` |
| `set_margins_mm(t, r, b, l)` | `.margins(Margins::new(t, r, b, l))` |
| `set_header_text` / `set_footer_text` / `set_page_numbers` / `set_skip_first_page_header_footer` | same names without `set_` |
| `set_metadata(DocumentMetadata)` | `.metadata(PdfMetadata)` (keywords were already a list) |
| `set_default_font` / `set_pdf_a` | `.default_font(..)` / `.pdf_a(..)` |
| `add_image` / `add_font` | `.add_image(..)` / `.add_font(..)` (consuming, chainable) |
| `set_max_html_bytes(n)` | `.max_html_bytes(n)` |
| `set_warnings(..)` / `warnings()` | dropped / `.bytes_with_warnings().await` |
| `set_font_embedding(..)` | dropped (it was a no-op; printpdf always embeds) |
| `render()` / `output()` | `.bytes().await` |
| `save(path)` | `.save(path).await` (now returns the path written) |
| `download(name)` | `.name(name).download().await` (names are validated, not sanitized) |
| `stream(name)` | `.name(name).inline().await` |
| `laravel::Result` errors | `Result<_, PdfError>` (`?` into `laravel::Result` still works) |
| `DOMPDF_PAPER` / `DOMPDF_ORIENTATION` | `PDF_PAPER_SIZE` / `PDF_LANDSCAPE` |
| `DOMPDF_DEFAULT_FONT` / `DOMPDF_MAX_HTML_BYTES` | `PDF_DEFAULT_FONT` / `PDF_MAX_HTML_BYTES` |
| `DOMPDF_FONT_EMBEDDING` | dropped |

Behaviour deltas: `"ledger"` now means Ledger (Tabloid rotated), not dompdf's portrait-Tabloid alias. Unknown paper/orientation names error instead of silently keeping current values. A hostile download filename is `PdfError::InvalidName` instead of being sanitized. File sources read at render time, so a missing or oversized file errors from the output call, not at load.

Migrating from `rupirate-pdf` 0.3: enable `features = ["chrome", "laravel"]` for the old behaviour (facade users are unaffected; the `pdf` facade feature enables both). `Format` becomes `PaperSize` (a superset), `format()` becomes `paper()`, `meta()` becomes `metadata()`, `PdfMetadata.keywords` is a `Vec<String>`, and `scale` / `page_ranges` / `tagged` / `document_outline` / `unsupported_options` / `PAGE_NUMBER` / `TOTAL_PAGES` are removed — they were recorded but never applied. Wrong-engine and URL-source page options now error instead of being silently ignored. The `page_css` and `meta` modules are private.

## Limitations

- A plain install renders nothing: enable `chrome` and/or `printpdf`. With no engine compiled in, `bytes()` returns `PdfError::NoEngine`. Framework integration (`laravel`) is never a default feature.
- Chrome engine: Chrome must be installed where the app runs; a missing binary fails with `PdfError::BrowserNotFound`. The injected `@page` rule and the repeating fixed header/footer divs are implemented per the CSS rules Chrome's print pipeline follows, but no runnable Chrome exists on the build machine, so real Chrome has not confirmed them here. The suite proves the injection and the render path against a fake Chrome instead. Metadata patching is verified against `pdfinfo` on stub-rendered PDFs, not on real Chrome output; Chrome's writer uses classic xref tables, which is what the patcher expects, but that has not been confirmed against a real Chrome PDF here.
- Chrome engine: the hostname guard cannot see through DNS. A hostname that resolves to a private IP is not blocked, so you only render URLs you trust, or you run Chrome behind network egress controls. HTML that contains a literal `file:` anywhere, including in prose, is rejected unless `allow_file_urls(true)` is set; Browsershot's scan is intentionally strict, because the same text can be a link target once the page renders. Large HTML travels to Chrome as a data URL, which has a length limit in Chrome; very large documents should render from a URL or a file instead.
- printpdf engine: CSS support is approximate — everyday HTML and CSS (headings, paragraphs, tables, inline styles) render; JavaScript does not run, and flexbox, grid, and absolute positioning render approximately or not at all. For browser-exact rendering, use the Chrome engine. Images support PNG, JPEG, GIF, WebP, and BMP only, and remote images are never fetched; register their bytes with `add_image`. `pdf_a(true)` marks the file PDF/A-3 with an ICC output intent and XMP metadata, but no conformance checker has validated the output. Rendering blocks the executor thread; wrap hot paths in `spawn_blocking`.
- Drivers other than the two engines (Cloudflare, Gotenberg, WeasyPrint) are out of scope. Extraction is `rupirate-pdf-to-text`; screenshots are `rupirate-browsershot`.

## License

MIT
