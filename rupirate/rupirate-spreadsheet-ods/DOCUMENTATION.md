# rupirate-spreadsheet-ods

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Reading a sheet](#reading-a-sheet)
- [Reading a whole workbook](#reading-a-whole-workbook)
- [Reading typed cells](#reading-typed-cells)
- [Writing a sheet](#writing-a-sheet)
- [Writing a workbook](#writing-a-workbook)
- [Writing typed cells](#writing-typed-cells)
- [Formulas](#formulas)
- [Repeated rows and columns](#repeated-rows-and-columns)
- [Spaces line breaks and paragraphs](#spaces-line-breaks-and-paragraphs)
- [Reading untrusted files](#reading-untrusted-files)
- [Errors](#errors)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

This crate reads and writes OpenDocument Spreadsheet (`.ods`) files, the format LibreOffice Calc uses. An ODS file is a ZIP archive, and its `content.xml` entry holds the tables. This crate reads that XML with quick-xml and writes a minimal valid ODS document with the `zip` crate.

You work with three ideas throughout this guide:

- A `Sheet` is one table: a name and rows of strings.
- A `Workbook` is every sheet in the file, in workbook order.
- A `Cell` is one typed value: text, a number, a boolean, a date, or a formula with its cached result.

The running example is a team roster. The `Roster` sheet holds a name, an age, whether the person is an admin, and the date they joined. You read it as strings when you only need display values, and as typed cells when the types matter.

```rust
use rupirate::spreadsheet_ods::{Cell, Ods};

let typed = vec![vec![
    Cell::Text("Ada".into()),
    Cell::Number(36.0),
    Cell::Boolean(true),
    Cell::Date("2026-12-08".into()),
]];
Ods::write_typed("/tmp/roster.ods", "Roster", &typed).unwrap();
```

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.2", features = ["spreadsheet_ods"] }
```

```bash
# Or with cargo:
cargo add rupirate --features spreadsheet_ods
```

Examples use the facade paths (`rupirate::spreadsheet_ods::`). If you installed the crate directly, use `rupirate_spreadsheet_ods::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-spreadsheet-ods = "0.1.4"
```

Or, from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-spreadsheet-ods = { path = "../rupirate-spreadsheet-ods" }
```

There is no provider registration, no config file, and no migration. The crate has no Laravel Rust dependency: depend on it from any Rust app.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

The string API is the shortest path. `Ods::write` writes rows as a single-sheet file, and `Ods::read` reads the first sheet back. The code lives in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::Ods;

let rows = vec![
    vec!["name".to_string(), "age".to_string()],
    vec!["Ada".to_string(), "36".to_string()],
];
Ods::write("/tmp/people.ods", "People", &rows).unwrap();
let sheet = Ods::read("/tmp/people.ods").unwrap();
assert_eq!(sheet.name, "People");
assert_eq!(sheet.rows, rows);
```

Every read has a bytes twin that takes ODS bytes in memory instead of a path: `read_bytes`, `read_workbook_bytes`, `read_typed_bytes`, and `sheet_names_bytes`. Every write has one too: `write_bytes`, `write_workbook_bytes`, `write_typed_bytes`, and `write_workbook_typed_bytes`.

## Reading a sheet

`Ods::read` reads the first sheet of a file. The result is a `Sheet` with a `name` and `rows`, each row a list of cell values as strings. The methods live in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::Ods;

let sheet = Ods::read("/tmp/roster.ods").unwrap();
assert_eq!(sheet.name, "Roster");
assert_eq!(sheet.rows[0][0], "Ada");
```

A number reads back as its text, so `36` reads back as `"36"`. A date reads back as its stored ISO value, so `2026-12-08` reads back as `"2026-12-08"`. A formula reads back as its cached result. A boolean reads back as `"true"` or `"false"`. When you need the types kept apart, use the typed reader in [Reading typed cells](#reading-typed-cells).

Trailing empty rows are dropped: a sheet that LibreOffice padded with blank rows reads back without them. A cell that holds no text reads back as an empty string.

## Reading a whole workbook

`Ods::read_workbook` reads every sheet in the file, in workbook order. The methods live in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::Ods;

let workbook = Ods::read_workbook("/tmp/roster.ods").unwrap();
assert_eq!(workbook.sheet_names(), vec!["Roster"]);
let roster = workbook.sheet("Roster").unwrap();
assert_eq!(roster.rows[0][0], "Ada");
```

`Workbook::sheet` returns the first sheet with that name, or `None`. `Workbook::sheet_names` lists the names in workbook order. `Workbook::new` builds a workbook from sheets, and `Workbook::single` builds one with a single sheet.

### Sheet names

`Ods::sheet_names` lists the sheet names without parsing the rows. Use it when you only need to know what a file holds.

```rust
use rupirate::spreadsheet_ods::Ods;

let names = Ods::sheet_names("/tmp/roster.ods").unwrap();
assert_eq!(names, vec!["Roster"]);
```

### One sheet by name or index

`Ods::read_sheet` reads one sheet by name, and `Ods::read_sheet_at` reads one by zero-based index. Both return `OdsError::Invalid` when the sheet is not there.

```rust
use rupirate::spreadsheet_ods::Ods;

let roster = Ods::read_sheet("/tmp/roster.ods", "Roster").unwrap();
assert_eq!(roster.name, "Roster");
let first = Ods::read_sheet_at("/tmp/roster.ods", 0).unwrap();
assert_eq!(first.name, "Roster");
```

## Reading typed cells

`Ods::read_typed` reads the first sheet as typed cells. The types live in `src/lib.rs` as the `Cell` enum.

```rust
use rupirate::spreadsheet_ods::{Cell, Ods};

let sheet = Ods::read_typed("/tmp/roster.ods").unwrap();
assert_eq!(
    sheet.rows[0],
    vec![
        Cell::Text("Ada".into()),
        Cell::Number(36.0),
        Cell::Boolean(true),
        Cell::Date("2026-12-08".into()),
    ]
);
```

The typed reader maps the stored value type to a variant. A float, percentage, or currency cell becomes `Cell::Number` with the stored value. A boolean cell becomes `Cell::Boolean` from `office:boolean-value`. A date or time cell becomes `Cell::Date` with the stored ISO string. Anything else becomes `Cell::Text`. A formula cell becomes `Cell::Formula`; see [Formulas](#formulas).

`TypedSheet::as_strings` flattens a typed sheet to a `Sheet` of display values. `Cell::to_display_string` gives one cell's display value: the text itself, the number as Rust formats an `f64`, `"true"` or `"false"`, the date string, or the formula's cached result. `Cell` also implements `Display`, and `From` for `String`, `&str`, `f64`, and `bool`, so you build typed rows without naming every variant.

`Ods::read_workbook_typed` reads every sheet as typed cells, in workbook order. `TypedWorkbook` has the same `sheet` and `sheet_names` helpers as `Workbook`.

## Writing a sheet

`Ods::write` writes rows as a single-sheet file. The writer lives in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::Ods;

let rows = vec![
    vec!["name".to_string(), "age".to_string()],
    vec!["Ada".to_string(), "36".to_string()],
];
Ods::write("/tmp/people.ods", "People", &rows).unwrap();
```

A cell that parses as a finite number is written as a float cell, so `"36"` is stored as a number and `"1.5"` as `1.5`. The original spelling is kept in the stored value, so `"1e2"` reads back as `"1e2"` and not `"100"`. A cell that does not parse as a number is written as a string cell.

A string cell that starts with `=`, `+`, `-`, or `@` is stored as a string cell and never executed. It reads back as the same text. See [Reading untrusted files](#reading-untrusted-files) for the warning about exporting values to CSV, where those same characters are dangerous.

### Numbers that are not numbers

`NaN`, `inf`, `-inf`, and overflowing exponents such as `1e999` parse as floats in Rust but are not valid ODF doubles, so the writer stores them as string cells. They round-trip as the same text.

Control characters other than tab, newline, and carriage return cannot appear in XML 1.0, so the writer replaces each one with U+FFFD, the replacement character. A cell holding `"a\x00b"` reads back as `"a\u{FFFD}b"`.

### Sheet names

A sheet name must not be empty: `Ods::write` with an empty name returns `OdsError::Invalid`. A sheet with more than 1,048,576 rows is rejected the same way.

## Writing a workbook

`Ods::write_workbook` writes one table per sheet. The methods live in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::{Ods, Sheet, Workbook};

let workbook = Workbook::new(vec![
    Sheet::new("Roster", vec![vec!["Ada".to_string()]]),
    Sheet::new("Notes", vec![vec!["Hired in December".to_string()]]),
]);
Ods::write_workbook("/tmp/roster.ods", &workbook).unwrap();
let back = Ods::read_workbook("/tmp/roster.ods").unwrap();
assert_eq!(back, workbook);
```

The file starts with the `mimetype` entry stored uncompressed, as the ODF spec requires, followed by `content.xml` and `META-INF/manifest.xml`. The output opens in LibreOffice and in calamine, the reader the sibling `rupirate-excel` and `rupirate-simple-excel` crates use.

## Writing typed cells

`Ods::write_typed` writes typed rows as a single-sheet file, and `Ods::write_workbook_typed` writes a typed workbook. The writers live in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::{Cell, Ods};

let rows = vec![vec![
    Cell::Text("Ada".into()),
    Cell::Number(36.0),
    Cell::Boolean(true),
    Cell::Date("2026-12-08".into()),
]];
Ods::write_typed("/tmp/roster.ods", "Roster", &rows).unwrap();
let back = Ods::read_typed("/tmp/roster.ods").unwrap();
assert_eq!(back.rows, rows);
```

Each variant writes its own cell type. `Cell::Number` writes a float cell, `Cell::Boolean` writes a boolean cell with `office:boolean-value`, and `Cell::Date` writes a date cell with `office:date-value` holding the string you gave. Pass an ISO date such as `"2026-12-08"` or a datetime such as `"2026-12-08T09:30:00"`: the writer stores the string verbatim and does not parse or validate it.

A non-finite `Cell::Number`, such as `f64::INFINITY`, has no ODF representation, so it is stored as a text cell holding `"inf"`. It reads back as `Cell::Text("inf")`, not as `Cell::Number`.

## Formulas

A formula cell keeps its formula text and its cached result together. The `Cell::Formula` variant lives in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::{Cell, Ods};

let rows = vec![vec![Cell::Formula {
    formula: "of:=SUM([.A1:.A2])".to_string(),
    value: "3".to_string(),
}]];
Ods::write_typed("/tmp/totals.ods", "Totals", &rows).unwrap();
let back = Ods::read_typed("/tmp/totals.ods").unwrap();
assert_eq!(back.rows, rows);
```

Pass the formula exactly as ODF stores it, including the namespace prefix: `"of:=SUM([.A1:.A2])"`, not `"=SUM(A1:A2)"`. The writer stores it in `table:formula` and stores the cached value as the cell value. A numeric cached value is stored as a float cell; anything else is stored as a string cell.

When you read a file written by another program, a cell with a `table:formula` attribute becomes `Cell::Formula` with the stored formula and the cached result. The string reader returns the cached result only: the formula text is not visible through the string API. This crate never evaluates a formula. LibreOffice recalculates it when the file is opened.

## Repeated rows and columns

LibreOffice compresses runs of identical cells with `table:number-columns-repeated` and runs of identical rows with `table:number-rows-repeated`. The reader expands both. The expansion lives in `src/lib.rs`.

A row that repeats a cell three times reads back as three cells. A row that repeats three times reads back as three rows. The writer does not emit repeats: it writes every cell out, so a file it writes is larger than the same sheet saved by LibreOffice, but reads back identically.

Repeats are bounded by the read limits. A single cell that claims to repeat 50,000,000 times is rejected instead of expanding to 50,000,000 strings. See [Reading untrusted files](#reading-untrusted-files).

## Spaces line breaks and paragraphs

A cell can hold more than one paragraph, and a paragraph can hold space runs and line breaks. The reader keeps all three. The parsing lives in `src/lib.rs`.

```rust
use rupirate::spreadsheet_ods::Ods;

// A file whose first cell holds "a   b", a line break, "c", and a
// second paragraph "second" reads back as one string:
let sheet = Ods::read("/tmp/notes.ods").unwrap();
assert_eq!(sheet.rows[0][0], "a   b\nc\nsecond");
```

A `<text:s>` element with `text:c="3"` becomes three spaces. A `<text:line-break/>` becomes `\n`, and a `<text:tab/>` becomes `\t`. A second `<text:p>` in the same cell starts a new line: paragraphs are joined with `\n`, with no leading newline on the first one.

An entity reference the XML standard does not define, such as `&nbsp;` or `&copy;`, is kept literally instead of being dropped: the cell reads back with `&nbsp;` still in it. Numeric references such as `&#65;` resolve to their character.

## Reading untrusted files

Spreadsheet files come from untrusted sources, so every read is bounded. The limits live in `src/lib.rs` as `ReadLimits` and the `MAX_*` constants.

```rust
use rupirate::spreadsheet_ods::{Ods, ReadLimits};

let limits = ReadLimits::default().with_max_rows(10_000);
let sheet = Ods::read_with_limits("/tmp/upload.ods", limits).unwrap();
```

| Limit | Default | What it stops |
| --- | --- | --- |
| `max_file_bytes` | 256 MiB | A huge file being read into memory at all |
| `max_content_xml_bytes` | 32 MiB | A zip bomb: a small archive expanding to gigabytes |
| `max_rows` | 1,048,576 | A sheet with more rows than the format allows |
| `max_columns` | 16,384 | A row inflated by repeated columns |
| `max_cells` | 4,194,304 | A sheet inflated by repeats across many rows |

Every `read` method has a `*_with_limits` twin that takes a `ReadLimits`: `read_with_limits`, `read_bytes_with_limits`, `read_workbook_with_limits`, `read_workbook_bytes_with_limits`, `read_typed_with_limits`, `read_typed_bytes_with_limits`, `read_workbook_typed_with_limits`, `read_workbook_typed_bytes_with_limits`, `sheet_names_with_limits`, `sheet_names_bytes_with_limits`, `read_sheet_with_limits`, and `read_sheet_at_with_limits`. The builder methods on `ReadLimits` are `with_max_file_bytes`, `with_max_content_xml_bytes`, `with_max_rows`, `with_max_columns`, and `with_max_cells`. Set `max_file_bytes` to `None` to turn that one check off; the other caps cannot be turned off.

The archive is never extracted to disk: only `content.xml` is read out of the ZIP, by name, so there is no zip-slip path. The limits are checked while parsing, so a sheet that exceeds them is rejected with `OdsError::Invalid` before the extra rows or cells are built.

> [!WARNING]
> Formula injection is a CSV problem, not an ODS problem: a string cell that starts with `=` is stored as text and is never executed by this crate or by LibreOffice. The risk returns if you export the values to CSV, where a leading `=` starts a formula in the spreadsheet that opens it. Escape or strip leading `=`, `+`, `-`, and `@` when you write values out as CSV.

## Errors

All failures come back as `OdsError`, defined in `src/lib.rs`.

| Variant | When it happens |
| --- | --- |
| `Unreadable { path, source }` | The file cannot be read, including a missing file |
| `Unwritable { path, source }` | The file cannot be written |
| `Invalid(String)` | Not a ZIP archive, missing `content.xml`, a limit was exceeded, an empty sheet name, or a missing sheet |
| `Zip` | A ZIP archive error |
| `Xml` | Malformed XML in `content.xml` |
| `Io` | A plain I/O error |

A file that is not a ZIP archive returns `Invalid`, not `Zip`: the ZIP error is wrapped in the message. A missing sheet name in `read_sheet` returns `Invalid` with the name in the message, and an out-of-range index in `read_sheet_at` returns `Invalid` with the index.

## Configuration

This crate reads no environment variables and has no config file. You configure reads per call with `ReadLimits`, as shown in [Reading untrusted files](#reading-untrusted-files).

| Variable | Default | Purpose |
| --- | --- | --- |
| (none) | - | This crate reads no environment variables. |

## Limitations

- No cell styling, merged cells, column widths, row heights, or freeze panes. The writer produces plain tables with no formatting, and the reader ignores style information in files written by other programs.
- No chart, image, print setting, or defined name support.
- The writer does not emit repeated rows or columns, so files it writes are larger than the same sheet saved by LibreOffice.
- Formulas are stored and returned, never evaluated. A formula cell always carries a cached value from the writer or the file.
- `Cell::Date` stores the string you give it verbatim. The crate does not parse or validate dates, and it does not convert between date systems.
- The reader loads the whole `content.xml` into memory, capped at 32 MiB by default. There is no streaming row reader.

## License

MIT
