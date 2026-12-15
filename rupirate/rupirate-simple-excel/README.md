# rupirate-simple-excel

Simple spreadsheet read/write: CSV, XLSX, XLS, and ODS.

A framework-agnostic Rust library in the
[rupirate](https://github.com/SaadMajeed565/rupirate) workspace. It reads
and writes simple spreadsheets as rows of strings, inspired by Spatie's
`simple-excel` PHP package. It is not affiliated with Spatie. There is no
service provider, no config, and no database: depend on it from any Rust
app.

## Features

- Read CSV, XLSX, XLS, and ODS; write CSV and XLSX
- Fluent reader with headers, sheet selection, skip and take, and custom delimiters
- Sheet selection by name or index, with sheet listing
- Lazy CSV row streaming that never loads the whole file
- Fluent writer with map rows, automatic headers, and multi-sheet XLSX
- CSV formula-injection escaping that leaves plain numbers alone
- Read limits for untrusted files: file size, row count, and uncompressed size
- Streaming writes into any writer, for HTTP responses and other sinks

## Install

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["simple_excel"] }
```

```bash
# Or with cargo:
cargo add rupirate --features simple_excel
```

Examples use the facade paths (`rupirate::simple_excel::`). If you installed the crate directly, use `rupirate_simple_excel::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-simple-excel = "0.1.5"
```

Or, from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-simple-excel = { path = "../rupirate-simple-excel" }
```

No provider registration, no config, and no migration are needed.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::simple_excel::{SimpleExcelReader, SimpleExcelWriter};

SimpleExcelWriter::create("people.csv")
    .add_row_map([("name", "Ada"), ("age", "36")])
    .add_row_map([("name", "Grace"), ("age", "28")])
    .write()
    .unwrap();

let rows = SimpleExcelReader::create("people.csv")
    .get_rows()
    .unwrap();
assert_eq!(rows[0]["name"], "Ada");
assert_eq!(rows[1]["age"], "28");
```

## Configuration

This crate has no configuration: no environment variables and no config
file. Read limits are set per reader with `ReadLimits`, not through the
environment.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-simple-excel/DOCUMENTATION.md) for the full guide: every read
and write option, lazy streaming, multi-sheet files, CSV safety, and the
limits for untrusted files.

## Limitations

- XLSX files are written as minimal workbooks: inline strings, no
  formulas, no charts, and only an optional bold header row.
- XLS and ODS files are read-only. There is no XLS or ODS writer here.
- XLSX reading loads the whole selected sheet, so set `max_rows` when
  you read files from untrusted sources.
- For typed cells, formulas, dates, and chunked imports, use
  `rupirate-excel` instead. This crate only handles rows of strings.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-simple-excel/LICENSE).
