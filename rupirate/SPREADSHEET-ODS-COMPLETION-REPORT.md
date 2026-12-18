# rupirate-spreadsheet-ods — completion report (sweep batch C, 2026-12-15)

## Verdict
Production-ready within stated caveats. Prepared **0.2.0** (minor bump, breaking — see below). Nothing published, pushed, or committed. Facade pin updated to `0.2`.

## Before / after API
- Before: `ReadLimits` capped content.xml/rows/columns/cells-per-sheet/file only.
- After: `ReadLimits` gains `max_sheets` (default 1,024) + `max_workbook_cells` (default 8,388,608) with builders and `MAX_SHEETS`/`MAX_WORKBOOK_CELLS` constants. Single-file crate (lib.rs) kept: the `Ods` facade + Sheet/Workbook/TypedSheet/TypedWorkbook/Cell concept split is clean at the API level. Breaking struct addition is why this is 0.2.0.

## Hostile-pass fixes (with tests in tests/io.rs)
- **Many-sheet blowup**: per-sheet caps left total expansion unbounded (200 sheets x 100k repeated rows in a tiny file). Sheet count + workbook cell total now capped, including in `sheet_names`.
- Repeat counts (`number-rows/columns-repeated = usize::MAX`) overflowed arithmetic: checked math now. `text:s text:c="huge"` allocated that many spaces: capped at the content limit.
- Path reads were stat-then-read (TOCTOU past the size limit): now capped while streaming. `max_content_xml_bytes + 1` overflow fixed.
- Nested tables corrupted the outer sheet: depth-tracked. CDATA cell text was dropped: now read. Covered (merged) cells shifted columns: now empty cells.
- Typed `Cell::Text("42")` was written as a float and read back as a number: typed text is always a string cell now.
- Significant whitespace written raw is collapsed by LibreOffice: now `text:s`/`text:tab`/`text:line-break`; CR via character reference.
- Writer refuses empty workbooks, duplicate case-insensitive sheet names, rejected name characters, and dimensions past reader ceilings.

## Tests
37 passed (31 inherited + 6 new), `cargo test -p rupirate-spreadsheet-ods -j 2` in an isolated crate copy (workspace lock starved). No binary fixtures needed (hostile archives built in-test; `zip` added as dev-dependency).

## Overlap recommendation
Keep: it is the only ODS writer in an isolated crate copy (workspace lock starved) (excel and simple-excel read ODS via calamine but cannot write it), framework-free, with typed cells. See EXCEL-COMPLETION-REPORT.md. Recommendation only.

## Caveats / needs from user
- Own audit, not independent; never run in a real app; LibreOffice round-trip not tested live (whitespace encoding follows the ODF spec LibreOffice writes).
- Writer cell-total validation approximates ragged sheets as rows x widest row, so a very ragged workbook near the cap can be refused conservatively.
- Approve the 0.2.0 breaking bump + facade pin before ship.
