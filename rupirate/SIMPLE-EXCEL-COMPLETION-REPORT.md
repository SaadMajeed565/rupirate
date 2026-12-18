# rupirate-simple-excel — completion report (sweep batch C, 2026-12-15)

## Verdict
Production-ready within stated caveats. Prepared **0.2.0** (minor bump, breaking — see below). Nothing published, pushed, or committed. Facade pin updated to `0.2`.

## Before / after API
- Before: `ReadLimits { max_file_bytes, max_rows, max_uncompressed_bytes }`; errors had no column/cell/options variants.
- After: `ReadLimits` gains `max_columns` + `max_cells` with builders; `SimpleExcelError` gains `TooManyColumns`, `TooManyCells`, `InvalidCsvOptions`. Entry points unchanged (`SimpleExcel` flat API + `SimpleExcelReader`/`SimpleExcelWriter` builders — clean separation, kept). Breaking additions are why this is 0.2.0 instead of riding prepared 0.1.6 (calamine 0.40 + dimension guard included).

## Hostile-pass fixes (with tests in tests/security.rs)
- Column/cell limits bound wide-row expansion in CSV, lazy CSV, and workbooks (dimensions checked before stringifying cells).
- `SimpleExcelReader::sheet_names` ignored reader limits while opening the workbook: now enforces file/uncompressed limits.
- Lazy CSV iterator: row limit now applies during header/skip phases, column/cell limits per record, `take(0)` no longer walks skip rows.
- Hostile delimiter/enclosure (equal, non-ASCII, terminator) panicked in the csv crate: now `InvalidCsvOptions`; a failed CSV write no longer truncates the existing file before validating.
- Zip entry count capped in the uncompressed-size check. Formula escaping skips VT/FF/BOM prefixes; plain numbers with trailing spaces round-trip.
- XLSX writer matches Excel sheet-name rules (case-insensitive duplicates, reserved `History`, leading/trailing apostrophes), refuses cells over 32,767 chars, preserves significant spaces (`xml:space="preserve"`) and CR (`&#13;`).
- `DOCUMENTATION.md` added to crate `include`.

## Tests
73 passed (68 inherited + 5 new), `cargo test -p rupirate-simple-excel -j 2` in an isolated crate copy (workspace lock starved). XLS/ODS binary fixtures under tests/fixtures/ known missing from GitHub (handled separately).

## Overlap recommendation
Keep alongside excel: framework-free, strings-only, Spatie simple-excel shape; excel is the typed/Laravel-integrated one. See EXCEL-COMPLETION-REPORT.md. Recommendation only.

## Caveats / needs from user
- Own audit, not independent; never run in a real app.
- Workbook parsing expands in calamine before dimension checks; set file + uncompressed + row/column/cell limits together for untrusted files. Limits remain opt-in (None default) for compatibility.
- Approve the 0.2.0 breaking bump + facade pin before ship.
