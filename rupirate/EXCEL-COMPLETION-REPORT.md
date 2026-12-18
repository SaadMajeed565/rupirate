# rupirate-excel — completion report (sweep batch C, 2026-12-15)

## Verdict
Production-ready within stated caveats. Prepared **0.3.0** (minor bump, breaking — see below). Nothing published, pushed, or committed. Facade pin updated to `0.3` in `rupirate/Cargo.toml` (pin only).

## Before / after API
- Before: `Row.headings: Rc<Vec<String>>` (rows not `Send`); `*_with_limits(bytes, has_headers, max_rows: usize)`; config limits rows/file only; `from_typed_rows`/`invalid_row` only reachable via submodules.
- After: `Row.headings: Arc<Vec<String>>`; new `ReadLimits { max_rows, max_columns, max_cells }` builder taken by all `*_with_limits` readers; `ExcelConfig.max_columns` (`EXCEL_MAX_COLUMNS`) + `max_cells` (`EXCEL_MAX_CELLS`); `Excel::limits()`; `ExcelError::TooManyColumns`/`TooManyCells`; `from_typed_rows` + `invalid_row` re-exported at crate root; `DocumentProperties` subject/category/keywords/comment builders. Breaking changes are the reason for 0.3.0 instead of riding prepared 0.2.2 (calamine 0.40 update included).

## Hostile-pass fixes (with tests in tests/security.rs)
- Wide-row / many-sheet expansion: column + total-cell limits; workbook dimensions checked from the calamine range before cloning into owned cells; CSV checked per record while streaming.
- Chunked CSV import previously skipped **all** configured limits (file size, rows): now enforces file/row/column/cell limits.
- Hostile CSV delimiter (quote, CR/LF, non-ASCII, NUL) panicked inside the csv crate: now an error on the direct API, comma fallback from config. Hostile chunk size (`usize::MAX`) pre-allocation capped.
- CSV formula escaping also skips VT/FF/BOM prefixes. Existing zip-slip, XXE, formula-injection fixtures still pass.
- `Cell::as_i64` saturated silently for huge numbers (1e30 -> i64::MAX): now `None` out of range. Date serials rounding past 9999-12-31 / across the fake leap day fixed. XLSX writes past 1,048,576x16,384 and empty-workbook writes are errors instead of wrapped cells/corrupt file. `set_column_width` no longer wraps column 65536 onto column 0.
- `DOCUMENTATION.md` was missing from the crate `include` list: added.

## Tests
53 passed (48 inherited + 5 new hostile tests), `cargo test -p rupirate-excel -j 2` in the workspace. Binary fixtures under tests/fixtures/ are used by features/security tests and are known missing from GitHub (handled separately; not deleted).

## Overlap recommendation (excel vs simple-excel vs spreadsheet-ods)
Keep all three, with the positioning already in the docs made explicit: **excel** = Laravel-integrated, typed cells, chunked imports, row mapping, downloads (maatwebsite shape); **simple-excel** = framework-free strings-only Spatie shape, no laravel-rust dependency; **spreadsheet-ods** = the only ODS *writer* (excel reads ODS but cannot write it) and framework-free. Merging would force laravel-rust + rust_xlsxwriter on simple-excel users or delete the ODS writer. Recommendation only; user decides.

## Caveats / needs from user
- Own audit, not independent; never run in a real app.
- calamine expands the archive before dimension checks run, so `max_file_bytes` remains the first bound for untrusted files; defaults are still unlimited (0) to avoid breaking existing users — set all four limits for uploads.
- Approve the 0.3.0 breaking bump + facade pin before ship.
