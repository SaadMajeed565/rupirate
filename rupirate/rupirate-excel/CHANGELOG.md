# Changelog

## 0.7.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.6.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- The optional Laravel Rust integration moved to Laravel Rust 0.5.

## 0.5.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.5.0 (unreleased)

- Merged: one package, one vocabulary. The `simple` module and the `rupirate-spreadsheet-ods` crate are folded into this crate on the typed model. `SpreadsheetReader` / `SpreadsheetWriter` / `CsvRows` carry the builders' capabilities (header trim/snake_case/custom headers/header-on-row, sheet selection by name or index, skip/take, custom CSV delimiter and enclosure, lazy CSV/TSV rows, map rows, BOM control, streaming writer sink) with the same builder method names; rows of strings are `Sheet::from_string_rows` / `Sheet::string_rows` / `Sheet::rows_as_maps`. The ODS codec is internal: ODS read and write are always on (no feature; its dependencies were already in the tree), with `Spreadsheet::to_ods_bytes`, `Excel::write_ods` / `save_ods` / `download_ods` (laravel), and reader/writer dispatch for `.ods` and `.tsv`. The hand-rolled XLSX zip writer is deleted; XLSX writes go through rust_xlsxwriter, including its streaming sink.
- Breaking: `simple::*` and the root `SimpleExcel*` names are gone (`SimpleExcelReader` -> `SpreadsheetReader`, `SimpleExcelWriter` -> `SpreadsheetWriter`, `SimpleExcelError` -> `ExcelError` with `UnsupportedFormat` -> `InvalidFormat` and `SheetNotFound` -> `NoSuchSheet`, `simple::Sheet` -> typed `Sheet` string views, `simple::ReadLimits` `Option` fields/`with_max_*` -> `ReadLimits` `0 = no limit` fields/`max_*` builders). Public module paths are gone; everything is re-exported at the crate root. `ExcelError` is `#[non_exhaustive]` and gains `Unreadable`/`Unwritable` (path context), `InvalidSheetName`, `InvalidCsvOptions`, `UncompressedTooLarge`, `Zip`, and `Xml`. `Spreadsheet::escape_csv_formula` moves to the root free function `escape_csv_formula` with plain-number exemption (`"-42"` is no longer escaped). String cells are no longer number-inferred on XLSX/ODS write: `"42"` writes as text in every format; pass `42`/`42.0` for a number. `SpreadsheetWriter::write_to` requires the sink to be `Send` (rust_xlsxwriter's sink). An empty CSV read with headers now yields zero rows instead of one empty header row. XLSX writes validate sheet names/dimensions/cell length up front (`InvalidSheetName`/`InvalidFormat`) before any file is created.
- ODS behaviour: reads switch from calamine to the internal codec — formula text is preserved (cached value dropped), ISO dates arrive as `Cell::DateTime` serials, time-only/duration cells arrive as text, trailing empty rows are trimmed, and hard hostile-archive ceilings always apply (32 MiB `content.xml`, 1,048,576 rows, 16,384 columns, 4,194,304 cells per sheet, 1,024 sheets, 8,388,608 workbook cells); caller `ReadLimits` can only tighten them. `ReadLimits` gains `max_file_bytes`, `max_uncompressed_bytes` (zip-bomb precheck from zip headers, XLSX/ODS), and `max_sheets`; `max_cells` is documented as a workbook total. Migrating from `rupirate-spreadsheet-ods`: `Ods::read` -> `SpreadsheetReader::create(path).read()` + `string_rows()`, `read_workbook`/`read_bytes` -> `Excel::read_path` / `Spreadsheet::from_ods_bytes`, `write`/`write_bytes` -> `Spreadsheet::from_string_rows` + `Excel::save_ods` / `to_ods_bytes`, `Cell::Boolean` -> `Bool`, `Cell::Date(iso)` -> `DateTime(serial)` (see `date_parts_to_excel_serial`), `Cell::Formula { formula, value }` -> `Formula(formula)`, `OdsError::Invalid` -> `ExcelError::InvalidFormat` (limit errors are the `TooMany*`/`FileTooLarge` variants). Full tables in README.md and DOCUMENTATION.md.
- Added: `Excel::read_path`, `Spreadsheet::from_bytes_with_limits`, `Spreadsheet::sheet_names`, `date_parts_to_excel_serial` (inverse of `excel_serial_to_date_parts`), `Cell: From<i32/u32/usize/f32>`.
- Dependencies: `quick-xml` 0.42 is now a direct dependency (the ODS codec; already in the tree via calamine at the same version). The unused direct `serde` dependency is dropped (it was never used in `src/`; calamine still pulls `serde` transitively, but its `derive` feature and `serde_derive` leave the plain tree). Plain-install dependency count goes 82 -> 81 unique crates; with the `laravel` feature it stays 309. Corrections to the 0.4.0 entry below: `serde_json` was not a dependency at all, and `rupirate-spreadsheet-ods` 0.2.0 was published on crates.io on 2026-12-17 — the "not on crates.io" wording was stale. It is now deprecated in favour of this crate.
- Docs: README and DOCUMENTATION.md cover the unified API, the reader/writer builders, ODS read/write, and migration from both predecessors; the "which crate" comparison is now "this one".

## 0.4.0 — 2026-12-17

- Breaking: framework integration is no longer default. A plain install (`default = []`) is framework-free: the typed API, the `simple` module, `Excel::default()`, and a plain `ExcelConfig` struct (`ExcelConfig::default()` gives the same defaults as before), with no Laravel Rust in the dependency tree. The `laravel` feature (`features = ["laravel"]`) adds `ExcelServiceProvider`, the environment-backed `ExcelConfig` section, and `download_xlsx`/`download_csv`/`download_tsv`. Existing Laravel Rust users must enable the feature; no other signatures changed.
- Merged: `rupirate-simple-excel` is now the `simple` module (`rupirate_excel::simple`), with `SimpleExcel`, `SimpleExcelReader`, `SimpleExcelWriter`, and `SimpleExcelError` also re-exported at the crate root. `Sheet` and `ReadLimits` stay at `rupirate_excel::simple::Sheet` / `rupirate_excel::simple::ReadLimits` because the root already has typed types with those names. Simple vocabulary and signatures are unchanged; only import paths move. `rupirate-simple-excel` is deprecated in favour of this crate.
- Dependencies: `zip` is now a runtime dependency (the `simple` XLSX writer streams a minimal workbook zip); `laravel-rust` is optional behind the `laravel` feature. `calamine`, `csv`, `rust_xlsxwriter`, `serde`, `serde_json`, and `thiserror` remain core.
- Docs: README and DOCUMENTATION.md now cover the framework-free install, the `laravel` opt-in, the `simple` module, and which crate to use versus `rupirate-spreadsheet-ods` (the only ODS writer within rupirate, not on crates.io; ODS and XLS are read-only here — earlier wording implying ODS/XLS writing was wrong).

## 0.3.0 — 2026-12-15

- Breaking: `Row.headings` is now `Arc<Vec<String>>` instead of `Rc`, so rows are `Send`/`Sync` and can cross await points in handlers. The `*_with_limits` readers take a `ReadLimits` (rows, columns, total cells) instead of a bare `max_rows`. `ExcelConfig` gains `max_columns` (`EXCEL_MAX_COLUMNS`) and `max_cells` (`EXCEL_MAX_CELLS`); `ExcelError` gains `TooManyColumns` and `TooManyCells`.
- Security: column and total-cell limits bound wide-row and many-sheet expansions a row limit cannot; dimensions are checked before the parsed range is cloned. Chunked CSV imports now enforce the file-size, row, column, and cell limits they previously skipped. Hostile CSV delimiters (quote, line terminator, non-ASCII) are errors or fall back to a comma instead of panicking in the csv crate; a hostile chunk size no longer pre-allocates unboundedly. CSV formula escaping also skips vertical-tab, form-feed, and BOM prefixes.
- Fixes: `Cell::as_i64` no longer saturates for huge numbers; date serials rounding past 9999-12-31 or across the fake leap day convert correctly; XLSX writes past the row/column limits and empty-workbook writes are errors instead of wrapped cells or a corrupt file; `set_column_width` ignores out-of-range columns instead of wrapping. `from_typed_rows` and `invalid_row` are re-exported at the crate root; `DocumentProperties` gains subject/category/keywords/comment builders. `DOCUMENTATION.md` now ships in the published crate.
- Includes the prepared 0.2.2 dependency update: calamine 0.38 -> 0.40 (RUSTSEC-2026-0628), dev-dependency zip 2 -> 9.

## 0.2.2 — 2026-12-15

- Security: calamine 0.38 -> 0.40, fixing RUSTSEC-2026-0628 (crafted .xls/.xlsb/.ods files could panic or force unbounded allocations). Dev-dependency zip 2 -> 9, clearing six zip extraction advisories (RUSTSEC-2026-0367, -0368, -0369, -0429, -0545, -0548) from the test tree; zip was never a runtime dependency. No public API changes.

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
