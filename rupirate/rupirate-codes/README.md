# rupirate-codes

QR codes and 1D barcodes as SVG and PNG for Laravel Rust, with signed image URLs.

Laravel Rust has no code generation at all. This package generates QR codes and the common 1D barcodes (Code 128, Code 39, EAN-13, EAN-8, UPC-A, Interleaved 2 of 5, and Codabar) in code, or serves them from a signed image URL your pages and emails can reference. It is a port of `simplesoftwareio/simple-qrcode` and `milon/barcode` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with those projects or Laravel.

## Features

- QR codes with error correction levels, size, quiet-zone margin, colors or transparency, and a center logo overlay at Quartile or High correction.
- Payload constructors for Wi-Fi join codes (including hidden networks), contact cards, email, phone, SMS, and geo codes, with the field escaping each format needs.
- Seven barcode symbologies with check digits computed and verified for EAN-13, EAN-8, and UPC-A, and human-readable text under the bars in SVG.
- Colors as validated values, so a color from user input cannot inject markup into the SVG, and barcode text is XML-escaped.
- An optional signed image route: HMAC-signed URLs only, size capped by config, off by default and refusing to boot without a signing key.
- Bounded everything: content length, output size, margin, and logo dimensions are capped, and foreground and background must contrast enough to scan.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["codes"] }
```

```bash
# Or with cargo:
cargo add rupirate --features codes
```

Examples use the facade paths (`rupirate::codes::`). If you installed the crate directly, use `rupirate_codes::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-codes = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-codes = { path = "../rupirate-codes" }
```

Register the provider (needed only for the signed image route; generating in code works without it):

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::codes::CodesServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

Generate a QR code and a barcode as SVG strings you can inline in a page:

```rust
use rupirate::codes::{Barcode, QrCode, Symbology};

let qr = QrCode::new("https://example.com").size(256).to_svg()?;
let wifi = QrCode::wifi("HomeNet", "correct horse", true).to_svg()?;
let barcode = Barcode::new(Symbology::Ean13, "590123412345").to_svg()?;
```

The EAN-13 check digit is appended for you, and the human-readable text under the bars shows the full number. Use `to_png()` instead for PNG bytes.

To serve codes by URL, enable the signed route and sign each URL in your code:

```bash
CODES_ROUTE_ENABLED=true
CODES_SIGNING_KEY=a-long-random-secret
```

```rust
use rupirate::codes::{CodeRequest, CodeSigner};

let signer = CodeSigner::new("a-long-random-secret")?;
let url = signer.url("/codes/image", &CodeRequest::qr("https://example.com", "svg", 256));
```

## Configuration

Generating in code needs no configuration. These settings govern the signed image route:

| Env | Default | Meaning |
|---|---|---|
| `CODES_ROUTE_ENABLED` | `false` | Register the signed image route |
| `CODES_ROUTE_PATH` | `/codes/image` | Path the route answers on |
| `CODES_SIGNING_KEY` | _(empty)_ | HMAC key for image URLs, required when the route is enabled |
| `CODES_MAX_SIZE` | `1024` | Largest image size in pixels the route will serve |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-codes/DOCUMENTATION.md) for the full guide: every symbology and its content rules, logo overlays, colors, and the signed route.

## Limitations

- Human-readable barcode text renders in SVG only. A PNG is bars only, so print the content beside it when a person must read it.
- A QR logo is raw RGBA pixels you supply. Decoding a PNG or JPEG logo is your job, with the image or medialibrary packages.
- There is no 2D symbology beyond QR (no Data Matrix or PDF417), and no code reading or decoding.

## License

MIT
