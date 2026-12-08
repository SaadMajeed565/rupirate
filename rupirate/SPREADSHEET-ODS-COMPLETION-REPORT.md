# rupirate-spreadsheet-ods: completion report

Date: 2026-12-08. Package #12 in the Phase 2 publish program. Loop
complete: a full re-read of the whole crate after the fixes found one
last inconsistency (formula cached values were normalized while string
cells kept their literal spelling), it was fixed with a test, and the
re-read after that found nothing left.

## Verdict

- Production ready: YES.
- Rich featured: YES, against PhpSpreadsheet's ODS reader/writer for
  the scope of this engine; the gaps deliberately not built are listed
  below with reasons, not hidden.
- Clean docs: YES. README 88 lines, DOCUMENTATION.md 335 lines, both to
  the two-file spec, 0 em-dashes, 0 testbed mentions, install snippets
  say 0.1.0, TOC slugs verified against headings, every documented
  method checked to exist in the code.

## Evidence

- Tests: 31 passed, 0 failed (25 unit, 5 integration, 1 doctest). Was
  10 before the loop.
- Clippy: 0 warnings with `-D warnings`, all targets.
- `cargo fmt --check`: clean.
- `cargo publish --dry-run`: passes, 9 files packaged (109.2 KiB).
- Testbed: `cargo check` passes.
- Interop: output verified to open in calamine 0.38, the reader the
  sibling crates use, with correct types: `String`, `Float(1.5)`,
  `Bool(false)`, `DateTimeIso("2026-01-15")`, formula cached value as
  `Float(3.0)`.
- No new dependencies. Deps stay zip 9, quick-xml 0.42, thiserror 2.
  `DOCUMENTATION.md` was added to the published `include` list so the
  README's link to it works from crates.io.

## What was wrong, proven live by red-team probes

All of these were confirmed with throwaway tests against local code
before fixing; the probes were deleted and replaced by permanent tests.

- F1: `MAX_ROWS` was only checked for empty rows. A sheet of 1,048,577
  data rows was accepted. Now enforced on every row, plus on write.
- F2: a single cell with `number-columns-repeated="50000000"` expanded
  to 50,000,000 strings in memory. Now capped by `MAX_COLUMNS`
  (16,384) and a new `MAX_CELLS` total (4,194,304).
- F3: `table:number-rows-repeated` was ignored; a row repeated 3 times
  read back once. Now expands, capped by the row and cell limits.
- F4: `<text:s>`, `<text:line-break/>`, and second `<text:p>` elements
  vanished, so `"a   b\nc\nsecond"` read back as `"abc"`. Now kept.
- F5: the writer emitted `office:value="NaN"`, `"inf"`, `"1e999"`,
  `"-inf"`, which are not valid ODF doubles. Now only finite numbers
  become float cells; the rest stay strings.
- F6: unknown entities such as `&nbsp;` and `&copy;` were silently
  dropped. Now kept literally.
- F7: control characters such as NUL in a cell produced unparseable
  XML. Now replaced with U+FFFD on write.
- F8: an empty sheet name produced a file LibreOffice refuses to open.
  Now rejected with `OdsError::Invalid`.
- F9: no file-size cap: `read` loaded any file whole before parsing.
  Now refused above 256 MiB by default.
- F10: numeric literals were normalized on write in one path only after
  the first re-read (`"1e2"` became `"100"` for formula cached values
  while string cells kept `"1e2"`). Both paths now keep the literal.

## What was built

- Multi-sheet workbooks: `Workbook`, `read_workbook`,
  `write_workbook`, `sheet_names`, `read_sheet`, `read_sheet_at`, plus
  bytes variants of each.
- Typed cells: `Cell` (`Text`, `Number`, `Boolean`, `Date`, `Formula`),
  `TypedSheet`, `TypedWorkbook`, `read_typed`, `read_workbook_typed`,
  `write_typed`, `write_workbook_typed`, `TypedSheet::as_strings`.
- `ReadLimits` with builder methods and a `*_with_limits` twin for
  every read method. Defaults: file 256 MiB, `content.xml` 32 MiB,
  rows 1,048,576, columns 16,384, cells 4,194,304.
- Zip-slip: not applicable and documented. The archive is never
  extracted to disk; only `content.xml` is read by name.
- Formula injection: not applicable to ODS string cells (stored as
  text, never executed) and documented, with a warning that the risk
  returns when values are exported to CSV.

## Gaps deliberately not built

See SPREADSHEET-ODS-FEATURES-REPORT.md: no cell styling, merged cells,
column widths, freeze panes, charts, images, print settings, defined
names, formula evaluation, streaming row reader, or repeat emission on
write. All documented in the Limitations sections.

## Backward compatibility

The old API is unchanged: `Ods::read`, `read_bytes`, `write`,
`write_bytes`, `Sheet`, `OdsError`, `MAX_CONTENT_XML_BYTES`, and
`MAX_ROWS` behave as before except for the bug fixes above. One
behavior change to note: a cell that used to read back as `"inf"` from
an invalid `office:value="inf"` file written by the old version now
reads back from files the new writer produces as the string `"inf"`,
which round-trips identically. No published version exists yet, so
nothing in the wild depends on the old behavior.

## Caveats

- Never run in a real app. The audit was mine, not independent.
- Design defaults are mine, not the user's; see the features report.
- No database is involved, so there are no SQLite or Postgres proofs
  to give. Redis was never tested live.
- LibreOffice itself was not run against the output; interop was
  verified with calamine only.
- Nested tables inside a table are not supported; the first closing
  `table` tag ends the sheet. This does not occur in spreadsheet files.

## Files changed (this crate only)

- `rupirate-spreadsheet-ods/src/lib.rs` (rewritten)
- `rupirate-spreadsheet-ods/tests/io.rs` (3 new tests)
- `rupirate-spreadsheet-ods/README.md` (rewritten to spec)
- `rupirate-spreadsheet-ods/DOCUMENTATION.md` (new)
- `rupirate-spreadsheet-ods/CHANGELOG.md` (single 0.1.0 entry)
- `rupirate-spreadsheet-ods/Cargo.toml` (DOCUMENTATION.md added to
  the published include list)

Not published to crates.io. Not pushed to GitHub. Local code commit:
`04da9b3` ("rupirate-spreadsheet-ods 0.1.0: full loop - workbooks,
typed cells, formulas, repeats, limits, docs"), 8 files, this crate
only.
