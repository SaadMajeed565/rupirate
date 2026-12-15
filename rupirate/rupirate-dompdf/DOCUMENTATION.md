# rupirate-dompdf

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Loading HTML](#loading-html)
- [Loading a view](#loading-a-view)
- [Loading a file](#loading-a-file)
- [Paper and orientation](#paper-and-orientation)
  - [The paper sizes](#the-paper-sizes)
  - [Orientation](#orientation)
- [Output](#output)
  - [Raw bytes](#raw-bytes)
  - [Save to disk](#save-to-disk)
  - [Download](#download)
  - [Stream](#stream)
- [Images](#images)
  - [Data URIs](#data-uris)
  - [Registered images](#registered-images)
  - [Remote images are never fetched](#remote-images-are-never-fetched)
- [Custom fonts](#custom-fonts)
- [Metadata](#metadata)
- [PDF/A](#pdfa)
- [Warnings](#warnings)
- [HTML size limit](#html-size-limit)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to turn HTML into a PDF. You hand the crate an HTML string, a view, or an HTML file, and it renders a PDF you can return, save, or send on.

The core pieces are:

- `Dompdf` in `src/dompdf.rs`: the factory you resolve from the container. It holds the configuration and makes fresh documents.
- `Document` in `src/dompdf.rs`: one PDF being built. You set its paper, images, fonts, and metadata, then render it.
- `PaperSize` and `Orientation` in `src/paper.rs`: the paper sizes and orientations a document accepts.
- `DocumentMetadata` in `src/dompdf.rs`: the title, author, subject, keywords, and creator written into the PDF.
- `DompdfConfig` in `src/config.rs`: the configuration section, read from the environment.
- `DompdfServiceProvider` in `src/provider.rs`: the provider that registers the `Dompdf` singleton.

The running example in this guide renders an invoice for Acme Corp, total $42.00. You render the `invoices.show` view with an invoice value, set A4 paper, and return the PDF as a download named `invoice.pdf`.

```rust
use rupirate::dompdf::{Dompdf, Orientation, PaperSize};

let pdf = app.resolve::<Dompdf>().await;
let mut document = pdf.load_view("invoices.show", invoice)?;
document.set_paper(PaperSize::A4, Orientation::Portrait);
return document.download("invoice.pdf");
```

The view looks like this, in `resources/views/invoices/show.html`:

```html
<!DOCTYPE html>
<html>
<head><title>Invoice</title></head>
<body>
<h1>Invoice for {{ name }}</h1>
<p>Total due: {{ total }}</p>
</body>
</html>
```

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["dompdf"] }
```

```bash
# Or with cargo:
cargo add rupirate --features dompdf
```

Examples use the facade paths (`rupirate::dompdf::`). If you installed the crate directly, use `rupirate_dompdf::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-dompdf = "0.2.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-dompdf = { path = "../rupirate-dompdf" }
```

Register the provider in your application setup:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::dompdf::DompdfServiceProvider);
})
```

No migration is needed. The crate stores no data.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

Resolve the `Dompdf` factory from the container and load HTML into a document:

```rust
use rupirate::dompdf::Dompdf;

let pdf = app.resolve::<Dompdf>().await;
let mut document = pdf.load_html("<h1>Invoice</h1><p>Thank you for your order.</p>");
let bytes = document.render()?;
```

`render` returns the PDF as bytes. The first four bytes are `%PDF-`.

`Dompdf` is a stateless factory. Each `load_html`, `load_view`, and `load_file` call returns a fresh `Document`, so two requests never share a document's paper, images, or metadata.

## Loading HTML

`Dompdf::load_html` in `src/dompdf.rs` takes any HTML string and returns a fresh `Document`:

```rust
let mut document = pdf.load_html("<h1>Invoice for Acme Corp</h1><p>Total due: $42.00</p>");
let bytes = document.render()?;
```

You can replace the HTML of a document you already hold with `Document::load_html`. It returns the document, so you can chain it:

```rust
document.load_html("<h1>Revised invoice</h1>");
let bytes = document.render()?;
```

The HTML is parsed by printpdf's HTML engine, which is built on kuchiki. It handles everyday HTML and CSS: headings, paragraphs, lists, tables, and inline styles. JavaScript never runs.

## Loading a view

`Dompdf::load_view` in `src/dompdf.rs` renders a MiniJinja view with your data and loads the result as HTML:

```rust
let mut document = pdf.load_view("invoices.show", invoice)?;
let bytes = document.render()?;
```

The `invoice` value is any serializable struct, for example:

```rust
use serde::Serialize;

#[derive(Serialize)]
struct InvoiceData {
    name: String,
    total: String,
}

let invoice = InvoiceData { name: "Acme Corp".to_string(), total: "$42.00".to_string() };
let mut document = pdf.load_view("invoices.show", invoice)?;
```

`load_view` needs an application context, because views resolve through the container. It works in a handler, a command, or a test. It returns an error when the view is missing or fails to render.

## Loading a file

`Dompdf::load_file` in `src/dompdf.rs` reads an HTML file from disk and loads it:

```rust
let mut document = pdf.load_file("invoices/2026-12-08-1.html")?;
let bytes = document.render()?;
```

It returns an error when the file cannot be read, including when the path does not exist.

`Document::load_file` does the same for a document you already hold, and returns the document for chaining:

```rust
document.load_file("invoices/2026-12-08-1.html")?;
let bytes = document.render()?;
```

> [!WARNING]
> Only load files your application trusts. The file's contents end up in the PDF, so a caller-controlled path can turn local file contents into a downloadable PDF.

## Paper and orientation

`Document::set_paper` in `src/dompdf.rs` sets the paper size and orientation for the next render:

```rust
document.set_paper(PaperSize::A4, Orientation::Landscape);
```

`Document::set_paper_by_name` takes the same names as the configuration:

```rust
document.set_paper_by_name("letter", "landscape");
```

An unknown paper name keeps the current size. An unknown orientation name falls back to portrait. The document starts with the configured defaults, `a4` and `portrait`.

### The paper sizes

`PaperSize` in `src/paper.rs` holds fourteen sizes. You parse a name with `PaperSize::from_name`, which is case-insensitive and returns `None` for unknown names.

| Name | Size in mm |
| --- | --- |
| `a0` | 841 x 1189 |
| `a1` | 594 x 841 |
| `a2` | 420 x 594 |
| `a3` | 297 x 420 |
| `a4` | 210 x 297 |
| `a5` | 148 x 210 |
| `a6` | 105 x 148 |
| `b4` | 250 x 353 |
| `b5` | 176 x 250 |
| `letter` | 215.9 x 279.4 |
| `legal` | 215.9 x 355.6 |
| `executive` | 184.15 x 266.7 |
| `folio` | 210 x 330 |
| `tabloid` | 279.4 x 431.8 |

`from_name` also accepts `us-letter` for letter, `us-legal` for legal, `us-executive` for executive, and `ledger` for tabloid. `PaperSize::name` returns the canonical name, and `dimensions_mm` returns the portrait width and height in millimetres.

### Orientation

`Orientation` in `src/paper.rs` has two values, `Portrait` and `Landscape`. Landscape swaps the width and height. You parse a name with `Orientation::from_name`, which is case-insensitive and returns `Portrait` for anything that is not `landscape`.

## Output

Every output method renders the document first, so call `render`, `output`, `save`, `download`, or `stream` once per document state. Rendering twice works, but it renders twice.

### Raw bytes

`Document::render` in `src/dompdf.rs` returns the PDF as a `Vec<u8>`:

```rust
let bytes = document.render()?;
```

`Document::output` is the same operation under the upstream name:

```rust
let bytes = document.output()?;
```

Use raw bytes when you store the PDF yourself, attach it to an email, or hand it to another service. The bytes start with `%PDF-`.

### Save to disk

`Document::save` in `src/dompdf.rs` renders the PDF and writes it to a path, creating parent directories when needed:

```rust
document.save("invoices/2026-12-08-1.pdf")?;
```

It returns an error when the render fails or the file cannot be written.

### Download

`Document::download` in `src/dompdf.rs` renders the PDF and returns a response with `Content-Disposition: attachment`, so the browser saves the file:

```rust
return document.download("invoice.pdf");
```

The response carries `content-type: application/pdf` and `content-disposition: attachment; filename="invoice.pdf"`.

The filename is sanitized before it reaches the header. Quotes, carriage returns, line feeds, and control characters are dropped, so a filename built from user data cannot break out of the header value. A filename that sanitizes to nothing becomes `document.pdf`.

### Stream

`Document::stream` in `src/dompdf.rs` renders the PDF and returns a response with `Content-Disposition: inline`, so the browser opens its PDF viewer:

```rust
return document.stream("invoice.pdf");
```

The filename is sanitized the same way as for downloads.

## Images

Images come from the HTML itself or from bytes your application registers. The renderer never fetches a URL, so there is no network call during a render.

### Data URIs

A base64 data-URI image in the HTML is embedded automatically:

```html
<img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==">
```

```rust
let mut document = pdf.load_html(html);
let bytes = document.render()?;
```

The data URI must start with `data:image/` and carry a `;base64,` marker. Other data URIs are skipped. Supported formats are PNG, JPEG, GIF, WebP, and BMP.

### Registered images

`Document::add_image` in `src/dompdf.rs` registers image bytes under the `src` your HTML uses:

```rust
let png = std::fs::read("assets/logo.png")?;
let mut document = pdf.load_html("<img src=\"logo.png\">");
document.add_image("logo.png", png);
let bytes = document.render()?;
```

A registered image wins over a data URI with the same `src`. Use this for logos and other assets that live on disk. The bytes are decoded at render time, and an image that cannot be decoded is skipped.

### Remote images are never fetched

An `<img>` with an `http(s)` source is skipped, and the render still succeeds:

```rust
let mut document = pdf.load_html("<img src=\"https://example.com/logo.png\"><p>Hi</p>");
let bytes = document.render()?;
```

The renderer has no HTTP client, so a remote image cannot trigger a server-side request, and a slow or unreachable host cannot stall a render. This matches upstream dompdf 3.x, where remote access is disabled by default. To include a remote image, fetch its bytes in your application and register them with `add_image`.

## Custom fonts

`Document::add_font` in `src/dompdf.rs` registers font bytes under a family name your CSS can use:

```rust
let ttf = std::fs::read("assets/InvoiceSans.ttf")?;
let mut document = pdf.load_html("<p style=\"font-family: InvoiceSans\">Hello</p>");
document.add_font("InvoiceSans", ttf);
let bytes = document.render()?;
```

The family name is matched exactly as written. The bytes must be a TTF or OTF font. A font registered under a name your CSS never uses is ignored.

The default font comes from the `DOMPDF_DEFAULT_FONT` setting. Without one, printpdf resolves a system font through fontconfig. You can override the default font for one document with `Document::set_default_font`:

```rust
document.set_default_font("Noto Sans");
```

The font is applied as a `body { font-family: ... }` rule inserted before any author styles, so a template's own `body` font-family wins. The font name is sanitized before injection: quotes, semicolons, braces, angle brackets, backslashes, and control characters are dropped, so a hostile font name cannot break out of the injected `<style>` element.

Whether fonts are embedded is controlled by `Document::set_font_embedding`, which defaults to the configured value. Embedded fonts make the PDF render the same everywhere. Disabling embedding makes smaller files.

## Metadata

`Document::set_metadata` in `src/dompdf.rs` writes metadata into the PDF info dictionary:

```rust
use rupirate::dompdf::DocumentMetadata;

document.set_metadata(
    DocumentMetadata::new()
        .title("Invoice for Acme Corp")
        .author("Acme Corp")
        .subject("Invoice")
        .keywords(["invoice", "acme"])
        .creator("Acme Billing"),
);
let bytes = document.render()?;
```

Every field is optional. A field you leave unset keeps whatever the renderer already set. The HTML `<title>` becomes the document title when you set no title here. Keywords are stored comma-separated.

## PDF/A

`Document::set_pdf_a` in `src/dompdf.rs` marks the PDF as PDF/A-3:

```rust
document.set_pdf_a(true);
let bytes = document.render()?;
```

The file carries an ICC output intent and XMP metadata with the `PDF/A-3:2012` identifier. Fonts are embedded when font embedding is on, which it is by default.

> [!WARNING]
> This is a marking, not a validated claim. No conformance checker has been run against the output, so verify with a validator before promising archival compliance to anyone.

## Warnings

`Document::warnings` in `src/dompdf.rs` returns the warnings printpdf reported for the last render, as strings:

```rust
let bytes = document.render()?;
for warning in document.warnings() {
    println!("{warning}");
}
```

Warnings cover things like an image that could not be decoded. A missing remote image produces no warning, because the renderer never attempts the fetch.

`Document::set_warnings` controls whether warnings are kept:

```rust
document.set_warnings(false);
```

With warnings off, `warnings()` returns an empty list after a render. Warnings are on by default.

## HTML size limit

`render` rejects HTML larger than the configured maximum, so one huge request cannot exhaust memory:

```rust
document.set_max_html_bytes(1_000_000);
let bytes = document.render()?;
```

The per-document limit overrides the configured `DOMPDF_MAX_HTML_BYTES`. A limit of `0` disables the check. The default limit is 10,000,000 bytes. The limit counts the HTML string, including any base64 image data inside it.

## Configuration

`DompdfConfig` in `src/config.rs` reads its values from the environment when the provider registers. You can override the section in `src/config/` like any other config section.

| Setting | Env | Default |
| --- | --- | --- |
| Default paper size | `DOMPDF_PAPER` | `a4` |
| Default orientation | `DOMPDF_ORIENTATION` | `portrait` |
| Default font family | `DOMPDF_DEFAULT_FONT` | _(empty: printpdf's default)_ |
| Embed fonts | `DOMPDF_FONT_EMBEDDING` | `true` |
| Max HTML bytes | `DOMPDF_MAX_HTML_BYTES` | `10000000` |

The default paper name accepts any name `PaperSize::from_name` accepts. An unknown name falls back to A4. The default orientation accepts `portrait` or `landscape`, and anything else falls back to portrait.

Per-document settings override the configuration for that document only: `set_paper`, `set_paper_by_name`, `set_default_font`, `set_font_embedding`, and `set_max_html_bytes`.

## Limitations

- printpdf's HTML engine covers everyday HTML and CSS: headings, paragraphs, lists, tables, and inline styles. JavaScript does not run, and flexbox, grid, and absolute positioning render approximately or not at all. For browser-exact rendering, use the Chrome-based PDF package instead.
- Images support PNG, JPEG, GIF, WebP, and BMP only. TIFF, TGA, HDR, and other formats are not enabled. Remote images are never fetched.
- `set_pdf_a` marks the file PDF/A-3, but no conformance checker has validated the output.
- There is no headers, footers, or page-numbers API. The printpdf HTML engine has no page-script hook for them, so running headers and `Page X of Y` footers cannot be built on it.
- There is no generic `setOption`. Upstream options such as dpi, `enable_php`, chroot, and font cache directories have no equivalent in printpdf, which exposes font embedding, page size, and image optimization only. The knobs that do exist have dedicated setters: `set_font_embedding`, `set_paper`, and `set_default_font`.
- PDF text uses system fonts resolved through fontconfig, so the exact look depends on the fonts installed where the app runs. Register the fonts you need with `add_font` when the look must be identical everywhere.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-dompdf/LICENSE).
