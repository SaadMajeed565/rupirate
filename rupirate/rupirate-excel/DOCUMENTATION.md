# rupirate-excel

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Reading spreadsheets](#reading-spreadsheets)
  - [Reading one sheet by name](#reading-one-sheet-by-name)
  - [Guessing the format](#guessing-the-format)
- [Writing spreadsheets](#writing-spreadsheets)
  - [Saving to disk](#saving-to-disk)
  - [Download responses](#download-responses)
- [Typed rows](#typed-rows)
  - [Collecting failures instead of stopping](#collecting-failures-instead-of-stopping)
- [Chunked imports](#chunked-imports)
  - [Import options](#import-options)
  - [Importing every sheet](#importing-every-sheet)
- [Formulas and dates](#formulas-and-dates)
- [Styling and document properties](#styling-and-document-properties)
- [CSV safety](#csv-safety)
- [Limits for untrusted files](#limits-for-untrusted-files)
- [Configuration](#configuration)
- [The reader and writer builders](#the-reader-and-writer-builders)
- [ODS in detail](#ods-in-detail)
- [Migrating from the `simple` module and `rupirate-spreadsheet-ods`](#migrating-from-the-simple-module-and-rupirate-spreadsheet-ods)
- [Which crate?](#which-crate)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to read and write spreadsheets in any Rust app; a Laravel Rust app can also resolve the service from the container with the `laravel` feature. You build a `Spreadsheet` from rows, write it as XLSX, ODS, CSV, or TSV, and read files back into the same model. XLS is read-only. You map rows to your own types with two traits, and you import large files in chunks so memory stays bounded. For fluent file reading and writing — header options, lazy CSV rows, map rows — see [The reader and writer builders](#the-reader-and-writer-builders).

Since 0.5.0 this is the only spreadsheet package in rupirate, with one vocabulary: the former `simple` module's builders and the former `rupirate-spreadsheet-ods` crate's ODS codec live here, on the typed model. Rows of strings are a view of that model, not a second one.

The moving parts are small:

- `Spreadsheet`, `Sheet`, `Row`, and `Cell` (in `src/spreadsheet.rs`) hold the data. A `Cell` is `Empty`, `Text`, `Number`, `Bool`, `DateTime`, or `Formula`.
- `Excel` (in `src/excel.rs`) is the service. Build it with `Excel::default()` or `Excel::new(config)`, or resolve it from the container with the `laravel` feature. It reads, writes, and imports; downloads need the `laravel` feature.
- `SpreadsheetReader` and `SpreadsheetWriter` (in `src/reader.rs` and `src/writer.rs`) are the fluent builders over the same model.
- The ODS codec (in `src/ods.rs`) reads and writes ODS with hard hostile-archive ceilings.
- `FromExcelRow` and `ToExcelRow` (in `src/excel.rs`) map between rows and your types.
- `ExcelConfig` (in `src/config.rs`) holds the chunk size, the CSV delimiter, the header flags, and the safety limits.
- `ExcelServiceProvider` (in `src/provider.rs`, `laravel` feature only) registers the service.

The running example in this guide is a users spreadsheet with two columns, `Name` and `Age`, and two rows, Taylor (30) and Abigail (25). Every example builds on it.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.5", features = ["excel"] }
```

```bash
# Or with cargo:
cargo add rupirate --features excel
```

Examples use the facade paths (`rupirate::excel::`). If you installed the crate directly, use `rupirate_excel::` instead.

```toml
# Or install the crate directly. A plain install is framework-free:
# no Laravel Rust in your dependency tree, and no provider to register.
[dependencies]
rupirate-excel = "0.5"
```

For the Laravel Rust integration — `ExcelServiceProvider`, the
environment-backed `ExcelConfig`, and the download response helpers —
opt in with the `laravel` feature. It is the only feature and is
never default; ODS read/write is always on, because its
dependencies are already in the tree and a gate would save nothing:

```toml
[dependencies]
rupirate-excel = { version = "0.5", features = ["laravel"] }
```

Or, from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-excel = { path = "../rupirate-excel" }
```

With the `laravel` feature (or the facade), register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::excel::ExcelServiceProvider);
})
```

Then resolve `Excel` from the container in a handler. No database and no migration are needed. Without the feature, build the service directly with `Excel::default()` or `Excel::new(ExcelConfig { .. })`; `ExcelConfig::default()` gives the same defaults the environment would.

## Getting Started

The Laravel examples below use the rupirate facade, the recommended way to use this package in a Laravel Rust app. Framework-free code builds `Excel::default()` and calls the same read/write methods; only the download helpers and container resolution need the `laravel` feature.

You build a spreadsheet from rows and download it as XLSX:

```rust
use laravel::container::Inject;
use rupirate::excel::{Cell, Excel, Spreadsheet};

pub async fn export_users(excel: Inject<Excel>) -> laravel::Result<laravel::http::Download> {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [
            vec![Cell::Text("Taylor".into()), Cell::Number(30.0)],
            vec![Cell::Text("Abigail".into()), Cell::Number(25.0)],
        ],
    );
    Ok(excel.download_xlsx(&sheet, "users.xlsx")?)
}
```

You read it back with `read_xlsx` and map the rows to your type. The next sections show each step.

## Reading spreadsheets

`Excel` reads XLSX, XLS, ODS, CSV, and TSV (in `src/excel.rs`):

```rust
let spreadsheet = excel.read_xlsx(&bytes)?;
let sheet = spreadsheet.first_sheet().unwrap();
let rows = sheet.data();
let names: Vec<&str> = rows
    .iter()
    .filter_map(|row| row.string_by_heading("Name"))
    .collect();
```

`read_xlsx`, `read_xls`, and `read_ods` read every sheet in the file. `read_csv` and `read_tsv` read one sheet named `Sheet1`. Each reader applies the configured header flag and limits. A file that is not the format it claims to be returns an error. ODS reads keep formula text, arrive dates as `DateTime` serials, and trim trailing empty rows.

You read cells by index or by heading:

```rust
let row = sheet.data().into_iter().next().unwrap();
let name = row.string_by_heading("Name");
let age = row.by_heading("Age").and_then(Cell::as_i64);
let first = row.cell(0).and_then(Cell::as_str);
```

`Row::index` is the 0-based row in the sheet, headings included. When headings repeat, `by_heading` returns the first match.

### Reading one sheet by name

You read a single sheet out of an XLSX file with `read_xlsx_sheet`:

```rust
let sheet = excel.read_xlsx_sheet(&bytes, "Users")?;
```

You get `ExcelError::NoSuchSheet` when the file has no sheet by that name. `Spreadsheet::sheet` does the same lookup on a spreadsheet you already read.

### Guessing the format

You read bytes when you only know the extension:

```rust
let spreadsheet = excel.read(&bytes, "xlsx")?;
```

`read` accepts `xlsx`, `xls`, `ods`, `csv`, and `tsv`, with or without a leading dot, in any case. Anything else returns `ExcelError::InvalidFormat`. You read a file from disk the same way with `read_path`, which names the path in `ExcelError::Unreadable` when the file cannot be opened.

## Writing spreadsheets

`Excel` writes XLSX, ODS, CSV, and TSV (in `src/excel.rs`):

```rust
let bytes = excel.write_xlsx(&sheet)?;
let ods = excel.write_ods(&sheet)?;
let csv = excel.write_csv(&sheet)?;
let tsv = excel.write_tsv(&sheet)?;
```

`write_xlsx` and `write_ods` write every sheet in the spreadsheet. `write_csv` and `write_tsv` write the first sheet only. A spreadsheet with no sheets returns an error, and a sheet name breaking the workbook rules fails the write with `InvalidSheetName` before any file is created. Text cells are written as strings in every format, never inferred as numbers. Date cells are written as their Excel serial number in XLSX and as ISO date/datetime values in ODS.

You build multi-sheet spreadsheets with `add_sheet`:

```rust
let spreadsheet = Spreadsheet::new()
    .add_sheet(users_sheet)
    .add_sheet(orders_sheet);
let bytes = spreadsheet.to_xlsx_bytes()?;
```

### Saving to disk

You write a spreadsheet straight to a file:

```rust
excel.save_xlsx(&sheet, "exports/users.xlsx")?;
excel.save_ods(&sheet, "exports/users.ods")?;
excel.save_csv(&sheet, "exports/users.csv")?;
excel.save_tsv(&sheet, "exports/users.tsv")?;
```

Each method creates or truncates the file, and names the path in `ExcelError::Unwritable` when it cannot. The parent directory must already exist.

### Download responses

With the `laravel` feature, you return a spreadsheet from a handler with a download response:

```rust
let download = excel.download_xlsx(&sheet, "users.xlsx")?;
let download = excel.download_ods(&sheet, "users.ods")?;
let download = excel.download_csv(&sheet, "users.csv")?;
let download = excel.download_tsv(&sheet, "users.tsv")?;
```

The XLSX response uses `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`, ODS uses `application/vnd.oasis.opendocument.spreadsheet`, CSV uses `text/csv`, and TSV uses `text/tab-separated-values`.

## Typed rows

You map rows to your own type with `FromExcelRow` (in `src/excel.rs`):

```rust
use rupirate::excel::{ExcelError, FromExcelRow, Row};

struct User {
    name: String,
    age: i64,
}

impl FromExcelRow for User {
    fn from_row(row: Row<'_>) -> Result<Self, ExcelError> {
        Ok(Self {
            name: row.string_by_heading("Name").unwrap_or("").to_owned(),
            age: row.by_heading("Age").and_then(Cell::as_i64).unwrap_or(0),
        })
    }
}

let users: Vec<User> = excel.rows_as(sheet)?;
```

`rows_as` stops at the first row that fails, with `ExcelError::InvalidRow` carrying the row index. `Vec<Cell>` and `Vec<String>` already implement `FromExcelRow`, so you can read raw rows without a type of your own.

You write your type back out with `ToExcelRow`:

```rust
use rupirate::excel::{Cell, ToExcelRow};

impl ToExcelRow for User {
    fn headings() -> Vec<String> {
        vec!["Name".into(), "Age".into()]
    }

    fn to_row(&self) -> Vec<Cell> {
        vec![Cell::Text(self.name.clone()), Cell::Number(self.age as f64)]
    }
}

let sheet = rupirate::excel::from_typed_rows("Users", &users);
```

`from_typed_rows` builds the sheet with the headings from the type. `Cell` also converts from `String`, `&str`, `f64`, `f32`, `i64`, `i32`, `u32`, `usize`, and `bool` with `From`.

### Collecting failures instead of stopping

You collect the rows that fail instead of stopping at the first one:

```rust
let (users, failures) = excel.rows_as_collecting::<User>(sheet);
for failure in &failures {
    eprintln!("row {}: {}", failure.row, failure.message);
}
```

You get the mapped rows and a `Vec<ImportFailure>`, each with its row index and message. Rows that map cleanly still come back, so you can store the good rows and report the bad ones.

## Chunked imports

You import in chunks so a large file never holds every row in your callback at once (in `src/excel.rs`):

```rust
let total = excel.import_xlsx_in_chunks(&bytes, None, |rows| {
    for row in rows {
        let name = row.string_by_heading("Name").unwrap_or("");
        // ... store the row ...
    }
    Ok(())
})?;
```

The callback runs once per chunk of data rows. The header row is skipped; read it from `Sheet::headings` first if you need it. The return value is the number of data rows processed.

CSV imports stream record by record, so the whole file never sits in memory:

```rust
let total = excel.import_csv_in_chunks(&bytes, None, |rows| {
    // ... store the rows ...
    Ok(())
})?;
```

XLSX files are fully parsed before chunking starts. Chunking bounds what your callback holds at once, not the parse. Pass a chunk size per import to override the configured default.

### Import options

You shape an import with `ImportOptions`:

```rust
use rupirate::excel::ImportOptions;

let options = ImportOptions::new()
    .sheet("Users")
    .start_row(10)
    .limit(500)
    .skip_empty_rows(true);

let total = excel.import_xlsx_in_chunks_with_options(&bytes, options, None, |rows| {
    // ... store the rows ...
    Ok(())
})?;
```

`sheet` imports that sheet instead of the first one. `start_row` skips that many data rows, counting from the first data row. `limit` stops after that many rows reach your callback. `skip_empty_rows` drops rows where every cell is empty (empty text counts as empty). The same options work for CSV imports, except `sheet` is ignored because a CSV file has one sheet.

### Importing every sheet

You import all sheets of an XLSX file, one chunk per sheet at a time:

```rust
let total = excel.import_xlsx_all_sheets_in_chunks(&bytes, None, |name, rows| {
    println!("sheet {name}: {} rows", rows.len());
    // ... store the rows ...
    Ok(())
})?;
```

Your callback receives the sheet name with each chunk. The return value is the total data rows across all sheets.

## Formulas and dates

You write a formula cell with `Cell::Formula` (in `src/spreadsheet.rs`):

```rust
let row = vec![
    Cell::Number(30.0),
    Cell::Number(25.0),
    Cell::Formula("=SUM(A2:B2)".into()),
];
```

The formula is written as a live formula in XLSX and ODS, verbatim, with no syntax translation between Excel form (`=SUM(A2:B2)`) and ODF form (`of:=SUM([.A2:.B2])`) and no cached value in ODS. This crate never evaluates formulas: XLSX readers return the file's cached value for a formula cell, ODS readers return the formula text. Build the formula string yourself, in the syntax of the format you are writing, and never put untrusted input in one.

Dates stay as Excel serial numbers in `Cell::DateTime`, so nothing is lost. You convert a serial to a calendar date with `as_date_parts`:

```rust
let parts = Cell::DateTime(44927.0).as_date_parts();
assert_eq!(parts, Some((2023, 1, 1, 0, 0, 0)));
```

You get `(year, month, day, hour, minute, second)`. Serial 0 is 1899-12-31, and serial 44927 is 2023-01-01. Serial 60 converts to 1900-02-28: Excel wrongly treats 1900 as a leap year, so its serial 60 means the nonexistent 1900-02-29, and this conversion follows the real calendar instead. Out-of-range serials return `None`. The free function `excel_serial_to_date_parts` converts a plain serial number the same way, and `date_parts_to_excel_serial` converts a calendar date back to a serial (1900-02-28 becomes serial 59; the fake leap day is never produced).

## Styling and document properties

You set column widths, a bold header, and frozen panes on a sheet (in `src/spreadsheet.rs`):

```rust
let sheet = Spreadsheet::from_rows(
    "Users",
    ["Name", "Age"],
    [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
)
.first_sheet()
.unwrap()
.clone()
.set_column_width(0, 20.0)
.set_bold_header(true)
.freeze_header_row();
let spreadsheet = Spreadsheet::new().add_sheet(sheet);
```

These apply to XLSX export only and are ignored for ODS and CSV. `set_column_width` takes the column index and a width in characters. `freeze_header_row` freezes the header row; `freeze_panes(row, column)` freezes at any cell.

You set document properties on the spreadsheet:

```rust
use rupirate::excel::DocumentProperties;

let spreadsheet = spreadsheet.set_properties(
    DocumentProperties::new()
        .title("User export")
        .author("Panda")
        .company("Rupirate"),
);
```

The properties land in the XLSX file's core properties (title, subject, author, company, category, keywords, comment). They have no effect on ODS or CSV.

## CSV safety

Text cells are escaped against formula injection when you write CSV or TSV (in `src/spreadsheet.rs`). When a value starts with `=`, `+`, `-`, `@`, `|`, or `%`, even after leading whitespace, the writer prefixes it with a single quote, so spreadsheet apps treat it as text instead of executing it as a formula. Plain numbers are exempt: `-42` and `+42` are numbers, not formulas, and pass through unchanged, while `-2+3` is escaped. Numeric, boolean, and date cells pass through untouched because they can never be formulas. The root free function `escape_csv_formula` is the same escaping, for CSV you build by hand.

Formula cells are escaped the same way in CSV. A formula belongs in XLSX or ODS, where it is written as a formula. In CSV it would execute on open, so it is neutralized here.

A text cell that looks like a formula stays a plain string when you write XLSX or ODS. Text is always written as a string cell, never as a formula or a number, so `=2+5` and `42` in `Text` cells cannot become a live formula or a number.

You can read a leading UTF-8 byte order mark in CSV and TSV input: it is stripped before parsing. You can write one with `csv_use_bom` (see [Configuration](#configuration)) for Excel versions that need the mark to open UTF-8 CSV files correctly.

> [!WARNING]
> CSV injection escaping covers the first character of each value. If you build CSV text by hand instead of using `write_csv`, you get no escaping. Always export through the crate.

## Limits for untrusted files

Spreadsheet files come from untrusted sources, so you bound what a read can do (in `src/config.rs` and `src/excel.rs`):

```rust
// In the environment, or in src/config/:
EXCEL_MAX_FILE_BYTES=10485760
EXCEL_MAX_ROWS=100000
EXCEL_MAX_COLUMNS=256
EXCEL_MAX_CELLS=1000000
```

`max_file_bytes` refuses an input larger than the limit before it is parsed, with `ExcelError::FileTooLarge`. `max_rows`, `max_columns`, and `max_cells` (total cells across all sheets) refuse sheets past those bounds, with `ExcelError::TooManyRows`, `TooManyColumns`, and `TooManyCells`. All default to `0`, which means no limit. Set all of them when you read files your users upload: a row limit alone cannot stop one very wide row or a many-sheet expansion. The same limits apply to chunked CSV imports, including the file-size limit. Direct `Spreadsheet` reads and the reader builder take a `ReadLimits` value, which also carries `max_uncompressed_bytes` (a zip-bomb precheck from the zip headers, XLSX/ODS) and `max_sheets`; the service config sets the file-size, row, column, and cell limits from the environment.

The limits matter because a small zip can expand to a huge sheet. XLSX files are fully parsed before chunking, so the file-size limit is the first bound, and the row, column, and cell limits stop the expanded sheet from handing you millions of cells. Set `max_uncompressed_bytes` on the reader builder to refuse an expanding archive before the parser decompresses it; the size comes from the zip headers, so a forged header can understate it and the dimension limits still matter. CSV imports stream, and every limit still applies as records arrive. ODS reads additionally enforce hard format ceilings whether or not you set limits (see [Reading untrusted files](#reading-untrusted-files)).

The reader itself never writes to disk, so a zip entry named `../evil.txt` cannot escape anywhere: entries are parsed in memory. XML entities in XLSX files are never expanded, so a `DOCTYPE` entity definition fails the read instead of expanding. Non-UTF-8 CSV input is an error, not mojibake.

## Configuration

| Setting | Env | Default |
|---|---|---|
| `chunk_size` | `EXCEL_CHUNK_SIZE` | `1000` |
| `delimiter` | `EXCEL_CSV_DELIMITER` | `,` |
| `has_headers` | `EXCEL_CSV_HAS_HEADERS` | `true` |
| `xlsx_has_headers` | `EXCEL_XLSX_HAS_HEADERS` | `true` |
| `max_file_bytes` | `EXCEL_MAX_FILE_BYTES` | `0` (no limit) |
| `max_rows` | `EXCEL_MAX_ROWS` | `0` (no limit) |
| `max_columns` | `EXCEL_MAX_COLUMNS` | `0` (no limit) |
| `max_cells` | `EXCEL_MAX_CELLS` | `0` (no limit) |
| `csv_use_bom` | `EXCEL_CSV_USE_BOM` | `false` |

The environment variables apply with the `laravel` feature; without it, set the same fields on a plain `ExcelConfig` struct (`ExcelConfig::default()` for the defaults). `chunk_size` is the rows per chunk in a chunked import. `delimiter` is the CSV delimiter, and only its first byte is used. `has_headers` says CSV files have a header row; `xlsx_has_headers` says XLSX sheets have one. When a file has no header row, set the matching flag to `false` and read columns by index. `csv_use_bom` writes a UTF-8 byte order mark at the start of CSV and TSV exports.

## The reader and writer builders

`SpreadsheetReader` and `SpreadsheetWriter` are the fluent builders from the former `simple` module, rebuilt on the typed model in 0.5.0. The builder method names are unchanged; what changed is the vocabulary underneath. There is one `Sheet`, one `Cell`, one `ReadLimits`, and one `ExcelError`, and rows of strings are a view of the typed sheet: `Sheet::from_string_rows` builds one, `Sheet::string_rows` and `Sheet::rows_as_maps` read one back.

Source: `src/reader.rs`, `src/writer.rs`.

The running example in this guide is a people file. It has a header row with `name`, `age`, and `city`, and two data rows: Ada, 36, London and Grace, 28, New York. Every example below uses these same people, so you can follow the values from one section to the next.

### Builders getting started

```rust
use rupirate_excel::{SpreadsheetReader, SpreadsheetWriter};

SpreadsheetWriter::create("people.csv")
    .add_row_map([("name", "Ada"), ("age", "36"), ("city", "London")])
    .add_row_map([("name", "Grace"), ("age", "28"), ("city", "New York")])
    .write()
    .unwrap();

let rows = SpreadsheetReader::create("people.csv").get_rows().unwrap();
assert_eq!(rows[0]["name"], "Ada");
assert_eq!(rows[1]["city"], "New York");
```

You write the people with the writer and read them back with the reader. The first map row sets the header from its keys, in the order you give them. `get_rows` returns one map per data row, keyed by header name.

### Reading files

`SpreadsheetReader::create` takes a path and returns a builder; the format comes from the extension (`.csv`, `.tsv`, `.xlsx`, `.xls`, `.ods`). `SpreadsheetReader::from_bytes(bytes, format)` does the same for bytes already in memory. You chain options on it and finish with `read`, `get_rows`, `get_headers`, `sheet_names`, or `rows_lazy`. The reader reads the file when you call one of those methods, not when you create it. A missing file reports `ExcelError::Unreadable` with the path; an unknown extension reports `ExcelError::InvalidFormat`.

```rust
use rupirate_excel::SpreadsheetReader;

let rows = SpreadsheetReader::create("people.csv")
    .trim_header_row()
    .headers_to_snake_case()
    .get_rows()
    .unwrap();
assert_eq!(rows[0]["name"], "Ada");
```

| Method | What it does |
| --- | --- |
| `no_header_row()` | Treat the file as headerless; rows are keyed by column index (`"0"`, `"1"`, ...) |
| `use_headers([...])` | Use these headers instead of the ones in the file |
| `header_on_row(n)` | Take the header from zero-based row `n`; rows above it are ignored |
| `trim_header_row()` | Trim surrounding whitespace from each header cell |
| `headers_to_snake_case()` | Convert headers to `snake_case` (`"First Name"` becomes `"first_name"`) |
| `use_delimiter(b)` | Use this byte as the CSV/TSV field delimiter |
| `use_field_enclosure(b)` | Use this byte as the CSV/TSV quote character |
| `from_sheet(n)` | Read the sheet at zero-based index `n` (workbooks only) |
| `from_sheet_name(name)` | Read the sheet with this name (workbooks only) |
| `skip(n)` | Skip this many data rows before the first returned row |
| `take(n)` | Return at most this many data rows |
| `with_limits(limits)` | Apply read limits; see [Reading untrusted files](#reading-untrusted-files) |

`read` returns a typed `Spreadsheet` holding the selected sheet, with the header options, `skip`, and `take` applied: the resolved header row becomes row 0 with `has_headers` true, followed by the data rows. `get_rows` returns the same data as maps of strings. `get_headers` returns the resolved headers, or `None` when the file has no header row and you set no custom headers. Custom headers win over the headers in the file. When a header name repeats, the last column with that name wins in the row maps (note `Row::by_heading` is first-wins).

`header_on_row` counts from zero, so `header_on_row(2)` takes the third row as the header. It has no effect with `no_header_row`. When the file ends before the header row, `get_rows` returns an empty vector.

Cell values stringify the typed way in `get_rows` and `rows_lazy`: numbers without a trailing `.0` when whole, booleans as `true`/`false`, dates as their Excel serial (a cell holding 2026-01-15 reads back as `"46037"`), formulas as the formula text (ODS) or the cached value (XLSX), and empty cells as `""`. A leading UTF-8 byte order mark in CSV/TSV input is stripped.

#### Streaming CSV rows

```rust
use rupirate_excel::SpreadsheetReader;

let mut rows = SpreadsheetReader::create("people.csv").rows_lazy().unwrap();
for row in rows.by_ref() {
    let row = row.unwrap();
    println!("{} is {}", row["name"], row["age"]);
}
```

`rows_lazy` streams a CSV or TSV file one row at a time, as maps, without loading the whole file. The header row is read when you create the iterator; data rows are read as you iterate. You can stop early and the rest of the file is never read.

`skip`, `take`, custom headers, delimiters, and read limits all work with the lazy iterator. The iterator yields `ExcelError` when a record fails to parse or a read limit is hit.

> [!WARNING]
> `rows_lazy` streams CSV and TSV files only. Workbooks load the selected sheet, so `rows_lazy` returns an `InvalidFormat` error for XLSX, XLS, and ODS files. Use `get_rows` for those.

Blank lines in a CSV file are skipped by the CSV parser and never appear as rows. There is no option to keep them.

#### Picking a sheet

```rust
use rupirate_excel::{SpreadsheetReader, SpreadsheetWriter};

SpreadsheetWriter::create("people.xlsx")
    .add_row(["name", "age"])
    .add_row(["Ada", "36"])
    .add_new_sheet("Cities")
    .add_row(["city"])
    .add_row(["London"])
    .write()
    .unwrap();

let names = SpreadsheetReader::create("people.xlsx").sheet_names().unwrap();
assert_eq!(names, vec!["Sheet1".to_string(), "Cities".to_string()]);

let cities = SpreadsheetReader::create("people.xlsx")
    .from_sheet_name("Cities")
    .get_rows()
    .unwrap();
```

`sheet_names` lists the sheets in workbook order. CSV and TSV files always report `["Sheet1"]`. You pick a sheet with `from_sheet` by zero-based index or `from_sheet_name` by name. A missing sheet returns a `NoSuchSheet` error.

### Writing files

`SpreadsheetWriter::create` takes a path and returns a builder; the format comes from the extension (`.csv`, `.tsv`, `.xlsx`, `.ods`; XLS is read-only and writing it is an `InvalidFormat` error). You add rows and finish with `write` to save the file or `write_to` to stream it into any writer. `create` writes CSV/TSV files with a UTF-8 byte order mark; `create_without_bom` skips it.

```rust
use rupirate_excel::SpreadsheetWriter;

SpreadsheetWriter::create("people.xlsx")
    .set_header_bold(true)
    .add_row(["name", "age", "city"])
    .add_row(["Ada", "36", "London"])
    .add_row(["Grace", "28", "New York"])
    .write()
    .unwrap();
```

Values convert into `Cell` with `Into`: strings become text and are never inferred as numbers or formulas, so `"42"`, `"007"`, and `"=2+2"` all read back as the text you wrote, in every format. Pass numbers as numbers (`add_row([36, 28])`, `42.0`) when you want number cells, and mix types in one row with explicit cells (`add_row([Cell::Text("Ada".into()), Cell::Number(36.0)])`).

| Method | What it does |
| --- | --- |
| `add_row([...])` | Add one row of values to the current sheet |
| `add_row_map([("name", "Ada")])` | Add one row as ordered pairs; the first row sets the header from its keys |
| `add_rows([...])` | Add several rows of values |
| `add_header([...])` | Set the header row of the current sheet explicitly |
| `no_header_row()` | Write no header row; stops `add_row_map` from creating one |
| `use_delimiter(b)` | Use this byte as the CSV/TSV field delimiter |
| `use_field_enclosure(b)` | Use this byte as the CSV/TSV quote character |
| `set_header_bold(true)` | Render the header row bold in XLSX files (CSV, TSV, and ODS ignore it) |
| `add_new_sheet(name)` | Add a new sheet and make it current |
| `name_current_sheet(name)` | Rename the current sheet |
| `get_path()` | The path this writer writes to |

`add_row_map` sets the header from the first row's keys, in the order you give them. Pass the pairs as an array or a vector so the order is stable; a `HashMap` iterates in an arbitrary order. Later map rows are ordered by that header, values for missing keys are empty cells, and keys past the header are dropped. An explicit `add_header` wins over the keys from map rows.

Sheet names follow Excel's rules on XLSX write: 1 to 31 characters, no `[ ] : * ? / \` characters, not the reserved `History`, no leading or trailing apostrophe, and no duplicates in one workbook (case-insensitively). ODS names must be non-empty, free of `[ ] : * ? / \`, and unique. A bad name returns an `InvalidSheetName` error and no file is created or truncated; the same validate-before-create rule covers CSV options and the XLSX/ODS dimension limits.

#### Writing several sheets

```rust
use rupirate_excel::SpreadsheetWriter;

SpreadsheetWriter::create("people.ods")
    .add_row(["name", "age"])
    .add_row(["Ada", "36"])
    .add_new_sheet("Cities")
    .add_row(["city"])
    .add_row(["London"])
    .write()
    .unwrap();
```

`add_new_sheet` adds a sheet and makes it current, so later rows go there. XLSX and ODS files write every sheet. CSV and TSV files write the first sheet only and drop the rest.

#### Streaming to a writer

```rust
use rupirate_excel::SpreadsheetWriter;

let bytes: Vec<u8> = SpreadsheetWriter::create("people.csv")
    .add_row(["name", "age"])
    .add_row(["Ada", "36"])
    .write_to(Vec::new())
    .unwrap();
```

`write_to` writes the file into any writer, such as an HTTP response body or a `Vec<u8>`. The format still comes from the path's extension, so keep the filename right even though no file is created. The writer is not closed, and is returned. CSV/TSV rows stream one at a time; XLSX streams through the workbook writer's sink (which is why the sink must be `Send`); ODS is built in memory and written in one go. Rows are accumulated in the builder either way, so this bounds the serialization, not the row storage.

### Working with rows as maps

```rust
use rupirate_excel::Sheet;

let sheet = Sheet::from_string_rows(
    "People",
    vec![
        vec!["name".to_string(), "age".to_string()],
        vec!["Ada".to_string(), "36".to_string()],
    ],
    true,
);
let maps = sheet.rows_as_maps();
assert_eq!(maps[0]["name"], "Ada");
```

`rows_as_maps` returns the data rows as maps from heading to cell value. Rows shorter than the heading row get empty strings for the missing cells, and cells past the last heading are dropped. When a heading repeats, the last column with that name wins. A sheet without headings keys every row by column index instead.

### Reading untrusted files

```rust
use rupirate_excel::{ReadLimits, SpreadsheetReader, SpreadsheetWriter};

SpreadsheetWriter::create("upload.xlsx")
    .add_row(["name", "age", "city"])
    .add_row(["Ada", "36", "London"])
    .add_row(["Grace", "28", "New York"])
    .write()
    .unwrap();

let limits = ReadLimits::new()
    .max_file_bytes(10_000_000)
    .max_rows(100_000)
    .max_uncompressed_bytes(50_000_000)
    .max_columns(256)
    .max_cells(1_000_000)
    .max_sheets(64);

let rows = SpreadsheetReader::create("upload.xlsx")
    .with_limits(limits)
    .get_rows()
    .unwrap();
```

Spreadsheet files come from untrusted sources, and a small zip can expand to a huge sheet. Set limits when the file comes from outside your control. `0` in any field means no limit; set all of them for untrusted files, because a row limit alone cannot stop one very wide row or a many-sheet expansion. The limits apply to the whole workbook, not just the selected sheet, and to `sheet_names` and the lazy iterator too.

| Limit | What it checks |
| --- | --- |
| `max_file_bytes` | Refuse input larger than this many bytes, before parsing |
| `max_rows` | Refuse sheets with more rows than this; the header row counts |
| `max_uncompressed_bytes` | Refuse XLSX and ODS files whose zip entries expand past this many bytes in total |
| `max_columns` | Refuse sheets with more columns than this in any row |
| `max_cells` | Refuse workbooks with more cells than this in total, across all sheets |
| `max_sheets` | Refuse workbooks with more sheets than this |

`max_file_bytes` is checked from the file size before opening it. `max_uncompressed_bytes` is checked from the zip headers before parsing starts, which stops a zip bomb before the parser decompresses it. `max_rows`, `max_columns`, and `max_cells` are checked while CSV records are read (including the lazy iterator), from a workbook sheet's declared dimensions before its cells are cloned, and inside the ODS parser as repeated rows and columns expand.

> [!WARNING]
> The uncompressed size comes from the zip headers, so a forged header can understate it. Set `max_rows`, `max_columns`, and `max_cells` too. XLS files are not zip-based, so the uncompressed limit does not apply to them.

ODS reads enforce hard format ceilings whether or not you set limits: a 32 MiB decompressed `content.xml` (read through a capped reader, never fully decompressed past the cap), 1,048,576 rows, 16,384 columns, 4,194,304 cells per sheet, 1,024 sheets, and 8,388,608 workbook cells. Your limits can only tighten these, never raise them.

The reader never extracts zip entries to disk. It reads entries by name into memory, so a zip-slip entry with a `../` name cannot escape the archive.

### CSV safety

```rust
use rupirate_excel::escape_csv_formula;

assert_eq!(escape_csv_formula("=2+5"), "'=2+5");
assert_eq!(escape_csv_formula("-42"), "-42");
```

Every CSV/TSV write escapes formula injection. When a text or formula value starts with `=`, `+`, `-`, `@`, `|`, or `%` after any leading spaces, tabs, or carriage returns, the writer prefixes it with a single quote, so spreadsheet apps treat it as text instead of executing it as a formula. This covers the classic vectors, including `=2+5+cmd|' /C calc'!A0`, `@SUM(1+1)`, and values with leading whitespace or tabs.

Plain numbers are never escaped. `-42` and `+42` are numbers, not formulas, and escaping them would corrupt the data on round-trip. Anything that is not a plain finite number but starts with a trigger character, such as `-2+3`, is escaped.

Text cells never become formulas in XLSX or ODS either. A text cell holding `=2+5` is written as a string cell and reads back as the text `"=2+5"`; only `Cell::Formula` writes a live formula.

### Errors

All failures come back as `ExcelError`, which is `#[non_exhaustive]`: match the variants you handle and keep a wildcard arm. The table lists the variants you match on most often.

| Variant | When it happens |
| --- | --- |
| `Unreadable { path, source }` | The file cannot be opened or read |
| `Unwritable { path, source }` | The file cannot be created or written |
| `InvalidFormat(message)` | Unknown extension, writing XLS, or bytes that are not the claimed format |
| `InvalidSheetName(name)` | A sheet name breaks the workbook rules or repeats |
| `NoSuchSheet(name)` | No sheet with that name or index exists |
| `InvalidCsvOptions(message)` | The delimiter/enclosure combination is invalid |
| `FileTooLarge { size, max }` | The input passes `max_file_bytes` |
| `TooManyRows { rows, max }` | A sheet passes `max_rows` |
| `TooManyColumns { columns, max }` | A sheet passes `max_columns` |
| `TooManyCells { cells, max }` | The workbook passes `max_cells` |
| `UncompressedTooLarge { size, max }` | The zip entries pass `max_uncompressed_bytes` |
| `Csv(error)` | The CSV data cannot be parsed |
| `XlsxRead` / `XlsxOpen` / `XlsxWrite` | The XLSX/XLS reader or writer failed |
| `Zip(error)` / `Xml(error)` | The ODS archive or its `content.xml` failed |
| `Io(error)` | A plain I/O error |

A missing file reports `Unreadable`, not a parse error. A file with the wrong extension reports `InvalidFormat`.

## ODS in detail

ODS is read and written by the codec internalised from the former `rupirate-spreadsheet-ods` crate (`src/ods.rs`). The writer produces a minimal valid ODS document: the `mimetype` entry first and stored, then `content.xml` and the manifest. It opens in LibreOffice Calc. There is no styling, merged-cell, column-width, or freeze-pane support in ODS output; those sheet settings are XLSX-only and are ignored here. Repeated rows and columns expand on read, as LibreOffice writes them, under the ceilings above. Significant whitespace (leading, trailing, and repeated spaces, tabs, line breaks, multiple paragraphs) round-trips through the `text:s` / `text:tab` / `text:line-break` encoding. Characters that cannot appear in XML 1.0 are replaced with U+FFFD on write.

Typed cells map as follows:

| Cell | ODS write | ODS read |
| --- | --- | --- |
| `Text` | string cell, always (never float-inferred) | `Text` |
| `Number` | float cell (non-finite numbers write as text) | `Number` (percentage/currency cells too) |
| `Bool` | boolean cell | `Bool` |
| `Empty` | empty cell | `Empty` |
| `DateTime(serial)` | ISO date, or datetime when the serial has a time part | `DateTime` serial (time-only/duration cells read as `Text`) |
| `Formula` | `table:formula` verbatim, no cached value | `Formula` text; the cached value is dropped |

Formulas are never translated between Excel syntax (`=SUM(A1:A3)`) and ODF syntax (`of:=SUM([.A1:.A3])`): write the syntax of the format you are writing. Nothing in a formula is sanitized, so never put untrusted input in one.

## Migrating from the `simple` module and `rupirate-spreadsheet-ods`

0.5.0 removes both predecessor vocabularies. The builder migration is mechanical:

| Before (0.4 `simple`) | After (0.5) |
| --- | --- |
| `SimpleExcelReader::create(path)` | `SpreadsheetReader::create(path)` |
| `SimpleExcelWriter::create(path)` | `SpreadsheetWriter::create(path)` |
| `SimpleExcel::read(path)` / `read_csv` / `read_xlsx` / `read_xls` / `read_ods` | `SpreadsheetReader::create(path).read()` (typed) or `.get_rows()` (maps) |
| `SimpleExcel::sheet_names(path)` | `SpreadsheetReader::create(path).sheet_names()` |
| `SimpleExcel::write(path, &sheet)` / `write_sheets` | `SpreadsheetWriter` builder, or `Excel::save_xlsx` / `save_csv` / `save_ods` |
| `SimpleExcel::write_csv(path, &rows)` / `write_csv_to` | `SpreadsheetWriter::create_without_bom(path).add_rows(rows).write()` / `.write_to(writer)` |
| `simple::Sheet { name, rows }` | `Sheet::from_string_rows(name, rows, has_headers)`, `sheet.string_rows()` |
| `SimpleExcelError` | `ExcelError` (`UnsupportedFormat` → `InvalidFormat`, `SheetNotFound` → `NoSuchSheet`) |
| `simple::ReadLimits` `Option` fields, `with_max_*` | `ReadLimits` `0 = no limit` fields, `max_*` builders |
| `simple::escape_csv_formula` | `escape_csv_formula` at the crate root |

Behaviour changes: string cells are no longer number-inferred on XLSX/ODS write (`"42"` writes as text; pass `42`/`42.0` for a number), CSV text `"-42"` is no longer formula-escaped, the writer also writes TSV and ODS, `write_to` requires a `Send` sink, and read limits apply workbook-wide.

The ODS crate migration has no drop-in shim, because its types were a parallel vocabulary:

| Before (`rupirate-spreadsheet-ods` 0.2) | After (0.5) |
| --- | --- |
| `Ods::read(path)` | `SpreadsheetReader::create(path).read()` + `Sheet::string_rows()` |
| `Ods::read_workbook(path)` / `read_bytes` / `read_workbook_bytes` | `Excel::read_path(path)` / `Spreadsheet::from_ods_bytes(bytes, has_headers)` |
| `Ods::read_typed*` / `read_workbook_typed*` | the same typed reads; cells are already typed |
| `Ods::sheet_names*` | `SpreadsheetReader::create(path).sheet_names()` |
| `Ods::read_sheet(path, name)` / `read_sheet_at(path, i)` | `SpreadsheetReader::create(path).from_sheet_name(name).read()` / `.from_sheet(i).read()` |
| `Ods::write(path, name, &rows)` | `Spreadsheet::from_string_rows(name, rows, true)` + `Excel::save_ods` |
| `Ods::write_bytes` / `write_workbook_bytes` / `write_typed_bytes` | `Spreadsheet::to_ods_bytes()` |
| `Sheet` / `Workbook` / `TypedSheet` / `TypedWorkbook` | `Sheet` / `Spreadsheet` |
| `Cell::Boolean(b)` | `Cell::Bool(b)` |
| `Cell::Date(iso)` | `Cell::DateTime(serial)`; convert with `date_parts_to_excel_serial` / `excel_serial_to_date_parts` |
| `Cell::Formula { formula, value }` | `Cell::Formula(formula)`; the cached value is not kept |
| `OdsError::Invalid` | `ExcelError::InvalidFormat`; limit errors are `TooManyRows` / `TooManyColumns` / `TooManyCells` / `FileTooLarge` |
| `ReadLimits` protective defaults, `with_max_*` | `ReadLimits` `0 = no limit`, `max_*` builders; ODS ceilings always apply and cannot be raised |

Behaviour changes: string rows write as text cells with no float inference (so `"1e2"` and `"007"` keep their spelling as text), a formula's cached value is dropped on read, dates arrive as `DateTime` serials, time-only/duration cells arrive as text, and empty cells arrive as `Cell::Empty` (stringifying to `""`).


## Which crate?

This one. `rupirate-excel` is the only spreadsheet package in rupirate since 0.5.0: typed import/export, the fluent reader/writer builders, and ODS read/write in one crate with one vocabulary. The former `simple` module and the former `rupirate-spreadsheet-ods` crate are deprecated in its favour; see [Migrating](#migrating-from-the-simple-module-and-rupirate-spreadsheet-ods). (`rupirate-spreadsheet-ods` 0.2.0 was published on crates.io in December 2026; earlier docs here wrongly said it was not. Do not confuse either crate with the unrelated `spreadsheet-ods` crate on crates.io, which also reads and writes ODS with styles and round-trip support.)

## Limitations

- XLS is read-only. There is no XLS writer, and no HTML, Gnumeric, or SLK reader.
- XLSX files are fully parsed before chunking starts. Set `max_file_bytes`, `max_rows`, `max_columns`, and `max_cells` for untrusted files, and `max_uncompressed_bytes` on the reader builder.
- There is no queued export or import, and no import or export events. The chunk callback is the hook for progress and batching.
- There are no charts, drawings, or automatic column sizing. Column widths are set by hand.
- There is no rule-engine validator. Validate rows in `FromExcelRow` and collect failures with `rows_as_collecting`.
- Formula cells are never evaluated and never translated between Excel and ODF syntax. XLSX reads return a formula's cached value; ODS reads return the formula text with the cached value dropped. ODS writes carry no cached value.
- `Cell::DateTime` keeps the raw Excel serial. Convert it with `as_date_parts`, `excel_serial_to_date_parts`, and `date_parts_to_excel_serial`, or your date library of choice. ODS time-only and duration cells read as text; there is no duration variant.
- Column widths, bold headers, freeze panes, and document properties apply to XLSX export only and are ignored for ODS and CSV. ODS output is plain tables: no styling, merged cells, charts, or images.
- CSV and TSV files have one sheet, always named `"Sheet1"`, blank lines are skipped, and multi-sheet CSV/TSV writes keep the first sheet only. The writer builder accumulates rows in memory; `write_to` streams the serialization, not the row storage.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/LICENSE).
