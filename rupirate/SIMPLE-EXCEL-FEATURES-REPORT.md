# rupirate-simple-excel: Features Report

Upstream: Spatie `spatie/simple-excel` v3 (PHP, OpenSpout). The crate
mirrors that package in Rust: deliberately simple spreadsheet read/write
as rows of strings, no formulas, no styling beyond a bold header row.

## Gap analysis against upstream v3

| Upstream feature | Before | After |
| --- | --- | --- |
| Read CSV and XLSX | Yes, first sheet only | Yes, plus XLS and ODS via calamine |
| Read XLS and ODS | No | Yes, `read_xls`, `read_ods`, `read` dispatch |
| Reader builder (`SimpleExcelReader`) | No | Yes: `create`, `get_rows`, `get_headers`, `sheet_names` |
| `noHeaderRow` | No | Yes, rows keyed by column index |
| `useHeaders` | No | Yes, overrides file headers |
| `headerOnRow` | No | Yes, zero-based header row |
| `trimHeaderRow` | No | Yes |
| `headersToSnakeCase` | No | Yes, Laravel-style snake case |
| `useDelimiter` (reader) | No | Yes, plus `use_field_enclosure` |
| `skip` / `take` | No | Yes, on data rows |
| `fromSheet` / `fromSheetName` | No | Yes, index or name, `SheetNotFound` otherwise |
| Lazy rows (`getRows` generator) | No | Yes for CSV: `rows_lazy` iterator |
| Writer builder (`SimpleExcelWriter`) | No | Yes: `create`, `add_row`, `add_rows`, `add_header` |
| `addRow` with map keys as header | No | Yes, `add_row_map`, keys in given order |
| `noHeaderRow` (writer) | No | Yes |
| `createWithoutBom` | No | Yes, `create_without_bom`; `create` writes a BOM |
| Multi-sheet write | No | Yes, `add_new_sheet`, `name_current_sheet`, `write_sheets` |
| Row and header styling | No | Bold header row only, `set_header_bold`, XLSX only |
| Stream download (`streamDownload` / `toBrowser`) | No | Rust equivalent: `write_to` into any `Write` sink |
| `flush` for large writes | No | Not needed: CSV and XLSX writes stream row by row |
| `getPath` | No | Yes, `get_path` |
| Delimiter option on writer | No | Yes, `use_delimiter`, plus `use_field_enclosure` |
| Read limits for untrusted files | No | Yes, `ReadLimits`: file size, row count, uncompressed size |

## Deliberately not built

- `preserveEmptyRows` (upstream reader option). The `csv` crate skips
  blank lines unconditionally, and keeping them would need a custom CSV
  parser. Blank lines are skipped and documented.
- Full OpenSpout styling (fonts, colors, row heights, column widths).
  The crate is a simple port, so only a bold header row is built.
  Anything more belongs in `rupirate-excel`.
- XLS and ODS writing. Upstream writes ODS; hand-building an ODS writer
  is a large lift and `rupirate-excel` already covers richer exports.
  Reading both formats is built, writing them returns
  `UnsupportedFormat`.
- `headerRowFormatter` and `useDelimiter` on the writer were removed in
  upstream v3, so they are not ported either.

## Security findings fixed in this loop

- CSV injection escaping corrupted negative numbers: `-42` was written
  as `'-42`. Plain finite numbers are now exempt from escaping.
- Escaping missed `|` and `%` (OWASP vectors, also in `rupirate-excel`).
  Both are escaped now.
- XLSX writer wrote `NaN`, `inf`, and `-inf` as `<v>` numbers, which is
  an invalid workbook. Numbers are now written only when the string is
  the canonical decimal form (`"42"`, `"1.5"`, `"-42"`).
- The same canonical rule fixes data loss: `"007"`, `"1.50"`, `"1e5"`,
  and `"+42"` used to read back changed (`"7"`, `"1.5"`, `"100000"`,
  `"42"`). They now stay strings and round-trip unchanged.
- Sheet names were not validated. Names over 31 characters, names with
  `[ ] : * ? / \`, and duplicate names produced files Excel rejects.
  They now return `InvalidSheetName` and no file is created.
- Control characters (`\x00` and friends) in cells produced invalid
  XML. They are stripped on write; tab, newline, and carriage return
  are kept.
- The whole sheet XML string and the whole zip were buffered in memory.
  Rows now stream into the zip entry one at a time, the zip writes
  straight to the file, and `write_to` uses a non-seeking streaming
  zip writer.
- No size or row limits existed. `ReadLimits` adds `max_file_bytes`,
  `max_rows`, and `max_uncompressed_bytes`, checked before parsing for
  zip-based files.
- Zip-slip was checked and is not applicable: calamine reads zip entries
  by name into memory and never extracts to disk. A red-team test with
  a `../` entry proves no file escapes.

## Overlap with rupirate-excel

`rupirate-excel` is the full spreadsheet crate: typed cells, formulas,
dates, chunked imports, styling, and five formats. This crate is the
simple one: rows of strings, a fluent reader and writer, lazy CSV
streaming, and no Laravel Rust dependency at all. It adds value where
an app only needs to read or write plain rows without pulling in the
full export engine. Anything typed, styled, or formula-driven belongs
in `rupirate-excel`, and the docs say so.

## Design decisions (mine, not the user's)

- All cells are strings. Numbers are detected only by the canonical
  decimal rule, so user text is never silently rewritten.
- `SimpleExcel::write_csv` stays BOM-free for backward compatibility;
  the builder `create` writes a BOM to match upstream, and
  `create_without_bom` skips it.
- `rows_lazy` streams CSV only and errors for workbooks, instead of
  faking laziness over a fully loaded sheet.
- Read limits are off by default and opt-in per reader, so existing
  callers see no behavior change.
- Dates read from real Excel files come back as serial numbers
  (verified against LibreOffice output), because calamine reports them
  that way. The docs state this.
- No new runtime dependency was added. `zip` appears under
  `[dev-dependencies]` only, so integration tests can inspect the XLSX
  zip; it was already a runtime dependency.
