# Changelog

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::excel::`); direct-install import paths are noted after Installation.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release.
- Read XLSX, XLS, ODS, CSV, and TSV (`calamine`); write XLSX
  (`rust_xlsxwriter`), CSV, and TSV (`csv`).
- `Spreadsheet` / `Sheet` / `Row` / `Cell` model, framework-free and
  unit-tested; dates kept as Excel serials, with `as_date_parts` and
  `excel_serial_to_date_parts` to convert them.
- `FromExcelRow` / `ToExcelRow` traits for typed row mapping, with
  `rows_as`, `rows_as_collecting`, and `from_typed_rows` helpers.
- Chunked imports: `import_xlsx_in_chunks`, `import_csv_in_chunks`
  (CSV streams; XLSX parses fully, then chunks), plus
  `ImportOptions` (sheet, start row, limit, skip empty rows) and
  `import_xlsx_all_sheets_in_chunks`.
- `Excel` service with `download_xlsx` / `download_csv` /
  `download_tsv` for handlers and `save_xlsx` / `save_csv` /
  `save_tsv` for disk.
- Formulas (`Cell::Formula`), column widths, bold headers, freeze
  panes, and document properties on XLSX export.
- CSV safety: formula-injection escaping (including formula cells),
  BOM stripping on read, optional BOM on write, non-UTF-8 input
  rejected.
- Limits for untrusted files: `EXCEL_MAX_FILE_BYTES` and
  `EXCEL_MAX_ROWS` (both default to no limit).
