# Codes

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [QR Codes](#qr-codes)
  - [Payloads](#payloads)
  - [Error Correction](#error-correction)
  - [Logo Overlay](#logo-overlay)
- [Barcodes](#barcodes)
  - [Symbologies](#symbologies)
  - [Check Digits](#check-digits)
- [Colors](#colors)
- [Signed Image URLs](#signed-image-urls)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

This package generates QR codes and 1D barcodes as SVG or PNG. `QrCode` in `src/qr.rs` is the QR builder and `Barcode` in `src/barcode.rs` is the barcode builder; they are separate classes for separate concepts, sharing the rendering in `src/render.rs`, the PNG encoder in `src/png.rs`, and the `Color` value in `src/color.rs`. The signed image route lives in `src/http.rs`, its signer in `src/signed.rs`, and its configuration in `src/config.rs`.

The QR encoding itself (version selection, Reed-Solomon, masking) is the `qrcode` crate, and the 1D symbology encodings are the `barcoders` crate. This package renders their module and bar patterns itself, which is what keeps colors, margins, logos, escaping, and output caps under its control.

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
[dependencies]
rupirate-codes = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-codes = { path = "../rupirate-codes" }
```

You register the provider only when you want the signed image route. Generating codes in code works without it:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::codes::CodesServiceProvider);
})
```

## Getting Started

You build a code and render it. `to_svg` returns an SVG document string you can inline in a page, and `to_png` returns PNG bytes:

```rust
use rupirate::codes::{Barcode, QrCode, Symbology};

let qr_svg = QrCode::new("https://example.com").size(256).to_svg()?;
let qr_png = QrCode::new("https://example.com").size(256).to_png()?;
let barcode_svg = Barcode::new(Symbology::Ean13, "590123412345").to_svg()?;
```

Sizes are targets. Modules and bar units scale by a whole number of pixels, so the PNG output is the largest whole-module size that fits the target and never a blurred fraction. When the target is smaller than one pixel per module or bar unit, the PNG comes out at one pixel per unit instead, larger than the target, because a fraction of a pixel per module does not scan. An SVG carries the target as its width and height and scales freely from there.

Every builder validates before it renders: content length, size between 16 and 4096 pixels, margin at most 64 modules, and enough contrast between foreground and background for a scanner to read. A violation is a `CodesError` describing the rule, never echoing the content, because a QR payload can be a Wi-Fi password.

## QR Codes

`QrCode::new` takes arbitrary content: a URL, text, or a payload you built yourself. Content is capped at 4096 bytes, and content too long for a version-40 code at the chosen error correction level is refused with that reason.

```rust
use rupirate::codes::{Color, QrCode};

let svg = QrCode::new("https://example.com/tickets/1042")
    .size(320)
    .margin(2)
    .colors(Color::parse("#1a1a2e")?, Color::WHITE)
    .to_svg()?;
```

The margin is the quiet zone in modules, 4 by default. Scanners need a quiet zone; set `margin(0)` only when the surface around the code already provides one. `transparent(foreground)` renders on a transparent background instead of a colored one, and skips the contrast check because the surface behind the code is yours.

`modules()` returns the dark-module grid without margin, for rendering somewhere this package does not, such as a terminal or a PDF.

### Payloads

The payload constructors build the de facto formats phones understand, with the escaping each format needs:

```rust
use rupirate::codes::QrCode;

let wifi = QrCode::wifi("HomeNet", "correct horse", true);
let hidden = QrCode::wifi_hidden("HomeNet", "correct horse", true);
let contact = QrCode::contact("Ada Lovelace", "+15550102030", "ada@example.com");
let email = QrCode::email("ada@example.com", "Hello", "See you at six.");
let phone = QrCode::phone("+1 555 010 2030");
let sms = QrCode::sms("+1 555 010 2030", "On my way");
let geo = QrCode::geo(51.5074, -0.1278)?;
```

A Wi-Fi code offers to join the network when scanned. The SSID and password are backslash-escaped for the `WIFI:` format, so a password containing `;` or `:` cannot break out of its field and change the network the phone joins. An empty password makes an open-network code, and `wifi_hidden` marks a network that does not broadcast its SSID. The contact card is a MECARD payload with the same field escaping. The email subject and body are percent-encoded into the `mailto:` URL, phone numbers keep only dialable characters, and `geo` refuses coordinates outside their ranges.

### Error Correction

`error_correction` sets how much damage the code can take and still scan:

| Level | Damage tolerated | Use it for |
|---|---|---|
| `Low` | About 7% | Clean screens, short content |
| `Medium` | About 15% | The default |
| `Quartile` | About 25% | Print, and logo overlays |
| `High` | About 30% | Harsh surfaces, and logo overlays |

Higher levels make a denser code for the same content, so the same text at `High` needs a bigger print size to scan as reliably.

### Logo Overlay

`logo` overlays an image in the center of the code, covering about a fifth of its width. The logo is raw RGBA pixels in a `LogoImage`; decoding a PNG or JPEG logo is your job, with the image or medialibrary packages.

```rust
use rupirate::codes::{ErrorCorrection, LogoImage, QrCode};

let logo = LogoImage::new(width, height, rgba_pixels)?;
let png = QrCode::new("https://example.com")
    .error_correction(ErrorCorrection::High)
    .logo(logo)
    .to_png()?;
```

The error correction must be `Quartile` or `High`. The logo destroys the modules under it, and only those levels carry enough redundancy to scan anyway, so a logo at `Low` or `Medium` is an error rather than an unscannable code. In PNG output the logo is composited over a cleared center square; in SVG it is embedded as a PNG data URI over the same square. Logo dimensions are capped at 1024 pixels, and the pixel buffer must match them exactly.

## Barcodes

`Barcode::new` takes a `Symbology` and content. `Barcode::code128` and `Barcode::ean13` are shortcuts for the two most common. Width, height, margin, and colors work as they do for QR codes, with the margin in bar units:

```rust
use rupirate::codes::{Barcode, Symbology};

let svg = Barcode::code128("ORDER-1042").width(320).height(90).to_svg()?;
let png = Barcode::new(Symbology::Code39, "ASSET-77").to_png()?;
```

The human-readable text under the bars shows the encoded content, check digit included, and `show_text(false)` hides it. The text renders in SVG only; a PNG is bars only, so you print the content beside a PNG when a person must read it. The text is XML-escaped before it reaches the SVG, whatever the content carries.

`bars()` returns the bar pattern without quiet zones, and `encoded_content()` returns the content as encoded, after normalization.

### Symbologies

| Symbology | Content | Notes |
|---|---|---|
| `Code128` | Printable ASCII | Subset C packs digit pairs, subset B covers the rest |
| `Code39` | Uppercase, digits, `- . $ / + %`, space | Lowercase is uppercased; `checksum(true)` appends the modulo-43 character |
| `Ean13` | 12 or 13 digits | Check digit appended or verified |
| `Ean8` | 7 or 8 digits | Check digit appended or verified |
| `UpcA` | 11 or 12 digits | Check digit appended or verified |
| `Itf` | Digits | An odd count is padded with a leading zero |
| `Codabar` | Digits and `- $ : / . +` | Must start and end with a guard letter `A` to `D` |

Content is capped at 256 characters. A character the symbology cannot encode is an error naming the rule, not a silently altered barcode.

### Check Digits

The retail symbologies carry a GS1 modulo-10 check digit. You pass the data digits alone and the check digit is appended, or pass the full number and the check digit is verified:

```rust
use rupirate::codes::Barcode;

let appended = Barcode::ean13("590123412345").encoded_content()?;
// appended is "5901234123457"
let verified = Barcode::ean13("5901234123457").encoded_content()?;
let refused = Barcode::ean13("5901234123450").encoded_content();
// refused is an error: the check digit does not match
```

A wrong check digit is refused rather than corrected, because a mistyped product number should fail loudly at generation time, not at the till.

## Colors

`Color` is a value: `Color::rgb`, `Color::rgba`, the `BLACK` and `WHITE` constants, or `Color::parse` for `#rgb`, `#rrggbb`, and `#rrggbbaa` strings.

```rust
use rupirate::codes::{Color, QrCode};

let brand = Color::parse("#0f4c81")?;
let svg = QrCode::new("https://example.com").colors(brand, Color::WHITE).to_svg()?;
```

Parsing accepts hex and nothing else: no named colors, no `rgb()` functions, and no string carrying markup. The SVG only ever contains hex this type formatted itself, so a color from user input cannot inject a document into your page. Foreground and background must differ in luminance by at least 0.15, or generation fails: a code a scanner cannot read is a bug you want at build time. Colors must also be opaque, because a translucent module color composites over whatever is behind the image; use `transparent(foreground)` when the background itself should be transparent.

## Signed Image URLs

Generating in code covers most uses. When a page or email needs to reference a code by URL, the signed route serves it: your application signs a `CodeRequest` with `CodeSigner`, and the route verifies the signature before generating anything.

You enable the route and set the key:

```bash
CODES_ROUTE_ENABLED=true
CODES_SIGNING_KEY=a-long-random-secret
```

You sign URLs where you render pages:

```rust
use rupirate::codes::{CodeRequest, CodeSigner, Symbology};

let signer = CodeSigner::new("a-long-random-secret")?;
let qr_url = signer.url("/codes/image", &CodeRequest::qr("https://example.com", "svg", 256));
let barcode_url = signer.url(
    "/codes/image",
    &CodeRequest::barcode(Symbology::Ean13, "590123412345", "png", 300),
);
```

The signature is HMAC-SHA256 over every field (kind, data, format, size), compared in constant time. Changing any field in the URL answers `403` and generates nothing, so the endpoint cannot be used as an open generator for arbitrary content or sizes. The served size is also capped by `CODES_MAX_SIZE` whatever a signed URL asks for, and responses carry `nosniff` and immutable cache headers, since a signed URL's image never changes.

> [!WARNING]
> The route is off by default, and enabling it without a signing key of at least 16 bytes refuses to boot. Keep the key secret and rotate it like any other credential; rotating it invalidates outstanding URLs.

## Configuration

Generating in code needs no configuration. The `CodesConfig` section in `src/config.rs` governs only the signed route:

| Env | Default | Meaning |
|---|---|---|
| `CODES_ROUTE_ENABLED` | `false` | Register the signed image route |
| `CODES_ROUTE_PATH` | `/codes/image` | Path the route answers on |
| `CODES_SIGNING_KEY` | _(empty)_ | HMAC key for image URLs, required when the route is enabled |
| `CODES_MAX_SIZE` | `1024` | Largest image size in pixels the route will serve |

The path must be a plain absolute path with no parameters or wildcards, and the maximum size must be between 16 and 4096. Both are validated at boot when the route is enabled.

## Limitations

- Human-readable barcode text renders in SVG only. PNG barcodes are bars only.
- A QR logo is raw RGBA pixels. There is no image decoding in this package, and no merge of an image file by path as upstream simple-qrcode offers.
- Code 128 chooses subset C for all-digit content and subset B otherwise; it does not switch subsets mid-string for mixed content, so a long digit run inside text encodes less compactly than it could.
- There is no 2D symbology beyond QR (no Data Matrix, PDF417, or Aztec), no GS1 application-identifier parsing for Code 128, and no code reading or decoding.

## License

MIT
