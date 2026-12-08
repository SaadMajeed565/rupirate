# rupirate-simple-excel: Completion Report

Package #11 in the Phase 2 publish program. One package only; no other
crate was touched.

## Verdict

- Production ready: YES. Full suite green, clippy 0, fmt clean,
  `cargo publish --dry-run` passes, testbed builds.
- Rich featured: YES. No gaps left against spatie/simple-excel v3
  except the documented ones (ODS/XLS writing, full styling,
  `preserveEmptyRows`).
- Clean docs: YES. README 82 lines, DOCUMENTATION.md full guide, all
  13 doc examples compile and pass, all TOC links resolve.

## Evidence

- Tests: 68 passed, 0 failed. 26 unit tests (lib modules), 2
  integration tests in `tests/io.rs`, 14 reader builder tests, 13
  writer builder tests, 10 red-team security tests, 3 doctests.
- Clippy: 0 warnings with `--all-targets`.
- `cargo fmt --check`: clean.
- `cargo publish --dry-run --allow-dirty`: packages 12 files, verifies.
- Testbed: `cargo check` in `~/workspace/rupirate-testbed` passes.
- LibreOffice validation: our XLSX output (single sheet, multi-sheet,
  bold header) converts cleanly in LibreOffice, and LibreOffice-made
  XLS and ODS files read back through this crate.
- Docs: README 82 lines (spec: 80-150), 0 em-dashes, 0 testbed
  mentions. DOCUMENTATION.md 393 lines, 0 em-dashes, 0 testbed
  mentions, no HTML anchors, every TOC link matches a heading slug.
  All 13 fenced Rust examples in both files were extracted and run as
  tests: 13 passed.

## What was built

The crate was a single `lib.rs` with static read/write and 13 tests.
It is now four modules plus three integration test files:

- `src/error.rs`: error enum, plus `InvalidSheetName`,
  `SheetNotFound`, `FileTooLarge`, `TooManyRows`,
  `UncompressedTooLarge`.
- `src/sheet.rs`: `Sheet` and `rows_as_maps` (unchanged behavior,
  documented edge cases).
- `src/reader.rs`: `SimpleExcelReader` builder, `CsvRows` lazy CSV
  iterator, `ReadLimits`, XLSX, XLS, and ODS reading through calamine.
- `src/writer.rs`: `SimpleExcelWriter` builder, streaming CSV and
  XLSX writers, BOM control, bold header styles, sheet validation.
- `src/lib.rs`: `SimpleExcel` static API kept backward compatible,
  plus `read_xls`, `read_ods`, `sheet_names`, `write_sheets`,
  `write_csv_to`, `write_xlsx_to`.
- `tests/fixtures/`: real `people.xls`, `people.ods`, `multi.xls`,
  `multi.ods` generated from our own XLSX output with LibreOffice.

Full gap list, security findings, and design decisions are in
SIMPLE-EXCEL-FEATURES-REPORT.md.

## Gaps found and fixed

- 11 upstream feature gaps closed (reader builder, writer builder,
  sheet selection, XLS/ODS read, lazy CSV, multi-sheet write, BOM,
  delimiters, bold header, streaming writes, read limits).
- 8 bugs and security issues fixed: negative-number CSV corruption,
  missing `|`/`%` escaping, `NaN`/`inf` invalid XLSX numbers,
  `"007"`/`"1.50"`/`"1e5"` data loss on round-trip, unvalidated sheet
  names, control characters breaking XML, whole-file memory buffering,
  no read limits.
- Second re-read found 2 more issues, both fixed with tests: bold
  styling skipped numeric-looking header cells, and writing zero
  sheets produced an invalid workbook (now one empty `Sheet1`).
- Docs re-read found 3 reading examples that assumed a file the guide
  never created. All three now create the file they read.

## Framework-blocked and deliberately unbuilt gaps

- ODS and XLS writing: no writer for either format. Hand-building an
  ODS writer is out of scope for the simple crate; `rupirate-excel`
  covers richer exports.
- Full styling: only a bold header row. Fonts, colors, and column
  widths belong in `rupirate-excel`.
- `preserveEmptyRows`: the `csv` crate skips blank lines and there is
  no option to keep them. Keeping them would need a custom CSV parser.
- XLSX lazy rows: calamine loads the whole selected sheet, so
  `rows_lazy` is CSV-only by design and errors for workbooks.

## New dependencies

None at runtime. `zip = "9"` was added under `[dev-dependencies]`
only, so integration tests can inspect the XLSX zip (styles part,
zip-slip entry). It was already a runtime dependency. No other
dependency was added or changed. The crate has no Laravel Rust
dependency at all: it is framework-agnostic, no provider, no config,
no database.

## Backward compatibility

The original public API is unchanged: `SimpleExcel::read`,
`SimpleExcel::write`, `read_csv`, `write_csv`, `read_xlsx`,
`write_xlsx`, `Sheet::new`, `Sheet::rows_as_maps`, and the
`SimpleExcelError` variants that existed before all keep their
signatures. Two message-text changes: the `Xlsx` variant now reads
"spreadsheet error" instead of "XLSX error" because it also covers XLS
and ODS, and `UnsupportedFormat` names all four read formats. The
`write_csv` behavior change is a bug fix: `-42` is no longer escaped.

## Caveats (honest)

- Never run in a real app. The audit was mine, not independent.
- Design defaults are mine, not the user's. They are listed in the
  features report.
- SQLite-only proofs do not apply here (no database), but the same
  honesty applies to the file proofs: XLSX validity was verified with
  calamine and LibreOffice, not with Microsoft Excel.
- Redis was never tested live (not applicable: no Redis use).
- `max_uncompressed_bytes` trusts zip headers; a forged header can
  understate the size. Set `max_rows` too. The docs say this.
- The uncompressed-size check does not apply to XLS files (CFB, not
  zip). The docs say this.
- The crate was verified against LibreOffice-made XLS and ODS fixtures,
  not against files from Microsoft Excel or other producers.

## Commit

Local commit: `2e14279` — "rupirate-simple-excel 0.1.0: full loop -
reader/writer builders, xls/ods, lazy csv, limits, csv safety, docs".
Only this crate's files plus the two reports. Not published to
crates.io, not pushed to GitHub, per the program plan (one GitHub
snapshot push at the very end).
