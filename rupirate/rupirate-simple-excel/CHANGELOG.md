# Changelog

## 0.1.5 — 2026-12-09

- Docs only: README.md and DOCUMENTATION.md links to DOCUMENTATION.md and LICENSE now use absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.1.4 — 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

## 0.1.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::simple_excel::`); the import-path note now says direct installs use `rupirate_simple_excel::`.

All notable changes to `rupirate-simple-excel` will be documented in this file.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README. The direct install snippets now say 0.1.2.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-08

- Initial release. Simple spreadsheet read/write in the style of Spatie's
  `simple-excel`: read CSV, XLSX, XLS, and ODS as rows of strings, write
  CSV and XLSX.
- `SimpleExcelReader` builder: headers, custom headers, header row
  selection, header trimming and snake case, sheet selection by name or
  index, skip and take, custom delimiters and enclosures, lazy CSV row
  streaming, and read limits for untrusted files.
- `SimpleExcelWriter` builder: map rows with automatic headers,
  multi-sheet XLSX, bold header rows, BOM control, custom delimiters,
  and streaming writes into any writer.
- CSV formula-injection escaping that leaves plain numbers alone;
  XLSX numbers written only in canonical form so values round-trip
  unchanged; sheet name validation; streaming XLSX writes.
