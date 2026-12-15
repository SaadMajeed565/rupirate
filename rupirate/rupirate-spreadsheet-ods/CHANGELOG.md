# Changelog

## 0.1.6 — 2026-12-09

- Docs only: README.md and DOCUMENTATION.md links to DOCUMENTATION.md and LICENSE now use absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.1.5 — 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.5. No code changes.

## 0.1.4 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::spreadsheet_ods::`); the import-path note now says direct installs use `rupirate_spreadsheet_ods::`.

All notable changes to `rupirate-spreadsheet-ods` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, with the direct install as the alternative. This replaces the facade-only 0.1.2 docs; the install docs keep both the facade and the direct install.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-08

- Initial release: ODS read/write via zip and quick-xml, with multi-sheet workbooks, typed cells, formulas, repeated rows and columns, text runs, and read limits for untrusted files.
- Row, column, and total-cell limits apply to every row and cell, including repeated ones; oversized `content.xml` is rejected without being fully decompressed.
- The writer stores `NaN`, `inf`, and overflowing exponents as strings instead of invalid ODF doubles, and sanitizes control characters instead of producing unparseable XML.
- Unknown XML entities are kept literally instead of being silently dropped.
