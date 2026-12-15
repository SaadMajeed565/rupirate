# Changelog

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
