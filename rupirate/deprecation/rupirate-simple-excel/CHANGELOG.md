# Changelog

## 0.2.1

- Final deprecation release. Still a re-export shim over `rupirate-excel` 0.4's `simple` module (the pin stays on 0.4 so it keeps compiling), but the migration target is now `rupirate-excel` 0.5.0's unified API: `SpreadsheetReader`/`SpreadsheetWriter`, `Sheet::string_rows()`. After a ~90-day grace window from the unified publish (facade 0.5.0), all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor.

## 0.2.0 — 2026-12-17

- Deprecated: `rupirate-simple-excel` has merged into `rupirate-excel` 0.4.0 as its `simple` module (`rupirate_excel::simple`). This release is a re-export shim over that module so existing code keeps compiling; it will not receive new features or fixes. Migrate by depending on `rupirate-excel = "0.4"` and changing `rupirate_simple_excel::` to `rupirate_excel::simple::` — no signatures changed. `SimpleExcel`, `SimpleExcelReader`, `SimpleExcelWriter`, and `SimpleExcelError` are also re-exported at the `rupirate_excel` root; `Sheet` and `ReadLimits` live only under `simple::`.
- Breaking: `ReadLimits` gains `max_columns` and `max_cells`; `SimpleExcelError` gains `TooManyColumns`, `TooManyCells`, and `InvalidCsvOptions`.
- Security: column/cell limits bound wide-row expansions; workbook dimensions are checked before cells are stringified; `sheet_names` enforces the reader limits it previously skipped; the lazy CSV iterator enforces row limits during header/skip phases and column/cell limits per record, and `take(0)` no longer walks skip rows. Hostile delimiter/enclosure combinations are errors instead of panics in the csv crate, and a failed CSV write no longer truncates the existing file first. Zip entry counts are capped in the uncompressed-size check. CSV formula escaping also skips vertical-tab, form-feed, and BOM prefixes, and plain numbers with trailing spaces round-trip.
- Fixes: XLSX sheet-name validation matches Excel (case-insensitive duplicates, reserved `History`, leading/trailing apostrophes); cells past 32,767 characters are refused; significant spaces and carriage returns survive the XLSX round trip (`xml:space="preserve"`, `&#13;`). `DOCUMENTATION.md` now ships in the published crate.
- Includes the prepared 0.1.6 dependency update: calamine 0.38 -> 0.40 (RUSTSEC-2026-0628) and the XLSX dimension guard.

## 0.1.6 — 2026-12-15

- Security: calamine 0.38 -> 0.40, fixing RUSTSEC-2026-0628 (crafted .xls/.xlsb/.ods files could panic or force unbounded allocations). The XLSX writer now rejects sheets past the XLSX limits (1,048,576 rows, 16,384 columns) instead of writing a workbook calamine 0.40 and Excel refuse to open. No other public API changes.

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
