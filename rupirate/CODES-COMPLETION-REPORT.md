# rupirate-codes: Completion Report

**Date:** 2026-12-15. **Version:** 0.1.0 (not published, not pushed, no commits, per instructions).
**Necessity:** PASS, verified against installed laravel-rust 0.3.0 source. Grep for `qrcode|qr_code|barcode` across all 22 framework crates returns zero hits. There is no code generation anywhere in the framework, so this package duplicates nothing. Upstream counterparts: simplesoftwareio/simple-qrcode and milon/barcode.

## API shape

Two concepts, two builder classes, no god-class:

- `QrCode` (`src/qr.rs`): content, error correction (`ErrorCorrection` Low/Medium/Quartile/High), size, quiet-zone margin, colors or transparency, center logo overlay (`LogoImage` raw RGBA, Quartile/High only). Payload constructors with format escaping: `wifi`, `wifi_hidden`, `contact` (MECARD), `email`, `phone`, `sms`, `geo`. Renders `to_svg()`, `to_png()`, and `modules()` for custom rendering. `content()` returns the exact payload.
- `Barcode` plus `Symbology` (`src/barcode.rs`): Code 128 (subset C for all-digit content, B otherwise), Code 39 (optional modulo-43 checksum), EAN-13, EAN-8, UPC-A (GS1 check digit appended or verified, wrong check digit refused), Interleaved 2 of 5 (odd count zero-padded), Codabar (guard letters required). Width, height, margin, colors, human-readable text in SVG. `bars()` and `encoded_content()` expose the pattern and normalized content.
- `Color`: validated hex value type; the only string form is one it formats itself, so a color from user input cannot inject SVG markup.
- `CodeSigner` plus `CodeRequest` (`src/signed.rs`): HMAC-SHA256 signed image URLs, length-prefixed canonical form, constant-time verification.
- `CodesServiceProvider` plus `CodesConfig`: optional signed image route, off by default, refuses to boot enabled without a signing key of at least 16 bytes, plain-path and max-size validation at boot. Generating in code needs no provider and no config.
- `CodesError`: messages name the rule broken, never echo content; explicit HTTP status (400/403/500) instead of substring matching.

Encoding engines are dependencies, rendering is the package's own: `qrcode` 0.14 (no rendering features) for the QR module grid, `barcoders` 2 for 1D patterns, `hmac` plus `sha2` for signing, and `flate2` (pure-Rust miniz backend, added in this pass) for PNG compression. The draft shipped stored/uncompressed PNGs, making a 1024-pixel QR PNG about 4 MB; compressed scanlines bring flat two-color codes to a few kilobytes. That dependency is the one addition to justify.

## Hostile pass

Attacked as a hostile caller and hostile URL; fixes landed with tests:

- Bounds everywhere: QR content 4096 bytes and version-40 capacity per error level, barcode content 256 characters, size 16 to 4096 pixels, margin at most 64, logo at most 1024 pixels with exact buffer length. A hostile payload gets an error, not an unbounded image.
- SVG injection: colors are values, barcode text is XML-escaped (tested with `<script>` content), logo data URI is package-generated base64 of a package-encoded PNG.
- Scannability as a safety property: foreground/background luminance contrast at least 0.15, and colors must be opaque (a translucent module color composites over an unknown surface; transparency belongs to the background via `transparent()`). Logo overlay requires Quartile or High correction.
- Payload field smuggling: Wi-Fi and MECARD fields backslash-escape separators, email subject/body are percent-encoded, phone numbers keep only dialable characters, geo coordinates are range and finiteness checked. A password containing `;` cannot change the network a phone joins.
- Signed route: signature verified before anything is generated, covers kind, data, format, and size with length-prefixed fields (field-boundary smuggling tested), constant-time compare, field lengths bounded before hashing, served size capped by `CODES_MAX_SIZE` whatever a signed URL asks, `nosniff` and immutable cache headers, unsigned and tampered URLs answer 403 in integration tests. The route is off by default and fails boot without a key, so it cannot become an open code generator by accident.
- Secret hygiene: `QrCode`, `Barcode`, `CodeRequest`, and `LogoImage` have redacted `Debug` (content length, never content; a Wi-Fi password does not reach a log line). `CodesConfig` has no `Debug` at all because it holds the signing key. Errors never echo content.
- Check digits: EAN-13/EAN-8/UPC-A verified against the standard worked examples; a wrong check digit is refused rather than corrected. Code 39 checksum verified against its worked example.

Known limits, documented in README/DOCUMENTATION: PNG barcode text is bars only (text renders in SVG), a QR logo is raw RGBA pixels the caller decodes, Code 128 does not switch subsets mid-string, no Data Matrix/PDF417/Aztec, no GS1 application-identifier parsing, no decoding. PNG size is a target: below one pixel per module or bar unit the PNG comes out at one pixel per unit, larger than the target, because fractional modules do not scan.

## Tests

21 tests passing: 17 unit (every symbology renders, check digits, hostile content, payload escaping, color injection shapes, PNG structure and compression, signer tampering, config fail-closed) and 4 integration (signed QR SVG and barcode PNG served, unsigned and tampered URLs refused with 403, builders without an application). 4 doc examples are `ignore`d. Clippy `--all-targets -D warnings` clean, `cargo fmt --check` clean, and `cargo publish --dry-run` passes.

Verification ran in isolated copies under `~/workspace/.tmpdir/iso-spcodes/` with a shared target dir, because the shared workspace resolution was broken by parallel builders and its target lock was saturated. The crate is a workspace member (already listed in `~/workspace/rupirate/Cargo.toml`); a workspace-level run by the coordinator is still owed once resolution is coherent. Cargo.lock was left alone.

## Facade wiring spec (coordinator)

- `rupirate/Cargo.toml`: `rupirate-codes = { version = "0.1", path = "../rupirate-codes", optional = true }`
- Feature: `codes = ["dep:rupirate-codes"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "codes")] pub use rupirate_codes as codes;`
- docs.rs: no special metadata needed.

## Caveats and needs from the user

- Own audit, not independent. Never run in a real application; QR and barcode correctness rests on the `qrcode` and `barcoders` encoders plus check-digit worked examples, not on scanning printed output with a physical scanner. A print-and-scan check of one QR (with logo) and one EAN-13 is the live proof still owed.
- Design defaults are mine: Medium error correction, 4-module quiet zone, signed route off by default with a 1024-pixel cap, opaque colors only, logo covering about a fifth of the code. All overridable.
- Nothing published, pushed, or committed. Ship needs the user's approval, then crates.io publish, GitHub push, and the facade wiring above.
