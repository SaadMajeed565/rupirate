# Changelog

## 0.6.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.5.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- The optional Laravel Rust integration moved to Laravel Rust 0.5.
- **Breaking:** Chrome runs with its sandbox by default (`PDF_NO_SANDBOX=false`). Containers running as root that cannot start the sandbox must set `PDF_NO_SANDBOX=true` or `no_sandbox(true)`.
- The `rupirate-browsershot` requirement moves to the 0.2 line.

## 0.4.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.4.0 — 2026-12-18

- Unified PDF generation: `rupirate-dompdf` folds into this crate as the `printpdf` engine feature, and the Chrome renderer becomes the `chrome` engine feature. One builder vocabulary (`PdfRenderer` + consuming fluent `Pdf`), one paper type (`PaperSize`, fifteen sizes), one metadata type (`PdfMetadata`), one config (`PdfConfig`, `PDF_*` env). The engine is chosen per document with `.engine(..)` or by `PDF_ENGINE` (default: Chrome when compiled, else printpdf). A plain install is the framework-free core only — no engine, no Laravel Rust; `laravel` (provider, views, disks, download/inline, `pdf:make`) is opt-in and never default. Facade: `pdf` keeps the Chrome behaviour, new `pdf_printpdf` is the no-browser path, `dompdf` is removed.
- Breaking: direct users add `features = ["chrome", "laravel"]` (or `printpdf`) — plain `rupirate-pdf = "0.4"` renders nothing (`PdfError::NoEngine`). `Format` → `PaperSize`, `format()` → `paper()`, `meta()` → `metadata()`, `PdfMetadata.keywords` is now `Vec<String>` (the Chrome patcher joins with `", "`), `PdfConfig` gained `engine` and `default_font` fields. Removed, because they were recorded but never applied: `scale`, `page_ranges`, `tagged`, `document_outline`, `unsupported_options`, `PAGE_NUMBER`/`TOTAL_PAGES`, and the `pdf:make --format` flag. `page_css`/`meta` modules are private. Options used with the wrong engine, and page options set explicitly on a Chrome URL render, are now `PdfError::UnsupportedForEngine` instead of silent no-ops.
- From dompdf: `Dompdf`/`Document`/`DocumentMetadata` and every `set_*` method are gone (see the migration table in README/DOCUMENTATION); outputs are async, errors are typed `PdfError` (`?` into `laravel::Result` still works), `warnings()` becomes `bytes_with_warnings()`, `set_warnings`/`set_font_embedding` are dropped, download names are validated instead of sanitized, unknown paper names error instead of keeping current values, `"ledger"` means Ledger (Tabloid rotated) instead of portrait Tabloid, and `DOMPDF_*` env vars become `PDF_*`. Standalone rendering without the framework is new: `Pdf::from_html` / `Pdf::from_file` with the `printpdf` feature.
- New: file sources on both engines (`renderer.file(..)`, `Pdf::from_file`, `pdf:make --file`), `pdf:make --engine`, HTML `<title>` as the document-title fallback on both engines (best-effort patch on Chrome when no metadata is set), creation-date metadata on the printpdf engine, and non-CSS paper sizes (Executive, Folio, Tabloid, A0–A2, A6) emitted as millimetre `@page` dimensions on Chrome.
- Boundary wording: this crate generates PDFs; `rupirate-pdf-to-text` extracts from existing PDFs and `rupirate-browsershot` is the low-level Chrome capture engine. Neither is merged.

## 0.3.0 — 2026-12-15

- Docs: a "which one should you use?" note now compares this crate with `rupirate-dompdf` (no browser, approximate CSS) and `rupirate-browsershot` (the low-level Chrome engine under this crate) in the README, guide, and crate docs.
- Breaking (pre-ship semver pass, hence 0.3.0 not 0.2.2): `PdfConfig` gained the `max_html_bytes` field, so exhaustive struct literals need the new field or `..Default::default()`.
- Security: HTML input is capped (`PDF_MAX_HTML_BYTES`, default 10,000,000; `Pdf::max_html_bytes` per render, `0` disables). Custom paper sizes are capped at 5,080 mm, margins must fit inside the page, timeouts and page ranges are bounded, and download names reject dot-only and quoted names. The print-CSS injector only emits known paper-size names, so a hostile size cannot break out of the `<style>` element, and its tag search is iterative with quoted-attribute handling instead of recursing on near-miss tags. `Pdf` debug output redacts the source HTML and proxy URL. The metadata patcher bounds field lengths and `/Size`, validates PDF date ranges, preserves the trailer `/ID`, octal-escapes control characters, matches dictionary keys exactly, and scans only the file tail for `startxref`.
- Fixes: paper-size names are case-insensitive everywhere (`paper_size("a4")` and `PDF_PAPER_SIZE=a4` now work, matching `Format::from_name`); view/header/footer data that fails to serialize is an error at render time instead of silently becoming `null`; `pdf:make` rejects conflicting `--html`/`--view`, `--data` without `--view`, and `--paper-size` with `--format`. `Format::dimensions_mm` and `PdfMetadata` builder methods are new. `resources/` now ships in the published crate.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::pdf::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.1.3.

## 0.1.2 — 2026-12-08

Docs only, no code changed. DOCUMENTATION.md now shows the facade-first install
instructions (facade recommended, direct install kept as the alternative) with
the import-path note. The direct install snippets now say 0.1.2.

## 0.1.1 — 2026-12-08

Docs only, no code changed. README now shows the facade install
instructions (`cargo add rupirate --features pdf`). The direct install
snippets now say 0.1.1.

## 0.1.0 — 2026-12-08

- Initial release.
- `PdfRenderer` service + fluent `Pdf` builder: HTML, view, and URL
  sources; named formats (A0-A6, Letter, Legal, Tabloid, Ledger) and
  custom paper sizes; landscape; margins; header/footer HTML and views;
  scale; page ranges, tagged PDF, and document outline (recorded, the
  Chrome CLI cannot apply them); metadata; conditional formatting.
- Rendering delegates to `rupirate-browsershot` 0.1.0: SSRF guards on
  navigation targets and embedded links, pipe draining while Chrome
  runs, Chrome binary auto-resolution, and output verification.
- Paper size, orientation, margins, and header/footer are applied to
  HTML and view sources with injected print CSS (`@page` plus repeating
  fixed-position divs). URL sources cannot be rewritten, so those
  options stay unsupported there and `unsupported_options()` says so
  per source.
- Outputs: `bytes()`, `save()` to a file or a storage disk,
  `download()`, `inline()`, and `base64()`. `pdf:make` console command
  with `--html`, `--view`, `--data`, `--format`, `--disk`, and
  `--allow-private-network`.
- Options are validated before Chrome starts (scale 0.1-2.0, margins,
  page ranges, download names). Views render inside the application
  only and fail cleanly outside it.
- Note: no runnable headless browser exists on the build machine (the
  only Chrome is a policy-locked managed build, and the sandboxed
  Chromium wrapper speaks CDP over a pipe, not the print-to-pdf CLI),
  so live rendering is untested there. The render path, the CSS
  injection, the guards, and the metadata patcher are proven with unit
  tests, a fake-Chrome end-to-end suite, and `pdfinfo` verification of
  patched PDFs.
