# rupirate-dompdf

PDFs from HTML for Laravel Rust, rendered with no browser and no Chrome.

Render an invoice, a report, or any HTML page to PDF bytes, save it to disk, or return it as a download or an inline stream. It is inspired by `barryvdh/laravel-dompdf` for Laravel PHP, rebuilt natively in Rust on the printpdf HTML engine. It is not affiliated with barryvdh, dompdf, or Laravel.

## Features

- Load HTML, a MiniJinja view, or an HTML file, and render it to PDF bytes.
- Fourteen paper sizes from A0 to Tabloid, in portrait or landscape.
- Outputs: raw bytes, save to disk, download, or inline stream.
- Images from base64 data URIs and from bytes you register; remote images are never fetched.
- Custom fonts registered by family name, from TTF or OTF bytes.
- PDF metadata (title, author, subject, keywords, creator) and PDF/A-3 marking.
- A warnings toggle and a configurable HTML size limit, with sanitized download filenames.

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

```toml
# Or install the crate directly:
[dependencies]
rupirate-dompdf = "0.2.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-dompdf = { path = "../rupirate-dompdf" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::dompdf::DompdfServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::dompdf::{Dompdf, DocumentMetadata, Orientation, PaperSize};

let pdf = app.resolve::<Dompdf>().await;
let mut document = pdf.load_view("invoices.show", invoice)?;
document.set_paper(PaperSize::A4, Orientation::Portrait);
document.set_metadata(DocumentMetadata::new().title("Invoice for Acme Corp"));
return document.download("invoice.pdf");
```

Or render a plain HTML string:

```rust
let pdf = app.resolve::<Dompdf>().await;
let mut document = pdf.load_html("<h1>Invoice</h1><p>Thank you for your order.</p>");
let bytes = document.render()?;
```

## Configuration

| Setting | Env | Default |
| --- | --- | --- |
| Default paper size | `DOMPDF_PAPER` | `a4` |
| Default orientation | `DOMPDF_ORIENTATION` | `portrait` |
| Default font family | `DOMPDF_DEFAULT_FONT` | _(empty)_ |
| Embed fonts | `DOMPDF_FONT_EMBEDDING` | `true` |
| Max HTML bytes | `DOMPDF_MAX_HTML_BYTES` | `10000000` |

## Documentation

Full guide: [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-dompdf/DOCUMENTATION.md).

## Limitations

- printpdf's HTML engine covers everyday HTML and CSS (headings, paragraphs, tables, inline styles). JavaScript does not run, and flexbox, grid, and absolute positioning render approximately or not at all. For browser-exact rendering, use the Chrome-based PDF package instead.
- Images support PNG, JPEG, GIF, WebP, and BMP only, and remote images are never fetched. Register their bytes with `add_image` instead.
- `set_pdf_a` marks the file PDF/A-3 with an ICC output intent and XMP metadata, but no conformance checker has validated the output.
- There is no headers, footers, or page-numbers API: the printpdf HTML engine has no page-script hook for them.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-dompdf/LICENSE).
