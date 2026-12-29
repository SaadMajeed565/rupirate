# Changelog

## 0.3.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-codes` will be documented in this file.

## 0.1.0 — 2026-12-15

- First release. QR codes and 1D barcodes for Laravel Rust, a port of `simplesoftwareio/simple-qrcode` and `milon/barcode`: `QrCode` with error correction, size, margin, colors, transparency, Wi-Fi (including hidden networks), contact-card, email, phone, SMS, and geo payload constructors, and a center logo overlay at Quartile or High correction; `Barcode` with Code 128, Code 39 (optional modulo-43 checksum), EAN-13, EAN-8, UPC-A (check digits computed and verified), Interleaved 2 of 5, and Codabar. Both render to SVG (run-merged paths, escaped text, validated colors) and PNG (whole-module scaling, compressed, in-crate encoder). Optional HMAC-signed image route, off by default, capped by `CODES_MAX_SIZE`, refusing to boot without `CODES_SIGNING_KEY`. Content, size, margin, and logo dimensions are capped and low-contrast color pairs are refused.
