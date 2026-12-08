# rupirate-excel — Features Report

**Date:** 2026-12-08
**Upstream:** [maatwebsite/excel](https://github.com/Maatwebsite/Laravel-Excel)

## Upstream feature map

| Upstream concern | Status in this crate |
|---|---|
| `FromCollection`, `FromArray`, `FromQuery` (export sources) | `Spreadsheet::from_rows`, `from_typed_rows`, `Sheet` model |
| `WithHeadings`, `WithMapping` | `ToExcelRow::headings` + `to_row` |
| `WithTitle`, `WithMultipleSheets` (export) | Sheet names, `Spreadsheet::add_sheet` |
| `WithColumnWidths`, `WithStyles` | `set_column_width`, `set_bold_header`, `freeze_panes` / `freeze_header_row` |
| `ShouldAutoSize` | NOT BUILT: no text measuring in the writer; widths are set by hand |
| `WithProperties` | `DocumentProperties` (title, subject, author, company, category, keywords, comment) |
| `WithDrawings`, `WithCharts` | NOT BUILT: out of scope for this loop |
| `WithCustomCsvSettings` | Delimiter + BOM (`csv_use_bom`); enclosure/escape char not exposed |
| `WithPreCalculateFormulas`, `WithFormula` | `Cell::Formula` written as a live formula in XLSX |
| `WithStrictNullComparison` | N/A: cells are typed in Rust |
| `WithCustomValueBinder` | N/A: `Cell` conversions cover it |
| `Excel::download`, `Excel::store`, `Excel::raw` | `download_*`, `save_*`, `write_*` |
| `ToCollection`, `ToModel`, `ToArray` | `rows_as` with `FromExcelRow`; `Vec<Cell>` / `Vec<String>` built in |
| `WithHeadingRow` | Heading row is row 1; no custom index (documented gap) |
| `WithBatchInserts`, `WithUpserts` | Caller-side: the chunk callback inserts |
| `WithChunkReading` | `import_xlsx_in_chunks`, `import_csv_in_chunks` |
| `WithStartRow`, `WithLimit`, `SkipsEmptyRows` | `ImportOptions` |
| `WithMultipleSheets` (import) | `import_xlsx_all_sheets_in_chunks`, named-sheet import |
| `WithValidation`, `SkipsOnFailure` | No rule engine; `rows_as_collecting` collects `ImportFailure`s |
| `WithCalculatedFormulas` | Readers return cached values (calamine); formulas are never evaluated |
| `WithMappedCells` | `Sheet::get(row, col)` |
| `WithReadFilter` | Covered in practice by sheet selection, start row, and limit |
| `WithProgressBar` | The chunk callback is the progress hook |
| `WithEvents` | NOT BUILT: no event wiring in this crate |
| `ShouldQueue` (queued import/export) | NOT BUILT: no queue integration in this crate |
| `WithFormatData` | Dates: `as_date_parts`, `excel_serial_to_date_parts` |
| Import formats xlsx, xls, ods, csv, tsv, html, gnumeric, slk | xlsx, xls, ods, csv, tsv read; html/gnumeric/slk NOT BUILT (no reader in deps) |
| Export formats xlsx, csv, tsv, ods, xls, html, pdf | xlsx, csv, tsv write; ods/xls read-only; html/pdf NOT BUILT |

## What was built in this loop

- XLS and ODS reading with real LibreOffice fixtures; TSV read/write.
- `ImportOptions` and all-sheets import; `rows_as_collecting`.
- `Cell::Formula`; date serial conversion (including the serial-60
  leap-year quirk, documented).
- Column widths, bold header, freeze panes, document properties.
- `save_*` to disk; `download_tsv`.
- CSV formula-injection escaping (extended set, formula cells included),
  BOM handling, non-UTF-8 rejection.
- `EXCEL_MAX_FILE_BYTES` / `EXCEL_MAX_ROWS` limits with dedicated
  error variants.
- 48 tests: 20 lib, 14 feature, 4 provider, 9 security, 1 doctest.
  Security fixtures: `zip-slip.xlsx`, `xxe.xlsx`, `big.xlsx`
  (2000 rows in 40 KB), `users.ods`, `users.xls`.

## Deliberately not built

- Queued exports/imports and events: would need queue-job
  serialization and an event system this crate does not have.
- Charts, drawings, auto-sized columns: large surface, no user ask.
- XLSB reading: not in upstream's supported import list, and no
  fixture was available to verify against.
- HTML/Gnumeric/SLK import and ODS/XLS/PDF export: no suitable
  reader/writer in the dependency tree.
- Rule-engine validation: the Rust shape is validation inside
  `FromExcelRow` plus failure collection, not Laravel validator rules.
