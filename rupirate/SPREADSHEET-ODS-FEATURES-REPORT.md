# rupirate-spreadsheet-ods: features report

Upstream: PhpSpreadsheet's ODS reader and writer (phpoffice/phpspreadsheet),
the reference ODS engine in the PHP world, judged through the ODS format
itself and through what the sibling crates already do. There is no PHP
package this crate ports line for line; it is the workspace's low-level
ODS engine, and the only ODS writer in the workspace.

## What the crate had before the loop

- One sheet, string cells only, numbers detected by `f64` parse.
- `Ods::read` / `read_bytes` / `write` / `write_bytes` only.
- A 32 MiB cap on decompressed `content.xml` (zip bomb), column-repeat
  expansion, entity resolution, and a `MAX_ROWS` constant.
- 10 tests (7 unit, 2 integration, 1 doctest).

## Gaps found against upstream, and what was built

| Gap | Status | Notes |
| --- | --- | --- |
| Multiple sheets | Built | `Workbook`, `read_workbook`, `write_workbook`, `sheet_names`, `read_sheet`, `read_sheet_at`, plus bytes variants |
| Typed cells (number, boolean, date) | Built | `Cell` enum, `TypedSheet`, `TypedWorkbook`, `read_typed`, `read_workbook_typed`, `write_typed`, `write_workbook_typed` |
| Formulas | Built | `Cell::Formula { formula, value }`, stored verbatim with cached result; never evaluated; string reader returns the cached result |
| Date and boolean cells from foreign files | Built | `office:date-value`, `office:boolean-value`, `office:time-value` read; percentage and currency read as numbers |
| Repeated rows | Built | `table:number-rows-repeated` expands on read (it was ignored) |
| Text runs | Built | `<text:s>` spaces, `<text:line-break/>`, `<text:tab/>`, multiple `<text:p>` joined with `\n` |
| Read limits for untrusted files | Built | `ReadLimits` with file size (256 MiB), XML size (32 MiB), rows (1,048,576), columns (16,384), total cells (4,194,304); every read has a `*_with_limits` twin |
| Sheet-name helpers | Built | `Workbook::sheet`, `Workbook::sheet_names`, `Sheet::new`, `TypedSheet::as_strings`, `Cell::to_display_string`, `Display`, `From` impls |
| `DOCUMENTATION.md` | Built | Full guide to the two-file spec |
| Numeric literal spelling | Built | `"1e2"` reads back as `"1e2"`, not `"100"`; same for formula cached values |

## Gaps deliberately not built

- Cell styling (bold, colors, fonts), merged cells, column widths, row
  heights, freeze panes. The writer produces plain tables and the reader
  ignores style information. This is the documented limitation; styling
  is the job of the higher-level `rupirate-excel` crate, and matching
  PhpSpreadsheet's full style engine is out of scope for this engine.
- Charts, images, print settings, defined names. Same reasoning.
- Formula evaluation. LibreOffice recalculates on open; this crate stores
  and returns formulas with their cached values only.
- A streaming row reader. The reader loads `content.xml` whole, capped
  at 32 MiB by default. Documented.
- The writer does not emit repeated rows or columns. It writes every
  cell out, so its files are larger than LibreOffice's for the same
  sheet. Documented.

## Overlap with the sibling crates

- `rupirate-excel` and `rupirate-simple-excel` both read ODS, through
  calamine, and neither writes ODS. This crate is the only ODS writer in
  the workspace, and the only ODS reader without a calamine dependency.
- The two siblings stay the right choice for multi-format work (CSV,
  XLSX, XLS, ODS in one API), headers, chunked imports, and styling.
  This crate is the right choice when the job is ODS only, when the
  dependency tree must stay small (zip, quick-xml, thiserror), or when
  ODS files must be written.
- No crate in the workspace depends on this one. The testbed compiles
  against it and still builds.

## Design defaults chosen by the builder (not the user)

- Limit defaults: file 256 MiB, `content.xml` 32 MiB (kept), rows
  1,048,576 (kept), columns 16,384, total cells 4,194,304. The row and
  column caps match the Excel ceilings; the cell cap bounds the
  worst-case memory of a fully expanded sheet.
- Control characters in written text are replaced with U+FFFD, not
  dropped and not rejected, so the document stays parseable and the
  replacement is visible.
- Unknown XML entities are kept literally (`&nbsp;` stays `&nbsp;`)
  instead of being dropped or erroring.
- `Cell::Date` stores the caller's string verbatim and never parses or
  validates it. Time values map to `Cell::Date` too.
- Formula strings are stored verbatim, including the namespace prefix
  (`of:=...`); the caller supplies the prefix.
- Empty sheet names are rejected on write; a file with no tables reads
  as a sheet named `Sheet1`.
