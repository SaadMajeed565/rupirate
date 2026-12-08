# Changelog

All notable changes to `rupirate-spreadsheet-ods` will be documented in this file.

## [0.1.0] - 2026-12-08

- Initial release: ODS read/write via zip and quick-xml, with multi-sheet workbooks, typed cells, formulas, repeated rows and columns, text runs, and read limits for untrusted files.
- Row, column, and total-cell limits apply to every row and cell, including repeated ones; oversized `content.xml` is rejected without being fully decompressed.
- The writer stores `NaN`, `inf`, and overflowing exponents as strings instead of invalid ODF doubles, and sanitizes control characters instead of producing unparseable XML.
- Unknown XML entities are kept literally instead of being silently dropped.
