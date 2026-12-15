# rupirate-simple-excel

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Reading files](#reading-files)
  - [Reading with SimpleExcel](#reading-with-simpleexcel)
  - [Reading with SimpleExcelReader](#reading-with-simpleexcelreader)
  - [Streaming CSV rows](#streaming-csv-rows)
  - [Picking a sheet](#picking-a-sheet)
- [Writing files](#writing-files)
  - [Writing with SimpleExcel](#writing-with-simpleexcel)
  - [Writing with SimpleExcelWriter](#writing-with-simpleexcelwriter)
  - [Writing several sheets](#writing-several-sheets)
  - [Streaming to a writer](#streaming-to-a-writer)
- [Working with rows as maps](#working-with-rows-as-maps)
- [Reading untrusted files](#reading-untrusted-files)
- [CSV safety](#csv-safety)
- [Errors](#errors)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Source: `src/lib.rs`, `src/sheet.rs`.

You read a spreadsheet into rows of strings and write rows of strings back out. Every cell is a `String`: numbers, booleans, and dates all arrive as text, and you write them as text. The crate has three pieces: `SimpleExcel` for one-shot reads and writes, `SimpleExcelReader` for reading with options, and `SimpleExcelWriter` for writing row by row.

The running example in this guide is a people file. It has a header row with `name`, `age`, and `city`, and two data rows: Ada, 36, London and Grace, 28, New York. Every example below uses these same people, so you can follow the values from one section to the next.

## Installation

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

This crate is framework-agnostic. It has no service provider, no config, and no database, so there is nothing to register and nothing to migrate.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::simple_excel::{SimpleExcelReader, SimpleExcelWriter};

SimpleExcelWriter::create("people.csv")
    .add_row_map([("name", "Ada"), ("age", "36"), ("city", "London")])
    .add_row_map([("name", "Grace"), ("age", "28"), ("city", "New York")])
    .write()
    .unwrap();

let rows = SimpleExcelReader::create("people.csv").get_rows().unwrap();
assert_eq!(rows[0]["name"], "Ada");
assert_eq!(rows[1]["city"], "New York");
```

You write the people with the writer and read them back with the reader. The first map row sets the header from its keys, in the order you give them. `get_rows` returns one map per data row, keyed by header name.

## Reading files

### Reading with SimpleExcel

Source: `src/lib.rs`.

```rust
use rupirate::simple_excel::{Sheet, SimpleExcel};

let written = Sheet::new(
    "People",
    vec![
        vec!["name".to_string(), "age".to_string(), "city".to_string()],
        vec!["Ada".to_string(), "36".to_string(), "London".to_string()],
        vec!["Grace".to_string(), "28".to_string(), "New York".to_string()],
    ],
);
SimpleExcel::write("people.xlsx", &written).unwrap();

let sheet = SimpleExcel::read("people.xlsx").unwrap();
assert_eq!(sheet.name, "People");
assert_eq!(
    sheet.rows[0],
    vec!["name".to_string(), "age".to_string(), "city".to_string()]
);
assert_eq!(
    sheet.rows[1],
    vec!["Ada".to_string(), "36".to_string(), "London".to_string()]
);
```

`read` picks the format from the file extension. It reads CSV, XLSX, XLS, and ODS files, and it always reads the first sheet. The result is a `Sheet` with a name and rows. CSV files always report the name `"Sheet1"`.

| Method | Reads | Notes |
| --- | --- | --- |
| `SimpleExcel::read(path)` | CSV, XLSX, XLS, ODS | First sheet, by extension |
| `SimpleExcel::read_csv(path)` | CSV | A leading UTF-8 byte order mark is ignored |
| `SimpleExcel::read_xlsx(path)` | XLSX | First sheet |
| `SimpleExcel::read_xls(path)` | XLS | First sheet |
| `SimpleExcel::read_ods(path)` | ODS | First sheet |
| `SimpleExcel::sheet_names(path)` | CSV, XLSX, XLS, ODS | Names in workbook order |

Excel date cells come back as their serial numbers, days since 1899-12-30, not as formatted dates. A cell holding 2026-01-15 reads back as `"46037"`. Boolean cells come back as `"TRUE"` or `"FALSE"`, and empty cells come back as `""`.

### Reading with SimpleExcelReader

Source: `src/reader.rs`.

```rust
use rupirate::simple_excel::SimpleExcelReader;

let rows = SimpleExcelReader::create("people.csv")
    .trim_header_row()
    .headers_to_snake_case()
    .get_rows()
    .unwrap();
assert_eq!(rows[0]["name"], "Ada");
```

`SimpleExcelReader::create` takes a path and returns a builder. You chain options on it and finish with `get_rows` or `get_headers`. The reader reads the file when you call one of those methods, not when you create it.

| Method | What it does |
| --- | --- |
| `no_header_row()` | Treat the file as headerless; rows are keyed by column index (`"0"`, `"1"`, ...) |
| `use_headers([...])` | Use these headers instead of the ones in the file |
| `header_on_row(n)` | Take the header from zero-based row `n`; rows above it are ignored |
| `trim_header_row()` | Trim surrounding whitespace from each header cell |
| `headers_to_snake_case()` | Convert headers to `snake_case` (`"First Name"` becomes `"first_name"`) |
| `use_delimiter(b)` | Use this byte as the CSV field delimiter (CSV only) |
| `use_field_enclosure(b)` | Use this byte as the CSV quote character (CSV only) |
| `from_sheet(n)` | Read the sheet at zero-based index `n` (workbooks only) |
| `from_sheet_name(name)` | Read the sheet with this name (workbooks only) |
| `skip(n)` | Skip this many data rows before the first returned row |
| `take(n)` | Return at most this many data rows |
| `with_limits(limits)` | Apply read limits; see [Reading untrusted files](#reading-untrusted-files) |

`get_headers` returns the resolved headers, or `None` when the file has no header row and you set no custom headers. Custom headers win over the headers in the file. When a header name repeats, the last column with that name wins in the row maps.

`header_on_row` counts from zero, so `header_on_row(2)` takes the third row as the header. It has no effect with `no_header_row`. When the file ends before the header row, `get_rows` returns an empty vector.

### Streaming CSV rows

Source: `src/reader.rs`.

```rust
use rupirate::simple_excel::SimpleExcelReader;

let mut rows = SimpleExcelReader::create("people.csv").rows_lazy().unwrap();
for row in rows.by_ref() {
    let row = row.unwrap();
    println!("{} is {}", row["name"], row["age"]);
}
```

`rows_lazy` streams a CSV file one row at a time, as maps, without loading the whole file. The header row is read when you create the iterator; data rows are read as you iterate. You can stop early and the rest of the file is never read.

`skip`, `take`, custom headers, delimiters, and read limits all work with the lazy iterator. The iterator yields `SimpleExcelError` when a record fails to parse or a read limit is hit.

> [!WARNING]
> `rows_lazy` streams CSV files only. Workbooks load the whole selected sheet, so `rows_lazy` returns an `UnsupportedFormat` error for XLSX, XLS, and ODS files. Use `get_rows` for those.

Blank lines in a CSV file are skipped by the CSV parser and never appear as rows. There is no option to keep them.

### Picking a sheet

Source: `src/reader.rs`.

```rust
use rupirate::simple_excel::{SimpleExcelReader, SimpleExcelWriter};

SimpleExcelWriter::create("people.xlsx")
    .add_row(["name", "age"])
    .add_row(["Ada", "36"])
    .add_new_sheet("Cities")
    .add_row(["city"])
    .add_row(["London"])
    .write()
    .unwrap();

let names = SimpleExcelReader::create("people.xlsx").sheet_names().unwrap();
assert_eq!(names, vec!["Sheet1".to_string(), "Cities".to_string()]);

let cities = SimpleExcelReader::create("people.xlsx")
    .from_sheet_name("Cities")
    .get_rows()
    .unwrap();
```

`sheet_names` lists the sheets in workbook order. CSV files always report `["Sheet1"]`. You pick a sheet with `from_sheet` by zero-based index or `from_sheet_name` by name. A missing sheet returns a `SheetNotFound` error.

## Writing files

### Writing with SimpleExcel

Source: `src/lib.rs`.

```rust
use rupirate::simple_excel::{Sheet, SimpleExcel};

let sheet = Sheet::new(
    "People",
    vec![
        vec!["name".to_string(), "age".to_string(), "city".to_string()],
        vec!["Ada".to_string(), "36".to_string(), "London".to_string()],
        vec!["Grace".to_string(), "28".to_string(), "New York".to_string()],
    ],
);
SimpleExcel::write("people.xlsx", &sheet).unwrap();
```

`write` picks the format from the file extension. It writes CSV and XLSX files. `write_csv` writes rows without a byte order mark, and `write_xlsx` writes a minimal workbook: one sheet, inline strings, no styling or formulas.

| Method | Writes | Notes |
| --- | --- | --- |
| `SimpleExcel::write(path, sheet)` | CSV, XLSX | By extension |
| `SimpleExcel::write_csv(path, rows)` | CSV | No byte order mark |
| `SimpleExcel::write_xlsx(path, sheet)` | XLSX | One sheet |
| `SimpleExcel::write_sheets(path, sheets)` | CSV, XLSX | Every sheet for XLSX; first sheet only for CSV |
| `SimpleExcel::write_csv_to(writer, rows)` | CSV | Streams into any writer |
| `SimpleExcel::write_xlsx_to(writer, sheet)` | XLSX | Streams into any writer |

Numbers are written as XLSX numbers only when the string is exactly the canonical decimal form: `"42"`, `"1.5"`, and `"-42"` become numbers. Anything else stays a string, so it reads back unchanged: `"007"` stays `"007"`, `"1.50"` stays `"1.50"`, `"1e5"` stays `"1e5"`, and `"NaN"` and `"inf"` stay strings instead of producing an invalid workbook.

Sheet names follow Excel's rules: 1 to 31 characters, no `[ ] : * ? / \` characters, and no duplicates in one workbook. A bad name returns an `InvalidSheetName` error and no file is created.

### Writing with SimpleExcelWriter

Source: `src/writer.rs`.

```rust
use rupirate::simple_excel::SimpleExcelWriter;

SimpleExcelWriter::create("people.xlsx")
    .set_header_bold(true)
    .add_row(["name", "age", "city"])
    .add_row(["Ada", "36", "London"])
    .add_row(["Grace", "28", "New York"])
    .write()
    .unwrap();
```

`SimpleExcelWriter::create` takes a path and returns a builder. You add rows and finish with `write` to save the file. `create` writes CSV files with a UTF-8 byte order mark; `create_without_bom` skips it.

| Method | What it does |
| --- | --- |
| `add_row([...])` | Add one row of values to the current sheet |
| `add_row_map([("name", "Ada")])` | Add one row as ordered pairs; the first row sets the header from its keys |
| `add_rows([...])` | Add several rows of values |
| `add_header([...])` | Set the header row of the current sheet explicitly |
| `no_header_row()` | Write no header row; stops `add_row_map` from creating one |
| `use_delimiter(b)` | Use this byte as the CSV field delimiter (CSV only) |
| `use_field_enclosure(b)` | Use this byte as the CSV quote character (CSV only) |
| `set_header_bold(true)` | Render the header row bold in XLSX files (CSV ignores it) |
| `add_new_sheet(name)` | Add a new sheet and make it current |
| `name_current_sheet(name)` | Rename the current sheet |
| `get_path()` | The path this writer writes to |

`add_row_map` sets the header from the first row's keys, in the order you give them. Pass the pairs as an array or a vector so the order is stable; a `HashMap` iterates in an arbitrary order. Later map rows are ordered by that header, and values for missing keys are empty. An explicit `add_header` wins over the keys from map rows.

### Writing several sheets

Source: `src/writer.rs`.

```rust
use rupirate::simple_excel::SimpleExcelWriter;

SimpleExcelWriter::create("people.xlsx")
    .add_row(["name", "age"])
    .add_row(["Ada", "36"])
    .add_new_sheet("Cities")
    .add_row(["city"])
    .add_row(["London"])
    .write()
    .unwrap();
```

`add_new_sheet` adds a sheet and makes it current, so later rows go there. XLSX files write every sheet. CSV files write the first sheet only and drop the rest. `SimpleExcel::write_sheets` writes several `Sheet` values the same way, and writing zero sheets gives you one empty sheet named `"Sheet1"` instead of an invalid file.

### Streaming to a writer

Source: `src/writer.rs`.

```rust
use rupirate::simple_excel::SimpleExcelWriter;

let bytes: Vec<u8> = SimpleExcelWriter::create("people.csv")
    .add_row(["name", "age"])
    .add_row(["Ada", "36"])
    .write_to(Vec::new())
    .unwrap();
```

`write_to` writes the file into any writer, such as an HTTP response body or a `Vec<u8>`. The format still comes from the path's extension, so keep the filename right even though no file is created. The writer is not closed. CSV rows stream one at a time; XLSX rows stream into the zip entry one at a time instead of building the whole sheet XML in memory first.

## Working with rows as maps

Source: `src/sheet.rs`.

```rust
use rupirate::simple_excel::Sheet;

let sheet = Sheet::new(
    "People",
    vec![
        vec!["name".to_string(), "age".to_string()],
        vec!["Ada".to_string(), "36".to_string()],
    ],
);
let maps = sheet.rows_as_maps();
assert_eq!(maps[0]["name"], "Ada");
```

`rows_as_maps` treats the first row as headers and returns the rest as maps from header name to cell value. Rows shorter than the header row get empty strings for the missing cells, and cells past the last header are dropped. When a header name repeats, the last column with that name wins.

## Reading untrusted files

Source: `src/reader.rs`.

```rust
use rupirate::simple_excel::{ReadLimits, SimpleExcelReader, SimpleExcelWriter};

SimpleExcelWriter::create("upload.xlsx")
    .add_row(["name", "age", "city"])
    .add_row(["Ada", "36", "London"])
    .add_row(["Grace", "28", "New York"])
    .write()
    .unwrap();

let limits = ReadLimits::new()
    .with_max_file_bytes(10_000_000)
    .with_max_rows(100_000)
    .with_max_uncompressed_bytes(50_000_000);

let rows = SimpleExcelReader::create("upload.xlsx")
    .with_limits(limits)
    .get_rows()
    .unwrap();
```

Spreadsheet files come from untrusted sources, and a small zip can expand to a huge sheet. Set limits when the file comes from outside your control. All three limits are off by default.

| Limit | What it checks |
| --- | --- |
| `max_file_bytes` | Refuse files larger than this many bytes on disk |
| `max_rows` | Refuse sheets with more rows than this; the header row counts |
| `max_uncompressed_bytes` | Refuse XLSX and ODS files whose zip entries expand past this many bytes in total |

`max_file_bytes` is checked from the file size before opening it. `max_rows` is checked while CSV records are read and after a workbook sheet is loaded, so set it even when the file itself is small. `max_uncompressed_bytes` is checked from the zip headers before parsing starts, which stops a zip bomb before calamine decompresses it.

> [!WARNING]
> The uncompressed size comes from the zip headers, so a forged header can understate it. Set `max_rows` too. XLS files are not zip-based, so the uncompressed limit does not apply to them.

The reader never extracts zip entries to disk. It reads entries by name into memory, so a zip-slip entry with a `../` name cannot escape the archive.

## CSV safety

Source: `src/writer.rs`.

```rust
use rupirate::simple_excel::escape_csv_formula;

assert_eq!(escape_csv_formula("=2+5"), "'=2+5");
assert_eq!(escape_csv_formula("-42"), "-42");
```

Every CSV write escapes formula injection. When a value starts with `=`, `+`, `-`, `@`, `|`, or `%` after any leading spaces, tabs, or carriage returns, the writer prefixes it with a single quote, so spreadsheet apps treat it as text instead of executing it as a formula. This covers the classic vectors, including `=2+5+cmd|' /C calc'!A0`, `@SUM(1+1)`, and values with leading whitespace or tabs.

Plain numbers are never escaped. `-42` and `+42` are numbers, not formulas, and escaping them would corrupt the data on round-trip. Anything that is not a plain finite number but starts with a trigger character, such as `-2+3`, is escaped.

XLSX files never contain formulas from this crate. Formula-like values are written as inline strings, never as formula cells, so `=2+5` reads back as the text `"=2+5"`.

## Errors

Source: `src/error.rs`.

All failures come back as `SimpleExcelError`. The table lists the variants you match on most often.

| Variant | When it happens |
| --- | --- |
| `Unreadable { path, source }` | The file cannot be opened or read |
| `Unwritable { path, source }` | The file cannot be created or written |
| `UnsupportedFormat(path)` | The extension is not one the crate handles |
| `Csv(error)` | The CSV data cannot be parsed |
| `Xlsx(error)` | The XLSX, XLS, or ODS file cannot be parsed |
| `Zip(error)` | The XLSX zip cannot be written |
| `Io(error)` | A plain I/O error |
| `InvalidSheetName(name)` | A sheet name breaks Excel's rules or repeats |
| `SheetNotFound(name)` | No sheet with that name or index exists |
| `FileTooLarge { size, max }` | The file passes `max_file_bytes` |
| `TooManyRows { rows, max }` | The sheet passes `max_rows` |
| `UncompressedTooLarge { size, max }` | The zip entries pass `max_uncompressed_bytes` |

A missing file reports `Unreadable`, not a parse error. A file with the wrong extension reports `UnsupportedFormat`. Writing XLS or ODS reports `UnsupportedFormat`, because this crate only writes CSV and XLSX.

## Configuration

This crate has no configuration: no environment variables, no config file, and no service provider. Read limits are set per reader with `ReadLimits`, and writer options are set on the builder.

## Limitations

- XLSX files are written as minimal workbooks: inline strings, no formulas, no charts, no merged cells, and only an optional bold header row.
- XLS and ODS files are read-only. There is no XLS or ODS writer here.
- XLSX reading loads the whole selected sheet into memory before the row limit is checked. Use `max_uncompressed_bytes` and `max_rows` together for untrusted files.
- CSV files have one sheet, always named `"Sheet1"`. Multi-sheet CSV writes keep the first sheet only.
- Blank lines in CSV files are skipped by the CSV parser and never appear as rows. There is no option to keep them.
- Excel date cells come back as serial numbers, not formatted dates.
- All cells are strings. For typed cells, formulas, dates, and chunked imports, use `rupirate-excel` instead.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-simple-excel/LICENSE).
