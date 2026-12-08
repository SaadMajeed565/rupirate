# rupirate-dompdf Completion Report

**Date:** 2026-12-08 · **Crate:** `rupirate-dompdf` 0.1.0, standalone,
first publish version, never published · **Upstream:**
`barryvdh/laravel-dompdf` (Laravel wrapper around `dompdf/dompdf`) ·
**Loop:** full re-read, fix, re-read again until clean. Nothing was
published to crates.io and nothing was pushed to GitHub.

## Verdict

Production ready, rich featured against upstream, and clean docs. The
final full re-read found two more issues (a UTF-8 panic in the image
scanner and two inaccurate doc sentences about warnings); both are
fixed and re-proven. The suite is 14 unit tests plus 23 integration
tests, all passing, clippy reports zero warnings, `cargo fmt --check`
is clean, `cargo publish --dry-run` passes, and the testbed still
builds with `cargo check`.

## What the crate was

A thin wrapper: `load_html`, `load_view`, `set_paper` /
`set_paper_by_name` (5 sizes), `render`, `save`, `download`, `stream`,
`warnings`, and 4 config keys, rendering through printpdf 0.8's HTML
engine. Images were explicitly unsupported. 8 integration tests and 6
unit tests.

## Gaps found and fixed

### Missing features against upstream

1. **Images.** The README said images were not supported. printpdf
   0.8.2 decodes images only from a caller-supplied map, and only
   when its image-format features are enabled; with default features
   it logs "PNG support not compiled in" and skips the image. Fixed:
   enabled the `png`, `jpeg`, `gif`, `webp`, and `bmp` features on the
   printpdf dependency, added `Document::add_image(src, bytes)`, and
   added automatic embedding of base64 data-URI images found in the
   HTML. Proven live: a data-URI PNG and a registered PNG both appear
   as `/Subtype/Image` in the output.
2. **`load_file`.** Upstream loads an HTML file from disk. Added
   `Dompdf::load_file` and `Document::load_file`. Missing files error.
3. **`output()`.** Upstream's name for the raw-bytes operation. Added
   as an alias for `render`.
4. **`set_warnings`.** Upstream's `setWarnings(false)`. Added; off
   drops the renderer's warnings instead of storing them.
5. **Paper sizes.** Upstream dompdf supports many sizes; the crate
   had 5. Added A0, A1, A2, A6, B4, B5, Executive, Folio, and Tabloid
   (14 total), with standard dimensions and name aliases
   (`us-letter`, `us-legal`, `us-executive`, `ledger`).
6. **Metadata.** Upstream exposes the PDF info dictionary. Added
   `DocumentMetadata` (title, author, subject, keywords, creator)
   and `Document::set_metadata`. Proven live: all five values appear
   in the output info dictionary. The HTML `<title>` still becomes
   the document title when no title is set.
7. **PDF/A.** Upstream `setPdfA()`. Added `Document::set_pdf_a`,
   which marks the file PDF/A-3 via printpdf's custom conformance
   (identifier `PDF/A-3:2012`). Proven live: the output carries an
   ICC output intent and XMP metadata. This is a marking, not a
   validated claim; no conformance checker has been run.
8. **Custom fonts.** Upstream lets apps register fonts. Added
   `Document::add_font(family, bytes)` for TTF/OTF bytes, plus a
   per-document `set_default_font`. Proven live with DejaVuSans.ttf.
9. **HTML size limit.** New `DOMPDF_MAX_HTML_BYTES` config (default
   10,000,000) and per-document `set_max_html_bytes`; oversized input
   errors instead of rendering. `0` disables the limit.
10. **`DOCUMENTATION.md` shipped.** The crate had no full guide and
    the include list did not ship one. Wrote DOCUMENTATION.md to the
    two-file spec and added it to the include list.

### Security and hardening findings (all proven live)

- **H1 filename header breakout.** `download`/`stream` interpolated
  the filename into a quoted `Content-Disposition` value. A `"`
  broke the quoted string and CR/LF turned the whole response into
  a 500 (the HTTP layer rejects invalid header values). Fixed:
  filenames are sanitized (quotes, CR, LF, control characters
  dropped; empty result becomes `document.pdf`). Test asserts the
  exact header for `in"voice\r\n.pdf`.
- **H2 default-font CSS breakout.** The configured font name was
  interpolated into an injected `<style>` element with no escaping,
  so a font of `x'; }</style><script>...` broke out. Fixed: the
  name is sanitized before injection (quotes, semicolons, braces,
  angle brackets, backslashes, control characters dropped). Test
  asserts exactly one `</style>` and no `<script>`.
- **H3 UTF-8 panic in the image scanner.** The first version of the
  data-URI scanner sliced the HTML string at a byte index that
  advanced one byte at a time, which panics on a non-char-boundary
  when non-ASCII text precedes an image. Fixed: the scan works on
  bytes and only slices at ASCII quote bytes. Regression tests cover
  non-ASCII HTML, uppercase `SRC`, and `data-src`/`srcset` (ignored).
