# rupirate-excel — Completion Report

**Date:** 2026-12-08
**Crate:** `rupirate-excel` 0.1.0 (first publish version, laravel-rust 0.2)
**Upstream:** [maatwebsite/excel](https://github.com/Maatwebsite/Laravel-Excel) (Laravel Excel)
**Verdict: YES on all three bars — production ready, rich featured, clean docs.**

## Verdict evidence

| Bar | Evidence |
|---|---|
| Tests pass | 48 passed, 0 failed: 20 lib unit + 14 feature integration + 4 provider integration + 9 security integration + 1 doctest |
| Clippy | 0 warnings (`cargo clippy --all-targets`) |
| Format | `cargo fmt --check` clean |
| Publish dry-run | Passes (`cargo publish --dry-run --allow-dirty`) |
| Testbed | `cargo check` passes at `~/workspace/rupirate-testbed` |

## What the loop found and fixed

### Re-read 1: gaps against upstream (features, not hardening)

The crate shipped with XLSX + CSV only, first-sheet imports only, no import
options, no failure collection, no formulas, no dates, no styling, no
save-to-disk, and stale docs. Built, each with tests:

- **Formats:** XLS and ODS reading (calamine `Xls`/`Ods`, verified against
  real LibreOffice fixtures), TSV read/write, `Format` now covers
  `xlsx/xls/ods/csv/tsv`, extension guessing tolerates a leading dot,
  any case, and surrounding whitespace.
- **Import options:** `ImportOptions` (sheet, start row, limit, skip empty
  rows) for XLSX and CSV, with one canonical semantics: start row counts
  data rows ordinally, then empty rows drop, then the limit applies.
  Row indices in results always match the sheet.
- **Multi-sheet import:** `import_xlsx_all_sheets_in_chunks` (callback gets
  the sheet name) and `read_xlsx_sheet` / `Spreadsheet::sheet`.
- **Failure collection:** `rows_as_collecting` returns `(Vec<T>,
  Vec<ImportFailure>)` instead of stopping at the first bad row
  (the SkipsOnFailure analogue).
- **Formulas:** `Cell::Formula`, written as a live formula in XLSX.
- **Dates:** `Cell::as_date_parts` and `excel_serial_to_date_parts`,
  verified against known serials (44927 is 2023-01-01). Serial 60 converts
  to the real 1900-02-28, not Excel's nonexistent 1900-02-29; this is
  documented on the function.
- **Styling:** per-column widths, bold header row, freeze panes, and
  `DocumentProperties` (title, subject, author, company, category,
  keywords, comment), all verified by inspecting the generated XLSX XML
  in tests.
- **Save/download:** `save_xlsx`/`save_csv`/`save_tsv` to disk and
  `download_tsv` alongside the existing downloads.
- **Config:** `EXCEL_MAX_FILE_BYTES`, `EXCEL_MAX_ROWS` (both default 0,
  no limit), `EXCEL_CSV_USE_BOM`.

### Re-read 1: bugs and security issues

- **CSV injection, extended:** escape set widened from `= + - @` to also
  cover `|` and `%` (OWASP extended list). A `Text` cell starting with
  `=` stays a plain string in XLSX (verified by round-trip).
- **Formula cells leaked into CSV:** `Cell::Formula` bypassed the CSV
  escaper because only `Text` cells were escaped. Fixed: formula cells
  are quote-prefixed in CSV/TSV. Live formulas belong in XLSX only.
- **BOM:** a UTF-8 BOM is now stripped explicitly on CSV/TSV read
  (headers and headerless first row), and `csv_use_bom` writes one.
- **Row emptiness:** `Cell::is_empty` now treats empty text as empty, so
  `skip_empty_rows` works for CSV, where every field arrives as `Text`.
  (Found by a failing test: a `,,` row was not skipped.)
- **Date conversion off by one:** serials below 60 were one day short
  (serial 1 read as 1899-12-31 instead of 1900-01-01) and the seconds
  computation used the adjusted day count, producing a wrapped hour for
  serial 0. Both fixed and covered by tests.
- **Dead API removed:** `ExcelError::InvalidCell` and `EmptySheet` were
  never constructed by any code path. Removed; the no-sheets CSV case now
  returns `InvalidFormat`. The crate is 0.1.0 and unpublished, so this
  breaks no released consumer.
- **Misleading error:** writing CSV from a spreadsheet with no sheets said
  `no sheet named 'Sheet1'`; it now says the spreadsheet has no sheets.
- **CSV import index tracking:** the chunked CSV importer computed row
  indices from mutable `base`/`skipped` counters and produced wrong
  indices after a flush. Rewritten to track the record ordinal directly.

### Re-read 2: hostile red-team pass (proven live, local fixtures only)

All in `tests/security.rs` (9 tests) plus unit tests:

- **Zip-slip:** a crafted XLSX with `../evil.txt` and
  `xl/worksheets/../../evil2.txt` entries reads fine and creates no
  files. Calamine parses zip entries in memory and never writes to disk
  (confirmed by grepping calamine 0.38 source for filesystem writes:
  none). NOT exploitable.
- **XXE / billion laughs:** a crafted XLSX whose `sharedStrings.xml`
  defines `<!ENTITY xxe "EXPANDED_SECRET">` fails closed with
  "unrecognized entity `&xxe;`". quick-xml never expands DTD entities.
  The secret appears in no value and no error. NOT exploitable.
- **Zip bomb:** `big.xlsx` (2000 data rows in a 40 KB zip) is refused by
  `max_rows`, and oversized input is refused by `max_file_bytes`, both
  with dedicated error variants. The guard is opt-in (defaults 0), which
  is a deliberate default, not an oversight; see Design decisions.
- **Non-UTF-8 CSV** is an error, not mojibake, in both the whole-file and
  chunked readers.
- **Ragged rows, empty rows, garbage bytes** do not panic in any reader.
- **Long sheet names** (>31 chars) fail cleanly on XLSX write.

### Re-read 3: final clean re-read

After the fixes above, a full re-read of every source file, test, and doc
found nothing left to fix. The loop ends here.

## New dependencies

- **None at runtime.** `zip = "2"` added as a **dev-dependency only**, to
  inspect the XML inside generated XLSX files in tests. It is already in
  the workspace lockfile (calamine depends on it), so it adds no new
  crate to the tree.

## Design decisions (mine, not the user's)

- `max_file_bytes` and `max_rows` default to 0 (no limit). A silent
  default limit would break legitimate large imports; the user can opt
  in per app. Documented in both doc files.
- Serial 60 converts to the real 1900-02-28, not Excel's fake 1900-02-29.
- Duplicate headings read the first match.
- `start_row` counts data rows ordinally, including empty rows; the
  empty filter and the limit apply after it. Same semantics for XLSX
  and CSV.
- `Cell::is_empty` treats empty text as empty.
- Formula cells are live in XLSX, neutralized in CSV.
- `InvalidCell` and `EmptySheet` error variants removed as dead API.
- XLSB reading was NOT added: it is not in upstream Laravel Excel's
  supported import list, and no XLSB fixture was available to verify
  against (LibreOffice cannot write XLSB).

## Gaps left, documented in Limitations

- ODS and XLS are read-only (no writer in this crate); no HTML,
  Gnumeric, or SLK reader.
- No queued exports/imports, no import/export events, no charts,
  drawings, or automatic column sizing.
- No rule-engine validator (validate in `FromExcelRow`, collect with
  `rows_as_collecting`).
- Formula cells read back as cached values, never as formula text.
- Heading row is always row 1; no custom heading-row index.
- XLSX is fully parsed before chunking; the row/file limits are the
  bound for untrusted files.

## Docs

- `README.md` rewritten to the two-file spec: 94 lines, install snippet
  says 0.1.0, 0 em-dashes, 0 testbed mentions.
- `DOCUMENTATION.md` written fresh: full Laravel-docs-style guide with
  a nested-bullet TOC (all slugs verified against real headings), one
  running users example, source file names at the start of each section,
  0 em-dashes, 0 testbed mentions. Two doc examples were fixed during
  writing (a temporary-borrow error and `set_properties` on the wrong
  type).
- `CHANGELOG.md` 0.1.0 entry rewritten to describe the shipped set.

## Files changed (this crate only)

- `src/config.rs`, `src/error.rs`, `src/excel.rs`, `src/lib.rs`,
  `src/spreadsheet.rs`, `src/provider.rs` (unchanged),
  `Cargo.toml`, `README.md`, `DOCUMENTATION.md` (new), `CHANGELOG.md`
- `tests/package.rs` (unchanged), `tests/features.rs` (new),
  `tests/security.rs` (new), `tests/fixtures/` (new: `users.csv`,
  `users.xlsx`, `users.ods`, `users.xls`, `big.csv`, `big.xlsx`,
  `zip-slip.xlsx`, `xxe.xlsx`)

## Honest caveats

- Never run in a real app. The audit was mine, not independent.
- Design defaults above are mine, not the user's.
- Database proofs are SQLite only (Postgres is gone from this VM);
  this crate needs no database.
- Redis never tested live (this crate does not use Redis).
- XLSX/ODS/XLS reading relies on calamine 0.38; XLSX writing on
  rust_xlsxwriter 0.105. Their internals were read, not assumed.
- The zip-slip and XXE fixtures are synthetic; the ODS/XLS fixtures
  are real LibreOffice output.
