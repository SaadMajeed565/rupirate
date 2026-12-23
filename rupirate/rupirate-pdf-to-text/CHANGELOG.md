# Changelog

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.2.0 — 2026-12-15

- Breaking (pre-ship semver pass, hence 0.2.0 not 0.1.6): `PdfToTextError` gained the `LimitExceeded` variant, so exhaustive matches need a new arm.
- New `ReadLimits` (input bytes, pages, extracted text bytes, words) with `ReadLimits::untrusted()` bounded defaults, `Pdf::from_bytes_with_limits` / `from_path_with_limits` (limits and password combine; path reads are capped while streaming, closing the stat-then-read race), `extract_text_limited`, and `Pdf::metadata_from_path_limited`. Past-cap documents and extractions return the new `PdfToTextError::LimitExceeded`. Existing loaders keep their unlimited defaults.
- Hardening: layout extraction caps graphics-state nesting, sanitizes hostile font sizes, and rejects non-numeric matrix operands instead of shifting them into the wrong slots. `Pdf` debug output shows page count and version only, never document content.

## [0.1.5] - 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

## [0.1.3] - 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::pdf_to_text::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.1.3.

All notable changes to `rupirate-pdf-to-text` will be documented in this file.

## [0.1.2] - 2026-12-08

- Docs only, no code changed. DOCUMENTATION.md now shows the facade-first
  install instructions (facade recommended, direct install kept as the
  alternative) with the import-path note. The direct install snippets now
  say 0.1.2.

## [0.1.1] - 2026-12-08

- Docs only, no code changed. README now shows the facade install
  instructions (`cargo add rupirate --features pdf_to_text`). The direct
  install snippets now say 0.1.1.

## [0.1.0] - 2026-12-02

- Initial release: plain and layout-preserving text extraction, word boxes, password support, size limits, and metadata.
