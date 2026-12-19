# rupirate-codes

[![crates.io](https://img.shields.io/crates/v/rupirate-codes.svg)](https://crates.io/crates/rupirate-codes)
[![downloads](https://img.shields.io/crates/d/rupirate-codes.svg)](https://crates.io/crates/rupirate-codes)
[![license](https://img.shields.io/crates/l/rupirate-codes.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-codes/LICENSE)
[![docs.rs](https://docs.rs/rupirate-codes/badge.svg)](https://docs.rs/rupirate-codes)

QR codes and 1D barcodes as SVG and PNG for Laravel Rust, with signed image URLs. You generate QR codes and the common 1D barcodes (Code 128, Code 39, EAN-13, EAN-8, UPC-A, Interleaved 2 of 5, and Codabar) in code, or serve them from a signed image URL your pages and emails can reference. Sizes, margins, and content lengths are capped, and colors are validated values, so a hostile payload gets an error, not an unbounded image or an injected document.

## Features

- QR codes with error correction levels, size, quiet-zone margin, colors or transparency, and a center logo overlay at Quartile or High correction.
- Payload constructors for Wi-Fi join codes (including hidden networks), contact cards, email, phone, SMS, and geo codes, with the field escaping each format needs.
- Seven barcode symbologies with check digits computed and verified for EAN-13, EAN-8, and UPC-A, and human-readable text under the bars in SVG.
- Colors as validated values, so a color from user input cannot inject markup into the SVG, and barcode text is XML-escaped.
- An optional signed image route: HMAC-signed URLs only, size capped by config, off by default and refusing to boot without a signing key.
- Bounded everything: content length, output size, margin, and logo dimensions are capped, and foreground and background must contrast enough to scan.
- Errors that describe the rule broken and never echo the content, because a QR payload can be a Wi-Fi password.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["codes"] }
```

```bash
# Or with cargo:
cargo add rupirate --features codes
```

Or install the crate directly:

```toml
[dependencies]
rupirate-codes = "0.1.1"
```

Examples use the facade paths (`rupirate::codes::...`). If you installed the crate directly, use `rupirate_codes::...` instead.

Generating codes in code needs no provider and no configuration. Register the provider only when you want the signed image route:

```rust
use laravel::Application;
use rupirate::codes::CodesServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(CodesServiceProvider);
    });
}
```

## Quick Start

This example is a shop: a QR code for a ticket page, a Wi-Fi join code for the counter, and an EAN-13 barcode for a product. Each renders as an SVG string you can inline in a page:

```rust
use rupirate::codes::{Barcode, CodesError, QrCode, Symbology};

fn shop_codes() -> Result<(), CodesError> {
    let ticket = QrCode::new("https://example.com/tickets/1042").size(256).to_svg()?;
    let wifi = QrCode::wifi("ShopNet", "correct horse", true).to_svg()?;
    let product = Barcode::new(Symbology::Ean13, "590123412345").to_svg()?;

    assert!(ticket.contains("<svg"));
    assert!(wifi.contains("<svg"));
    assert!(product.contains("5901234123457"));
    Ok(())
}
```

The EAN-13 check digit is appended for you, and the human-readable text under the bars shows the full number. Use `to_png()` instead for PNG bytes.

To serve codes by URL, you enable the signed route and sign each URL in your code:

```bash
CODES_ROUTE_ENABLED=true
CODES_SIGNING_KEY=a-long-random-secret
```

```rust
use rupirate::codes::{CodeRequest, CodeSigner, CodesError};

fn ticket_url() -> Result<String, CodesError> {
    let signer = CodeSigner::new("a-long-random-secret")?;
    Ok(signer.url("/codes/image", &CodeRequest::qr("https://example.com/tickets/1042", "svg", 256)))
}
```

The route verifies the signature before generating anything, so the endpoint cannot be used as an open code generator.

## Configuration

Generating in code needs no configuration. These settings govern only the signed image route:

| Env var | Default | Description |
|---|---|---|
| `CODES_ROUTE_ENABLED` | `false` | Register the signed image route. |
| `CODES_ROUTE_PATH` | `/codes/image` | Path the route answers on. |
| `CODES_SIGNING_KEY` | empty | HMAC key for image URLs. Required, at least 16 bytes, when the route is enabled. |
| `CODES_MAX_SIZE` | `1024` | Largest image size in pixels the route will serve. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-codes/DOCUMENTATION.md) for the full guide: payloads, error correction, logo overlays, every symbology and its content rules, colors, the signed route, and the API reference.

## Limitations

- Human-readable barcode text renders in SVG only. A PNG is bars only, so print the content beside it when a person must read it.
- A QR logo is raw RGBA pixels you supply. There is no image decoding in this package, and no merge of an image file by path.
- There is no 2D symbology beyond QR (no Data Matrix or PDF417), and no code reading or decoding.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-codes/LICENSE).
