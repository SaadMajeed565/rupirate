# rupirate-spreadsheet-ods

ODS spreadsheet read/write: open, create, and edit `.ods` files.

A framework-agnostic Rust library in the
[rupirate](https://github.com/SaadMajeed565/rupirate) workspace. It reads
and writes OpenDocument Spreadsheet files, the format LibreOffice Calc
uses, inspired by the ODS reader and writer in PhpSpreadsheet. It is not
affiliated with PhpOffice. There is no service provider, no config, and
no database: depend on it from any Rust app.

## Features

- Read and write ODS files as rows of strings, with numbers kept as text
- Read and write whole workbooks: every sheet, by name or by index
- Typed cells: numbers, booleans, dates, and formulas with cached values
- Formula cells keep their formula text next to the cached result
- Repeated rows and columns expand on read, as LibreOffice writes them
- Read limits for untrusted files: file size, XML size, rows, columns, and cells
- Writer output opens in LibreOffice and in calamine, the reader the sibling crates use

## Install

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["spreadsheet_ods"] }
```

```bash
# Or with cargo:
cargo add rupirate --features spreadsheet_ods
```

Examples use the facade paths (`rupirate::spreadsheet_ods::`). If you installed the crate directly, use `rupirate_spreadsheet_ods::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-spreadsheet-ods = "0.1.6"
```

Or, from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-spreadsheet-ods = { path = "../rupirate-spreadsheet-ods" }
```

No provider registration, no config, and no migration are needed.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::spreadsheet_ods::{Cell, Ods};

let rows = vec![
    vec!["name".to_string(), "age".to_string()],
    vec!["Ada".to_string(), "36".to_string()],
];
Ods::write("/tmp/people.ods", "People", &rows).unwrap();
let sheet = Ods::read("/tmp/people.ods").unwrap();
assert_eq!(sheet.rows, rows);

// Typed cells keep numbers, booleans, and dates distinct.
let typed = vec![vec![
    Cell::Text("Ada".into()),
    Cell::Number(36.0),
    Cell::Boolean(true),
    Cell::Date("2026-12-08".into()),
]];
Ods::write_typed("/tmp/roster.ods", "Roster", &typed).unwrap();
```

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| (none) | - | This crate reads no environment variables. |

Read limits are set per call with `ReadLimits`, not through the
environment.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-spreadsheet-ods/DOCUMENTATION.md) for the full guide: workbooks,
typed cells, formulas, repeated rows and columns, and the limits for
untrusted files.

## Limitations

- No cell styling, merged cells, column widths, or freeze panes. The
  writer produces plain tables with no formatting.
- No chart, image, print setting, or defined name support.
- The string reader returns display values only. Use the typed reader
  when you need numbers, booleans, dates, or formulas kept apart.
- A sheet is capped at 1,048,576 rows, 16,384 columns, and 4,194,304
  cells, and `content.xml` at 32 MiB, unless you raise the limits.

## License

MIT