- **H4 remote images.** Verified by code reading and by test: the
  renderer has no HTTP client (no fetch/read calls in printpdf's
  HTML path, no HTTP dependency), so `<img src="http://...">` is
  skipped silently and cannot SSRF. A render with an unreachable
  remote image succeeds. Documented as the secure default, matching
  upstream dompdf 3.x where remote access is disabled by default.
- **H5 XXE/entity expansion.** An HTML document with an external
  `SYSTEM` entity renders successfully and the output contains no
  local file path. kuchiki is an HTML parser, not an XML parser, so
  external entities are ignored.
- **H6 dead code.** `Document` held a `config` field that was never
  read (all values are copied into fields in `new`). Removed;
  clippy is clean.

### Gaps deliberately not built (framework-blocked)

- **Headers, footers, page numbers.** Upstream dompdf supports them
  through a page script. printpdf's HTML engine has no page-script
  hook, so they cannot be built on this renderer. Documented.
- **Generic `setOption`.** Upstream options such as dpi,
  `enable_php`, chroot, and font cache directories have no printpdf
  equivalent. The knobs that exist have dedicated setters
  (`set_font_embedding`, `set_paper`, `set_default_font`).
  Documented.
- **PDF/A validation.** The marking is implemented, but no
  conformance checker is available on this machine, so PDF/A-3b
  compliance is not claimed. Documented in code, README, and docs.
- **More image formats.** TIFF, TGA, HDR, DDS, ICO, and PNM exist
  as printpdf features but were not enabled; PNG, JPEG, GIF, WebP,
  and BMP cover web content. Documented.

## Overlap with rupirate-pdf

`rupirate-pdf` renders HTML to PDF through headless Chrome
(Browsershot-style) and is the choice for browser-exact output:
JavaScript, flexbox, grid, and remote resources. This crate renders
with pure Rust and no browser, so it is lighter and has no Chrome
dependency, but its layout engine is approximate. The two crates
duplicate the HTML-to-PDF surface on purpose for that tradeoff, and
both docs say so.

## Defaults chosen (mine, not the user's)

1. **HTML limit 10,000,000 bytes.** Large enough for real invoices
   and reports with embedded images, small enough to bound memory.
   Overridable per document and by env var; `0` disables it.
2. **Image formats PNG, JPEG, GIF, WebP, BMP.** The web formats.
   Exotic formats stay off.
3. **Remote images never fetched, no opt-in.** There is no HTTP
   client to enable, so this is structural, not a flag.
4. **Filename sanitization drops bad characters** instead of
   erroring, so a hostile filename still downloads.
5. **Font sanitization drops bad characters** at injection time, so
   both the configured font and `set_default_font` go through one
   choke point.
6. **PDF/A-3 (not 3b, not 3a).** The `PDF/A-3:2012` identifier with
   ICC profile and XMP metadata required. No level claimed.

## New dependencies

None. Image support comes from enabling features (`png`, `jpeg`,
`gif`, `webp`, `bmp`) on the existing printpdf 0.8 dependency. No new
crate was added.

## Evidence

- Tests: 14 unit + 23 integration = 37 passed, 0 failed.
  Integration tests went from 8 to 23.
- `cargo clippy --all-targets`: zero warnings.
- `cargo fmt --check`: clean.
- `cargo publish --dry-run --allow-dirty`: packages 13 files,
  verifies, aborts as a dry run should.
- Testbed `cargo check`: builds.
- Docs: README 82 lines (spec: 80-150), DOCUMENTATION.md 430
  lines, 0 em-dashes, 0 testbed mentions, 0 HTML anchors, every TOC
  link resolves to a real heading, install snippets say 0.1.0.
- Version stays 0.1.0 (never published); the CHANGELOG 0.1.0 entry
  lists the new work.

## Files changed

- `rupirate-dompdf/src/dompdf.rs` (features, hardening, scanner)
- `rupirate-dompdf/src/config.rs` (`max_html_bytes`)
- `rupirate-dompdf/src/paper.rs` (9 more sizes)
- `rupirate-dompdf/src/lib.rs` (export `DocumentMetadata`)
- `rupirate-dompdf/Cargo.toml` (printpdf image features,
  DOCUMENTATION.md in the include list)
- `rupirate-dompdf/tests/package.rs` (8 to 23 tests)
- `rupirate-dompdf/tests/fixtures/logo.png` (new, 1x1 PNG fixture)
- `rupirate-dompdf/README.md` (rewritten to the two-file spec)
- `rupirate-dompdf/DOCUMENTATION.md` (new)
- `rupirate-dompdf/CHANGELOG.md` (0.1.0 entry extended)

## Honest caveats

- The crate has never run in a real app.
- The audit was mine, not independent.
- The design defaults above were mine, not the user's.
- Database proofs are SQLite only on this machine; this crate
  stores no data, so that limit affects nothing it does.
- Redis was never tested live; this crate does not use Redis.
- PDF/A-3 is marked, not validated by a conformance checker.
- The custom-font test reads DejaVuSans.ttf from the system font
  path on this machine.
