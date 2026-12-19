# rupirate-codes

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
  - [Sizes](#sizes)
  - [Validation](#validation)
- [QR Codes](#qr-codes)
  - [Payloads](#payloads)
  - [Error correction](#error-correction)
  - [Margin and transparency](#margin-and-transparency)
  - [Logo overlay](#logo-overlay)
  - [The module grid](#the-module-grid)
- [Barcodes](#barcodes)
  - [Symbologies](#symbologies)
  - [Check digits](#check-digits)
  - [Text under the bars](#text-under-the-bars)
- [Colors](#colors)
- [Signed Image URLs](#signed-image-urls)
  - [Enabling the route](#enabling-the-route)
  - [Signing URLs](#signing-urls)
  - [What the route answers](#what-the-route-answers)
- [Error Handling](#error-handling)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [QrCode](#qrcode)
  - [Barcode and Symbology](#barcode-and-symbology)
  - [Color, LogoImage, and signing](#color-logoimage-and-signing)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-codes` generates QR codes and 1D barcodes as SVG or PNG for your Laravel Rust app. `QrCode` in `src/qr.rs` is the QR builder and `Barcode` in `src/barcode.rs` is the barcode builder. They are separate classes for separate concepts, sharing the rendering in `src/render.rs`, the PNG encoder in `src/png.rs`, and the `Color` value in `src/color.rs`. The signed image route lives in `src/http.rs`, its signer in `src/signed.rs`, and its configuration in `src/config.rs`.

The pieces, one concept per type:

- `QrCode` builds QR codes, with payload constructors for Wi-Fi, contact, email, phone, SMS, and geo codes, error correction, colors, margin, and a center logo overlay.
- `Barcode` and `Symbology` build 1D barcodes, with check digits computed and verified for the retail symbologies.
- `Color` is a color value, parsed from hex and formatted by the type itself, so a color from user input cannot inject markup into the SVG.
- `LogoImage` holds raw RGBA pixels for a QR logo overlay.
- `CodeSigner` and `CodeRequest` sign image URLs for the optional route, so the endpoint serves only codes your application signed.
- `CodesError` describes the rule broken and never echoes the content.

Sizes, margins, and content lengths are capped, foreground and background must contrast enough to scan, and human-readable barcode text is XML-escaped. A hostile payload gets an error, not an unbounded image or an injected document.

This guide uses one example throughout: a shop. It prints a QR code for a ticket page, a Wi-Fi join code for the counter, and an EAN-13 barcode for a product. Swap in your own content. The builders stay the same.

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

Examples in this guide use the facade paths (`rupirate::codes::...`). If you installed the crate directly, use `rupirate_codes::...` instead. Everything else is identical.

Generating codes in code needs no provider and no configuration. You register the provider only when you want the signed image route. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::codes::CodesServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(CodesServiceProvider);
    });
}
```

The provider discovers the `CodesConfig` section from the environment, registers the signed image route when `CODES_ROUTE_ENABLED` is true, and validates the section at boot, so enabling the route without a signing key fails startup instead of serving an open code generator. There are no migrations.

## Getting Started

You build a code and render it. `to_svg` returns an SVG document string you can inline in a page, and `to_png` returns PNG bytes:

```rust
use rupirate::codes::{Barcode, CodesError, QrCode, Symbology};

fn first_codes() -> Result<(), CodesError> {
    let ticket_svg = QrCode::new("https://example.com/tickets/1042").size(256).to_svg()?;
    let ticket_png = QrCode::new("https://example.com/tickets/1042").size(256).to_png()?;
    let product_svg = Barcode::new(Symbology::Ean13, "590123412345").to_svg()?;

    assert!(ticket_svg.contains("<svg"));
    assert!(ticket_png.starts_with(b"\x89PNG"));
    assert!(product_svg.contains("5901234123457"));
    Ok(())
}
```

The defaults are a 256 pixel QR code with a margin of 4 modules, and a 300 by 80 pixel barcode with a margin of 10 bar units, both black on white.

### Sizes

Sizes are targets. Modules and bar units scale by a whole number of pixels, so the PNG output is the largest whole-module size that fits the target and never a blurred fraction. When the target is smaller than one pixel per module or bar unit, the PNG comes out at one pixel per unit instead, larger than the target, because a fraction of a pixel per module does not scan. An SVG carries the target as its width and height and scales freely from there.

### Validation

Every builder validates before it renders:

- QR content is capped at 4096 bytes (`MAX_QR_BYTES`), and barcode content at 256 characters (`MAX_BARCODE_CHARS`).
- Output size is between 16 and 4096 pixels, and margin is at most 64 modules or bar units.
- Foreground and background must contrast enough for a scanner to read, and both must be opaque.
- A character the symbology cannot encode, or a wrong check digit, is refused.

A violation is a `CodesError` describing the rule. It never echoes the content, because a QR payload can be a Wi-Fi password.

## QR Codes

`QrCode::new` takes arbitrary content: a URL, text, or a payload you built yourself. Content too long for a version-40 code at the chosen error correction level is refused with that reason:

```rust
use rupirate::codes::{CodesError, Color, QrCode};

fn ticket_code() -> Result<String, CodesError> {
    QrCode::new("https://example.com/tickets/1042")
        .size(320)
        .margin(2)
        .colors(Color::parse("#1a1a2e")?, Color::WHITE)
        .to_svg()
}
```

`content()` reads the payload back, which is handy for asserting what a payload constructor built.

### Payloads

The payload constructors build the de facto formats phones understand, with the escaping each format needs:

```rust
use rupirate::codes::{CodesError, QrCode};

fn payload_codes() -> Result<(), CodesError> {
    let wifi = QrCode::wifi("ShopNet", "correct horse", true);
    let hidden = QrCode::wifi_hidden("ShopNet", "correct horse", true);
    let contact = QrCode::contact("Ada Lovelace", "+15550102030", "ada@example.com");
    let email = QrCode::email("ada@example.com", "Hello", "See you at six.");
    let phone = QrCode::phone("+1 555 010 2030");
    let sms = QrCode::sms("+1 555 010 2030", "On my way");
    let geo = QrCode::geo(51.5074, -0.1278)?;

    for code in [wifi, hidden, contact, email, phone, sms, geo] {
        assert!(code.to_svg()?.contains("<svg"));
    }
    Ok(())
}
```

A Wi-Fi code offers to join the network when scanned. The third argument says whether the network uses WPA. The SSID and password are backslash-escaped for the `WIFI:` format, so a password containing `;` or `:` cannot break out of its field and change the network the phone joins. An empty password makes an open-network code, and `wifi_hidden` marks a network that does not broadcast its SSID.

The contact card is a MECARD payload with the same field escaping. The email subject and body are percent-encoded into the `mailto:` URL. Phone numbers keep only dialable characters, so the spaces in `+1 555 010 2030` do not reach the code. `geo` refuses coordinates outside their ranges: latitude beyond 90 or longitude beyond 180 is an error, not a code pointing nowhere.

### Error correction

`error_correction` sets how much damage the code can take and still scan:

| Level | Damage tolerated | Use it for |
|---|---|---|
| `Low` | About 7% | Clean screens, short content. |
| `Medium` | About 15% | The default. |
| `Quartile` | About 25% | Print, and logo overlays. |
| `High` | About 30% | Harsh surfaces, and logo overlays. |

```rust
use rupirate::codes::{CodesError, ErrorCorrection, QrCode};

fn printed_code() -> Result<String, CodesError> {
    QrCode::new("https://example.com/tickets/1042")
        .error_correction(ErrorCorrection::Quartile)
        .size(512)
        .to_svg()
}
```

Higher levels make a denser code for the same content, so the same text at `High` needs a bigger print size to scan as reliably.

### Margin and transparency

The margin is the quiet zone in modules, 4 by default. Scanners need a quiet zone. Set `margin(0)` only when the surface around the code already provides one. `transparent(foreground)` renders on a transparent background instead of a colored one, and skips the contrast check because the surface behind the code is yours:

```rust
use rupirate::codes::{CodesError, Color, QrCode};

fn code_on_brand_color() -> Result<String, CodesError> {
    QrCode::new("https://example.com/tickets/1042")
        .transparent(Color::WHITE)
        .to_svg()
}
```

### Logo overlay

`logo` overlays an image in the center of the code, covering about a fifth of its width. The logo is raw RGBA pixels in a `LogoImage`. Decoding a PNG or JPEG logo is your job, with your image tooling of choice:

```rust
use rupirate::codes::{CodesError, ErrorCorrection, LogoImage, QrCode};

fn logo_code() -> Result<Vec<u8>, CodesError> {
    // A 2 by 2 opaque red logo, as raw RGBA pixels.
    let rgba = vec![255, 0, 0, 255].repeat(4);
    let logo = LogoImage::new(2, 2, rgba)?;

    QrCode::new("https://example.com/tickets/1042")
        .error_correction(ErrorCorrection::High)
        .logo(logo)
        .to_png()
}
```

The error correction must be `Quartile` or `High`. The logo destroys the modules under it, and only those levels carry enough redundancy to scan anyway, so a logo at `Low` or `Medium` is an error rather than an unscannable code. In PNG output the logo is composited over a cleared center square. In SVG it is embedded as a PNG data URI over the same square. Logo dimensions are capped at 1024 pixels (`MAX_LOGO_SIZE`), and the pixel buffer must match them exactly: `width * height * 4` bytes.

### The module grid

`modules()` returns the dark-module grid without margin, for rendering somewhere this package does not, such as a terminal or a PDF:

```rust
use rupirate::codes::{CodesError, QrCode};

fn terminal_code() -> Result<String, CodesError> {
    let modules = QrCode::new("https://example.com/tickets/1042").modules()?;
    let mut out = String::new();
    for row in &modules {
        for dark in row {
            out.push_str(if *dark { "██" } else { "  " });
        }
        out.push('\n');
    }
    Ok(out)
}
```

## Barcodes

`Barcode::new` takes a `Symbology` and content. `Barcode::code128` and `Barcode::ean13` are shortcuts for the two most common. Width, height, margin, and colors work as they do for QR codes, with the margin in bar units:

```rust
use rupirate::codes::{Barcode, CodesError, Symbology};

fn shop_barcodes() -> Result<(), CodesError> {
    let order = Barcode::code128("ORDER-1042").width(320).height(90).to_svg()?;
    let asset = Barcode::new(Symbology::Code39, "ASSET-77").to_png()?;

    assert!(order.contains("ORDER-1042"));
    assert!(asset.starts_with(b"\x89PNG"));
    Ok(())
}
```

`content()` reads the content back as you passed it. `encoded_content()` returns the content as encoded, after normalization: uppercasing for Code 39, padding for ITF, and the check digit for the retail symbologies. `bars()` returns the bar pattern without quiet zones, for rendering somewhere this package does not.

### Symbologies

| Symbology | Content | Notes |
|---|---|---|
| `Code128` | Printable ASCII | Subset C packs digit pairs, subset B covers the rest. |
| `Code39` | Uppercase, digits, `- . $ / + %`, space | Lowercase is uppercased. `checksum(true)` appends the modulo-43 character. |
| `Ean13` | 12 or 13 digits | Check digit appended or verified. |
| `Ean8` | 7 or 8 digits | Check digit appended or verified. |
| `UpcA` | 11 or 12 digits | Check digit appended or verified. |
| `Itf` | Digits | An odd count is padded with a leading zero. |
| `Codabar` | Digits and `- $ : / . +` | Must start and end with a guard letter `A` to `D`. |

Content is capped at 256 characters. A character the symbology cannot encode is an error naming the rule, not a silently altered barcode. `Symbology::name()` gives the stable name used in signed URLs, such as `ean13`, and `Symbology::parse` reads it back.

### Check digits

The retail symbologies carry a GS1 modulo-10 check digit. You pass the data digits alone and the check digit is appended, or pass the full number and the check digit is verified:

```rust
use rupirate::codes::{Barcode, CodesError};

fn check_digits() -> Result<(), CodesError> {
    let appended = Barcode::ean13("590123412345").encoded_content()?;
    assert_eq!(appended, "5901234123457");

    let verified = Barcode::ean13("5901234123457").encoded_content()?;
    assert_eq!(verified, "5901234123457");

    // A wrong check digit is refused, not corrected.
    assert!(Barcode::ean13("5901234123450").encoded_content().is_err());
    Ok(())
}
```

A wrong check digit is refused rather than corrected, because a mistyped product number should fail loudly at generation time, not at the till. Code 39's modulo-43 checksum is opt-in with `checksum(true)`, because most Code 39 readers do not expect it.

### Text under the bars

The human-readable text under the bars shows the encoded content, check digit included, and `show_text(false)` hides it:

```rust
use rupirate::codes::{Barcode, CodesError};

fn bare_barcode() -> Result<String, CodesError> {
    Barcode::ean13("590123412345").show_text(false).to_svg()
}
```

The text renders in SVG only. A PNG is bars only, so you print the content beside a PNG when a person must read it. The text is XML-escaped before it reaches the SVG, whatever the content carries.

## Colors

`Color` is a value: `Color::rgb`, `Color::rgba`, the `BLACK` and `WHITE` constants, or `Color::parse` for `#rgb`, `#rrggbb`, and `#rrggbbaa` strings, with or without the leading `#`:

```rust
use rupirate::codes::{CodesError, Color, QrCode};

fn brand_code() -> Result<String, CodesError> {
    let brand = Color::parse("#0f4c81")?;
    QrCode::new("https://example.com/tickets/1042")
        .colors(brand, Color::WHITE)
        .to_svg()
}
```

Parsing accepts hex and nothing else: no named colors, no `rgb()` functions, and no string carrying markup. The SVG only ever contains hex this type formatted itself, so a color from user input cannot inject a document into your page. `to_hex` formats a color back, and `luminance` exposes the value the contrast check uses.

Foreground and background must differ in luminance by at least 0.15, or generation fails: a code a scanner cannot read is a bug you want at build time. Colors must also be opaque, because a translucent module color composites over whatever is behind the image. Use `transparent(foreground)` when the background itself should be transparent. Barcodes take the same `colors` and `transparent` methods.

## Signed Image URLs

Generating in code covers most uses. When a page or email needs to reference a code by URL, the signed route serves it: your application signs a `CodeRequest` with `CodeSigner`, and the route verifies the signature before generating anything.

### Enabling the route

You register the provider, then enable the route and set the key:

```bash
CODES_ROUTE_ENABLED=true
CODES_SIGNING_KEY=a-long-random-secret
```

The route answers on `CODES_ROUTE_PATH`, `/codes/image` by default, and serves at most `CODES_MAX_SIZE` pixels, 1024 by default.

**Warning:** the route is off by default, and enabling it without a signing key of at least 16 bytes refuses to boot. Keep the key secret and rotate it like any other credential. Rotating it invalidates outstanding URLs.

### Signing URLs

You sign URLs where you render pages, with the same key the route verifies against:

```rust
use rupirate::codes::{CodeRequest, CodeSigner, CodesError, Symbology};

fn signed_urls() -> Result<(String, String), CodesError> {
    let signer = CodeSigner::new("a-long-random-secret")?;
    let ticket = signer.url(
        "/codes/image",
        &CodeRequest::qr("https://example.com/tickets/1042", "svg", 256),
    );
    let product = signer.url(
        "/codes/image",
        &CodeRequest::barcode(Symbology::Ean13, "590123412345", "png", 300),
    );
    Ok((ticket, product))
}
```

`CodeRequest::qr` and `CodeRequest::barcode` take the content, the format (`svg` or `png`), and the size in pixels. For a barcode the size is the width. `sign` returns the hex signature on its own, and `verify` checks one in constant time, when you build URLs by hand.

### What the route answers

The signature is HMAC-SHA256 over every field (kind, data, format, size), compared in constant time. Changing any field in the URL answers `403` and generates nothing, so the endpoint cannot be used as an open generator for arbitrary content or sizes. The served size is also capped by `CODES_MAX_SIZE` whatever a signed URL asks for. Responses carry `nosniff` and immutable cache headers, since a signed URL's image never changes.

## Error Handling

Every builder returns `Result<_, CodesError>`. The error describes the rule broken: content too long, a character the symbology cannot encode, a wrong check digit, a size or margin out of range, colors that do not contrast, a logo at too low an error correction level, or a signing key that is too short. It never echoes the content, because a QR payload can be a Wi-Fi password, and the `Debug` output of a `CodeRequest` shows the data length, never the data. `status()` gives the HTTP status the signed route answers with for that failure:

```rust
use rupirate::codes::{CodesError, QrCode};

fn report() {
    match QrCode::new("https://example.com/tickets/1042").size(8).to_svg() {
        Ok(svg) => println!("{} bytes of SVG", svg.len()),
        Err(error) => eprintln!("code refused ({}): {error}", error.status()),
    }
}
```

## Configuration

Generating in code needs no configuration. The `CodesConfig` section in `src/config.rs` governs only the signed route. Every setting is an env var, read when the provider's config hook runs:

| Env var | Default | Effect |
|---|---|---|
| `CODES_ROUTE_ENABLED` | `false` | Register the signed image route. Off by default: an image endpoint is attack surface an application should opt into. |
| `CODES_ROUTE_PATH` | `/codes/image` | Path the route answers on. Must be a plain absolute path, with no parameters or wildcards. |
| `CODES_SIGNING_KEY` | empty | HMAC key for image URLs. Required, at least 16 bytes, when the route is enabled. |
| `CODES_MAX_SIZE` | `1024` | Largest image size in pixels the route will serve, whatever the signed URL asks for. Between 16 and 4096. |

The section is validated at boot when the route is enabled. Errors name the variable, never its value. The section has no `Debug` implementation, because it holds the signing key.

## API Reference

### QrCode

| Method | What it does |
|---|---|
| `QrCode::new(content)` | A QR code for arbitrary content. Default size 256, margin 4, Medium correction, black on white. |
| `wifi(ssid, password, wpa)` / `wifi_hidden(...)` | A Wi-Fi join code. An empty password makes an open network. |
| `contact(name, phone, email)` | A MECARD contact code. |
| `email(address, subject, body)` | A `mailto:` code with percent-encoded subject and body. |
| `phone(number)` / `sms(number, message)` | Dial and message codes. Numbers keep only dialable characters. |
| `geo(latitude, longitude)` | A geo code. Refuses coordinates outside their ranges. |
| `error_correction(level)` | `Low`, `Medium` (default), `Quartile`, or `High`. |
| `size(pixels)` / `margin(modules)` | Output size target, and quiet-zone margin. |
| `colors(foreground, background)` / `transparent(foreground)` | Module and background colors, or a transparent background. |
| `logo(logo)` | A center logo overlay. Needs Quartile or High correction. |
| `content()` | The payload as built. |
| `modules()` | The dark-module grid without margin. |
| `to_svg()` / `to_png()` | Render as an SVG string or PNG bytes. |

### Barcode and Symbology

| Method | What it does |
|---|---|
| `Barcode::new(symbology, content)` | A barcode. Default 300 by 80 pixels, margin 10, black on white, text shown. |
| `Barcode::code128(content)` / `Barcode::ean13(content)` | Shortcuts for the two most common symbologies. |
| `width(pixels)` / `height(pixels)` / `margin(units)` | Output size targets, and quiet-zone margin in bar units. |
| `colors(foreground, background)` / `transparent(foreground)` | Bar and background colors, or a transparent background. |
| `show_text(show)` | Show or hide the human-readable text in SVG. |
| `checksum(append)` | Append the Code 39 modulo-43 checksum character. |
| `content()` / `encoded_content()` | The content as passed, or as encoded after normalization. |
| `bars()` | The bar pattern without quiet zones. |
| `to_svg()` / `to_png()` | Render as an SVG string or PNG bytes. |
| `Symbology::name()` / `Symbology::parse(text)` | The stable symbology name, such as `ean13`, and back. |

The symbologies are `Code128`, `Code39`, `Ean13`, `Ean8`, `UpcA`, `Itf`, and `Codabar`.

### Color, LogoImage, and signing

| Type or method | What it does |
|---|---|
| `Color::BLACK` / `Color::WHITE` | The default module and background colors. |
| `Color::rgb(r, g, b)` / `Color::rgba(r, g, b, a)` | A color from its channels. |
| `Color::parse(text)` | Parse `#rgb`, `#rrggbb`, or `#rrggbbaa`, with or without `#`. |
| `color.to_hex()` / `color.luminance()` | Format the color, or read its luminance. |
| `LogoImage::new(width, height, rgba)` | A logo from raw RGBA pixels. At most 1024 pixels per dimension. |
| `CodeRequest::qr(data, format, size)` | A signed QR image request. |
| `CodeRequest::barcode(symbology, data, format, size)` | A signed barcode image request. Size is the width. |
| `CodeSigner::new(key)` | A signer. The key must be at least 16 bytes. |
| `signer.url(path, &request)` | The signed image URL. |
| `signer.sign(&request)` / `signer.verify(&request, signature)` | The hex signature, and its constant-time check. |
| `CodesError` | Every failure, with `status()` for the route's HTTP status. |
| `MAX_QR_BYTES` / `MAX_BARCODE_CHARS` / `MAX_LOGO_SIZE` | The content and logo caps: 4096 bytes, 256 characters, 1024 pixels. |

## Limitations

- Human-readable barcode text renders in SVG only. PNG barcodes are bars only.
- A QR logo is raw RGBA pixels. There is no image decoding in this package, and no merge of an image file by path.
- Code 128 chooses subset C for all-digit content and subset B otherwise. It does not switch subsets mid-string for mixed content, so a long digit run inside text encodes less compactly than it could.
- There is no 2D symbology beyond QR (no Data Matrix, PDF417, or Aztec), no GS1 application-identifier parsing for Code 128, and no code reading or decoding.
- The signed route serves one code per URL, in SVG or PNG. It does not batch, and a signed URL cannot ask for colors, margins, or a logo: those stay in code.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-codes/LICENSE).
