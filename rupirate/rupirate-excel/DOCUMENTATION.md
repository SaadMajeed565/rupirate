# rupirate-excel

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Reading Spreadsheets](#reading-spreadsheets)
  - [Reading one sheet by name](#reading-one-sheet-by-name)
  - [Guessing the format](#guessing-the-format)
- [Writing Spreadsheets](#writing-spreadsheets)
  - [Saving to disk](#saving-to-disk)
  - [Download responses](#download-responses)
- [Typed Rows](#typed-rows)
  - [Collecting failures instead of stopping](#collecting-failures-instead-of-stopping)
- [Chunked Imports](#chunked-imports)
  - [Import options](#import-options)
  - [Importing every sheet](#importing-every-sheet)
- [The Reader and Writer Builders](#the-reader-and-writer-builders)
  - [Reading files](#reading-files)
  - [Streaming CSV rows](#streaming-csv-rows)
  - [Picking a sheet](#picking-a-sheet)
  - [Writing files](#writing-files)
  - [Writing several sheets](#writing-several-sheets)
  - [Streaming to a writer](#streaming-to-a-writer)
  - [Working with rows as maps](#working-with-rows-as-maps)
- [Formulas and Dates](#formulas-and-dates)
- [Styling and Document Properties](#styling-and-document-properties)
- [CSV Safety](#csv-safety)
- [Limits for Untrusted Files](#limits-for-untrusted-files)
- [ODS in Detail](#ods-in-detail)
- [Configuration](#configuration)
  - [Building the service in code](#building-the-service-in-code)
- [Errors](#errors)
- [API Reference](#api-reference)
  - [Excel](#excel)
  - [The model](#the-model)
  - [Builders](#builders)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-excel` reads and writes spreadsheets in any Rust app. A Laravel Rust app can also resolve the service from the container and return download responses, with the `laravel` feature. You build a `Spreadsheet` from rows, write it as XLSX, ODS, CSV, or TSV, and read files back into the same model. XLS is read-only. You map rows to your own types with two traits, and you import large files in chunks so your callback never holds every row at once.

One vocabulary covers the whole package. The fluent reader and writer builders and the ODS codec sit on the same typed model, and rows of strings are a view of that model, not a second one.

The core pieces are:

- `Spreadsheet`, `Sheet`, `Row`, and `Cell` in `src/spreadsheet.rs` hold the data. A `Cell` is `Empty`, `Text`, `Number`, `Bool`, `DateTime`, or `Formula`.
- `Excel` in `src/excel.rs` is the service. Build it with `Excel::default()` or `Excel::new(config)`, or resolve it from the container with the `laravel` feature. It reads, writes, saves, and imports. Downloads need the `laravel` feature.
- `SpreadsheetReader` in `src/reader.rs` and `SpreadsheetWriter` in `src/writer.rs` are the fluent builders over the same model: header options, sheet selection, lazy CSV rows, map rows.
- The ODS codec in `src/ods.rs` reads and writes ODS, with hard hostile-archive ceilings on reads.
- `FromExcelRow` and `ToExcelRow` in `src/excel.rs` map between rows and your types.
- `ExcelConfig` in `src/config.rs` holds the chunk size, the CSV delimiter, the header flags, and the safety limits.
- `ExcelServiceProvider` in `src/provider.rs` registers the service. It exists only with the `laravel` feature.

Three entry points, one model:

```mermaid
flowchart LR
    S[Spreadsheet model] --> E[Excel service]
    S --> R[SpreadsheetReader]
    S --> W[SpreadsheetWriter]
    E --> F[XLSX / XLS / ODS / CSV / TSV]
    R --> F
    W --> F
```

This guide uses one example throughout: a users spreadsheet with three columns, `Name`, `Age`, and `City`, and two rows, Ada (36, London) and Grace (28, New York). The builder sections use the same people in a `users.csv` file with lowercase headers. Swap in your own data. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable. The facade enables the `laravel` feature for you.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["excel"] }
```

```bash
# Or with cargo:
cargo add rupirate --features excel
```

Or install the crate directly. A plain install is framework-free: the typed API, the reader and writer builders, the ODS codec, and `Excel::default()`, with no Laravel Rust in your dependency tree and no provider to register.

```toml
[dependencies]
rupirate-excel = "0.5.1"
```

For the Laravel Rust integration on a direct install (`ExcelServiceProvider`, the environment-backed `ExcelConfig`, and the download response helpers), opt in with the `laravel` feature. It is the only feature and it is never default. ODS read and write are always on, because its dependencies are already in the tree and a gate would save nothing.

```toml
[dependencies]
rupirate-excel = { version = "0.5.1", features = ["laravel"] }
```

Examples in this guide use the facade paths (`rupirate::excel::...`). If you installed the crate directly, use `rupirate_excel::...` instead. Everything else is identical.

With the `laravel` feature (or the facade), register the provider in your application:

```rust
use laravel::Application;
use rupirate::excel::ExcelServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(ExcelServiceProvider);
});
```

Then resolve `Excel` from the container in a handler, or inject it. No database and no migration are needed. Without the feature, build the service directly with `Excel::default()` or `Excel::new(config)`. `ExcelConfig::default()` gives the same defaults the environment would.

## Getting Started

Here is the users example end to end, framework-free: build the spreadsheet, write it as XLSX, read it back, and check the names.

```rust
use rupirate::excel::{Cell, Excel, ExcelError, Spreadsheet};

fn users_round_trip() -> Result<(), ExcelError> {
    let excel = Excel::default();
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age", "City"],
        [
            vec![
                Cell::Text("Ada".into()),
                Cell::Number(36.0),
                Cell::Text("London".into()),
            ],
            vec![
                Cell::Text("Grace".into()),
                Cell::Number(28.0),
                Cell::Text("New York".into()),
            ],
        ],
    );

    let bytes = excel.write_xlsx(&sheet)?;
    let read_back = excel.read_xlsx(&bytes)?;
    let users = read_back.first_sheet().unwrap();

    let names: Vec<&str> = users
        .data()
        .iter()
        .filter_map(|row| row.string_by_heading("Name"))
        .collect();
    assert_eq!(names, vec!["Ada", "Grace"]);
    Ok(())
}
```

In a Laravel Rust handler you inject the same service and return a download instead of bytes:

```rust
use laravel::container::Inject;
use rupirate::excel::{Cell, Excel, Spreadsheet};

pub async fn export_users(
    excel: Inject<Excel>,
) -> laravel::Result<laravel::http::Download> {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age", "City"],
        [
            vec![
                Cell::Text("Ada".into()),
                Cell::Number(36.0),
                Cell::Text("London".into()),
            ],
            vec![
                Cell::Text("Grace".into()),
                Cell::Number(28.0),
                Cell::Text("New York".into()),
            ],
        ],
    );
    Ok(excel.download_xlsx(&sheet, "users.xlsx")?)
}
```

The rest of this guide takes each piece in turn, using the same users.

## Reading Spreadsheets

`Excel` reads XLSX, XLS, ODS, CSV, and TSV:

```rust
use rupirate::excel::{Cell, Excel, ExcelError};

fn read_users(bytes: &[u8]) -> Result<Vec<String>, ExcelError> {
    let excel = Excel::default();
    let spreadsheet = excel.read_xlsx(bytes)?;
    let sheet = spreadsheet.first_sheet().unwrap();

    let mut names = Vec::new();
    for row in sheet.data() {
        if let Some(name) = row.string_by_heading("Name") {
            names.push(name.to_owned());
        }
        let _age = row.by_heading("Age").and_then(Cell::as_i64);
        let _first = row.cell(0).and_then(Cell::as_str);
    }
    Ok(names)
}
```

`read_xlsx`, `read_xls`, and `read_ods` read every sheet in the file. `read_csv` and `read_tsv` read one sheet named `Sheet1`. Each reader applies the configured header flag and limits. A file that is not the format it claims to be returns an error. ODS reads keep formula text, deliver dates as `DateTime` serials, and trim trailing empty rows.

You read cells by index or by heading. `row.cell(0)` is the first cell, `row.by_heading("Age")` is the cell under that heading, and `row.string_by_heading("Name")` is the same as text. `row.index` is the 0-based row in the sheet, headings included. When headings repeat, `by_heading` returns the first match.

Cell accessors convert for you: `as_str` for text, `as_f64` and `as_i64` for numbers (text parses, booleans read as `1`/`0`), `as_bool` for booleans (`true`/`false`/`yes`/`no`, `1`/`0`), `is_empty`, `as_date_parts` for dates, and `to_string_value` for the string form of any cell. Numbers stringify without a trailing `.0` when whole, booleans as `true`/`false`, dates as their serial, formulas as the formula text, and empty cells as `""`.

### Reading one sheet by name

You read a single sheet out of an XLSX file with `read_xlsx_sheet`:

```rust
use rupirate::excel::{Excel, ExcelError, Sheet};

fn users_sheet(bytes: &[u8]) -> Result<Sheet, ExcelError> {
    Excel::default().read_xlsx_sheet(bytes, "Users")
}
```

You get `ExcelError::NoSuchSheet` when the file has no sheet by that name. `Spreadsheet::sheet(name)`, `first_sheet()`, and `sheet_names()` do the same lookups on a spreadsheet you already read.

### Guessing the format

You read bytes when you only know the extension:

```rust
use rupirate::excel::{Excel, ExcelError, Spreadsheet};

fn read_upload(bytes: &[u8], extension: &str) -> Result<Spreadsheet, ExcelError> {
    Excel::default().read(bytes, extension)
}

fn read_users_file() -> Result<Spreadsheet, ExcelError> {
    Excel::default().read_path("users.xlsx")
}
```

`read` accepts `xlsx`, `xls`, `ods`, `csv`, and `tsv`, with or without a leading dot, in any case. Anything else returns `ExcelError::InvalidFormat`. `read_path` guesses from the file extension and names the path in `ExcelError::Unreadable` when the file cannot be opened.

The model reads directly too, when you want per-call header and limit control: `Spreadsheet::from_xlsx_bytes`, `from_xls_bytes`, `from_ods_bytes`, `from_csv_bytes`, `from_tsv_bytes`, and `from_bytes(bytes, format)`, each with a `with_limits` variant that takes a `ReadLimits`. `Format::from_extension` maps an extension to a `Format`.

## Writing Spreadsheets

`Excel` writes XLSX, ODS, CSV, and TSV:

```rust
use rupirate::excel::{Cell, Excel, ExcelError, Spreadsheet};

fn users_bytes() -> Result<(Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>), ExcelError> {
    let excel = Excel::default();
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age", "City"],
        [vec![
            Cell::Text("Ada".into()),
            Cell::Number(36.0),
            Cell::Text("London".into()),
        ]],
    );

    Ok((
        excel.write_xlsx(&sheet)?,
        excel.write_ods(&sheet)?,
        excel.write_csv(&sheet)?,
        excel.write_tsv(&sheet)?,
    ))
}
```

`write_xlsx` and `write_ods` write every sheet in the spreadsheet. `write_csv` and `write_tsv` write the first sheet only. A spreadsheet with no sheets returns an error, and a sheet name breaking the workbook rules fails the write with `InvalidSheetName` before any file is created. Text cells are written as strings in every format, never inferred as numbers. Date cells are written as their Excel serial number in XLSX and as ISO date or datetime values in ODS.

You build multi-sheet spreadsheets with `add_sheet`. The model writes directly too: `to_xlsx_bytes`, `to_ods_bytes`, `to_csv_bytes`, `to_csv_string`, `to_tsv_bytes`, and `to_tsv_string`.

```rust
use rupirate::excel::{ExcelError, Sheet, Spreadsheet};

fn two_sheets() -> Result<Vec<u8>, ExcelError> {
    let users = Sheet::from_string_rows(
        "Users",
        vec![
            vec!["Name".to_string(), "Age".to_string()],
            vec!["Ada".to_string(), "36".to_string()],
        ],
        true,
    );
    let cities = Sheet::new("Cities");

    Spreadsheet::new()
        .add_sheet(users)
        .add_sheet(cities)
        .to_xlsx_bytes()
}
```

### Saving to disk

You write a spreadsheet straight to a file:

```rust
use rupirate::excel::{Cell, Excel, ExcelError, Spreadsheet};

fn save_users() -> Result<(), ExcelError> {
    let excel = Excel::default();
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [vec![Cell::Text("Ada".into()), Cell::Number(36.0)]],
    );

    excel.save_xlsx(&sheet, "exports/users.xlsx")?;
    excel.save_ods(&sheet, "exports/users.ods")?;
    excel.save_csv(&sheet, "exports/users.csv")?;
    excel.save_tsv(&sheet, "exports/users.tsv")?;
    Ok(())
}
```

Each method creates or truncates the file, and names the path in `ExcelError::Unwritable` when it cannot. The parent directory must already exist.

### Download responses

With the `laravel` feature, you return a spreadsheet from a handler with a download response. Each format has its own helper and content type:

| Method | Content type |
|---|---|
| `download_xlsx` | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet` |
| `download_ods` | `application/vnd.oasis.opendocument.spreadsheet` |
| `download_csv` | `text/csv` |
| `download_tsv` | `text/tab-separated-values` |

```rust
use laravel::container::Inject;
use rupirate::excel::{Cell, Excel, Spreadsheet};

pub async fn export_users_csv(
    excel: Inject<Excel>,
) -> laravel::Result<laravel::http::Download> {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [vec![Cell::Text("Ada".into()), Cell::Number(36.0)]],
    );
    Ok(excel.download_csv(&sheet, "users.csv")?)
}
```

## Typed Rows

You map rows to your own type with `FromExcelRow`:

```rust
use rupirate::excel::{Cell, Excel, ExcelError, FromExcelRow, Row, Sheet};

struct User {
    name: String,
    age: i64,
    city: String,
}

impl FromExcelRow for User {
    fn from_row(row: Row<'_>) -> Result<Self, ExcelError> {
        Ok(Self {
            name: row.string_by_heading("Name").unwrap_or("").to_owned(),
            age: row.by_heading("Age").and_then(Cell::as_i64).unwrap_or(0),
            city: row.string_by_heading("City").unwrap_or("").to_owned(),
        })
    }
}

fn users_from(sheet: &Sheet) -> Result<Vec<User>, ExcelError> {
    Excel::default().rows_as(sheet)
}
```

`rows_as` stops at the first row that fails, with `ExcelError::InvalidRow` carrying the row index. Return `invalid_row(row.index, message)` from `from_row` when a row cannot be mapped, and the service fills in the index. `Vec<Cell>` and `Vec<String>` already implement `FromExcelRow`, so you can read raw rows without a type of your own.

You write your type back out with `ToExcelRow`:

```rust
use rupirate::excel::{from_typed_rows, Cell, Spreadsheet, ToExcelRow};

struct User {
    name: String,
    age: i64,
    city: String,
}

impl ToExcelRow for User {
    fn headings() -> Vec<String> {
        vec!["Name".into(), "Age".into(), "City".into()]
    }

    fn to_row(&self) -> Vec<Cell> {
        vec![
            Cell::Text(self.name.clone()),
            Cell::Number(self.age as f64),
            Cell::Text(self.city.clone()),
        ]
    }
}

fn users_sheet() -> Spreadsheet {
    let users = vec![
        User { name: "Ada".into(), age: 36, city: "London".into() },
        User { name: "Grace".into(), age: 28, city: "New York".into() },
    ];
    from_typed_rows("Users", &users)
}
```

`from_typed_rows` builds the sheet with the headings from the type. `Cell` also converts from `String`, `&str`, `f64`, `f32`, `i64`, `i32`, `u32`, `usize`, and `bool` with `From`, so rows of plain values convert without naming the variant.

### Collecting failures instead of stopping

You collect the rows that fail instead of stopping at the first one:

```rust
use rupirate::excel::{Cell, Excel, ExcelError, FromExcelRow, Row, Sheet};

struct User {
    name: String,
    age: i64,
}

impl FromExcelRow for User {
    fn from_row(row: Row<'_>) -> Result<Self, ExcelError> {
        let age = row
            .by_heading("Age")
            .and_then(Cell::as_i64)
            .ok_or_else(|| {
                rupirate::excel::invalid_row(row.index, "age is not a number")
            })?;
        Ok(Self {
            name: row.string_by_heading("Name").unwrap_or("").to_owned(),
            age,
        })
    }
}

fn import_users(sheet: &Sheet) -> Vec<User> {
    let (users, failures) = Excel::default().rows_as_collecting::<User>(sheet);
    for failure in &failures {
        eprintln!("row {}: {}", failure.row, failure.message);
    }
    users
}
```

You get the mapped rows and a `Vec<ImportFailure>`, each with its row index and message. Rows that map cleanly still come back, so you can store the good rows and report the bad ones. This is the validation hook: there is no rule-engine validator, so checks live in `from_row`.

## Chunked Imports

You import in chunks so a large file never holds every row in your callback at once:

```rust
use rupirate::excel::{Excel, ExcelError};

fn import_users(bytes: &[u8]) -> Result<usize, ExcelError> {
    let excel = Excel::default();
    let mut names = Vec::new();

    let total = excel.import_xlsx_in_chunks(bytes, None, |rows| {
        for row in rows {
            names.push(row.string_by_heading("Name").unwrap_or("").to_owned());
        }
        Ok(())
    })?;

    assert_eq!(total, names.len());
    Ok(total)
}
```

The callback runs once per chunk of data rows. The header row is skipped. Read it from `Sheet::headings` first if you need it. The return value is the number of data rows processed. Pass a chunk size as the second argument to override the configured default (`EXCEL_CHUNK_SIZE`, 1000), or `None` to use it.

CSV imports stream record by record, so the whole file never sits in memory:

```rust
use rupirate::excel::{Excel, ExcelError};

fn import_users_csv(bytes: &[u8]) -> Result<usize, ExcelError> {
    Excel::default().import_csv_in_chunks(bytes, None, |rows| {
        for row in rows {
            println!("{}", row.string_by_heading("Name").unwrap_or(""));
        }
        Ok(())
    })
}
```

XLSX files are fully parsed before chunking starts. Chunking bounds what your callback holds at once, not the parse.

### Import options

You shape an import with `ImportOptions`:

```rust
use rupirate::excel::{Excel, ExcelError, ImportOptions};

fn import_some_users(bytes: &[u8]) -> Result<usize, ExcelError> {
    let options = ImportOptions::new()
        .sheet("Users")
        .start_row(10)
        .limit(500)
        .skip_empty_rows(true);

    Excel::default().import_xlsx_in_chunks_with_options(
        bytes,
        options,
        None,
        |rows| {
            for row in rows {
                println!("{}", row.string_by_heading("Name").unwrap_or(""));
            }
            Ok(())
        },
    )
}
```

`sheet` imports that sheet instead of the first one. `start_row` skips that many data rows, counting from the first data row. `limit` stops after that many rows reach your callback. `skip_empty_rows` drops rows where every cell is empty (empty text counts as empty). The same options work for CSV imports through `import_csv_in_chunks_with_options`, except `sheet` is ignored because a CSV file has one sheet.

### Importing every sheet

You import all sheets of an XLSX file, one chunk per sheet at a time:

```rust
use rupirate::excel::{Excel, ExcelError};

fn import_every_sheet(bytes: &[u8]) -> Result<usize, ExcelError> {
    Excel::default().import_xlsx_all_sheets_in_chunks(bytes, None, |name, rows| {
        println!("sheet {name}: {} rows", rows.len());
        Ok(())
    })
}
```

Your callback receives the sheet name with each chunk. The return value is the total data rows across all sheets.

## The Reader and Writer Builders

`SpreadsheetReader` and `SpreadsheetWriter` are the fluent builders over the same typed model. The reader adds header options, sheet selection, skip and take, and lazy CSV rows. The writer adds incremental rows, map rows, and multi-sheet output. Both dispatch on the file extension, and both return the same `ExcelError` as the service.

The examples below use the same people as the rest of the guide, in a `users.csv` file with lowercase headers `name`, `age`, and `city`: Ada, 36, London and Grace, 28, New York.

```rust
use rupirate::excel::{ExcelError, SpreadsheetReader, SpreadsheetWriter};

fn users_file() -> Result<(), ExcelError> {
    SpreadsheetWriter::create("users.csv")
        .add_row_map([("name", "Ada"), ("age", "36"), ("city", "London")])
        .add_row_map([("name", "Grace"), ("age", "28"), ("city", "New York")])
        .write()?;

    let rows = SpreadsheetReader::create("users.csv").get_rows()?;
    assert_eq!(rows[0]["name"], "Ada");
    assert_eq!(rows[1]["city"], "New York");
    Ok(())
}
```

You write the people with the writer and read them back with the reader. The first map row sets the header from its keys, in the order you give them. `get_rows` returns one map per data row, keyed by header name.

### Reading files

`SpreadsheetReader::create` takes a path and returns a builder. The format comes from the extension (`.csv`, `.tsv`, `.xlsx`, `.xls`, `.ods`). `SpreadsheetReader::from_bytes(bytes, format)` does the same for bytes already in memory, with a `Format` value. You chain options on it and finish with `read`, `get_rows`, `get_headers`, `sheet_names`, or `rows_lazy`. The reader reads the file when you call one of those methods, not when you create it. A missing file reports `ExcelError::Unreadable` with the path. An unknown extension reports `ExcelError::InvalidFormat`.

```rust
use std::collections::HashMap;

use rupirate::excel::{ExcelError, SpreadsheetReader};

fn read_users() -> Result<Vec<HashMap<String, String>>, ExcelError> {
    SpreadsheetReader::create("users.csv")
        .trim_header_row()
        .headers_to_snake_case()
        .get_rows()
}
```

| Method | What it does |
|---|---|
| `no_header_row()` | Treat the file as headerless. Rows are keyed by column index (`"0"`, `"1"`, and so on). |
| `use_headers([...])` | Use these headers instead of the ones in the file. |
| `header_on_row(n)` | Take the header from zero-based row `n`. Rows above it are ignored. |
| `trim_header_row()` | Trim surrounding whitespace from each header cell. |
| `headers_to_snake_case()` | Convert headers to `snake_case` (`"First Name"` becomes `"first_name"`). |
| `use_delimiter(b)` | Use this byte as the CSV/TSV field delimiter. |
| `use_field_enclosure(b)` | Use this byte as the CSV/TSV quote character. |
| `from_sheet(n)` | Read the sheet at zero-based index `n` (workbooks only). |
| `from_sheet_name(name)` | Read the sheet with this name (workbooks only). |
| `skip(n)` | Skip this many data rows before the first returned row. |
| `take(n)` | Return at most this many data rows. |
| `with_limits(limits)` | Apply read limits. See [Limits for Untrusted Files](#limits-for-untrusted-files). |

`read` returns a typed `Spreadsheet` holding the selected sheet, with the header options, `skip`, and `take` applied: the resolved header row becomes row 0 with `has_headers` true, followed by the data rows. `get_rows` returns the same data as maps of strings. `get_headers` returns the resolved headers, or `None` when the file has no header row and you set no custom headers. Custom headers win over the headers in the file. When a header name repeats, the last column with that name wins in the row maps. Note that `Row::by_heading` is first-wins.

`header_on_row` counts from zero, so `header_on_row(2)` takes the third row as the header. It has no effect with `no_header_row`. When the file ends before the header row, `get_rows` returns an empty vector.

Cell values stringify the typed way in `get_rows` and `rows_lazy`: numbers without a trailing `.0` when whole, booleans as `true`/`false`, dates as their Excel serial (a cell holding 2026-01-15 reads back as `"46037"`), formulas as the formula text (ODS) or the cached value (XLSX), and empty cells as `""`. A leading UTF-8 byte order mark in CSV/TSV input is stripped.

### Streaming CSV rows

```rust
use rupirate::excel::{ExcelError, SpreadsheetReader};

fn stream_users() -> Result<(), ExcelError> {
    let mut rows = SpreadsheetReader::create("users.csv").rows_lazy()?;
    if let Some(headers) = rows.headers() {
        println!("headers: {}", headers.join(", "));
    }
    for row in rows.by_ref() {
        let row = row?;
        println!("{} is {}", row["name"], row["age"]);
    }
    Ok(())
}
```

`rows_lazy` streams a CSV or TSV file one row at a time, as maps, without loading the whole file. The header row is read when you create the iterator, and `rows.headers()` exposes it. Data rows are read as you iterate. You can stop early and the rest of the file is never read.

`skip`, `take`, custom headers, delimiters, and read limits all work with the lazy iterator. The iterator yields `ExcelError` when a record fails to parse or a read limit is hit.

**Warning:** `rows_lazy` streams CSV and TSV files only. Workbooks load the selected sheet, so `rows_lazy` returns an `InvalidFormat` error for XLSX, XLS, and ODS files. Use `get_rows` for those.

Blank lines in a CSV file are skipped by the CSV parser and never appear as rows. There is no option to keep them.

### Picking a sheet

```rust
use std::collections::HashMap;

use rupirate::excel::{ExcelError, SpreadsheetReader, SpreadsheetWriter};

fn users_and_cities() -> Result<Vec<HashMap<String, String>>, ExcelError> {
    SpreadsheetWriter::create("users.xlsx")
        .add_row(["name", "age"])
        .add_row(["Ada", "36"])
        .add_new_sheet("Cities")
        .add_row(["city"])
        .add_row(["London"])
        .write()?;

    let names = SpreadsheetReader::create("users.xlsx").sheet_names()?;
    assert_eq!(names, vec!["Sheet1".to_string(), "Cities".to_string()]);

    SpreadsheetReader::create("users.xlsx")
        .from_sheet_name("Cities")
        .get_rows()
}
```

`sheet_names` lists the sheets in workbook order. CSV and TSV files always report `["Sheet1"]`. You pick a sheet with `from_sheet` by zero-based index or `from_sheet_name` by name. A missing sheet returns a `NoSuchSheet` error.

### Writing files

`SpreadsheetWriter::create` takes a path and returns a builder. The format comes from the extension (`.csv`, `.tsv`, `.xlsx`, `.ods`. XLS is read-only and writing it is an `InvalidFormat` error). You add rows and finish with `write` to save the file or `write_to` to stream it into any writer. `create` writes CSV/TSV files with a UTF-8 byte order mark. `create_without_bom` skips it.

```rust
use rupirate::excel::{ExcelError, SpreadsheetWriter};

fn write_users() -> Result<(), ExcelError> {
    SpreadsheetWriter::create("users.xlsx")
        .set_header_bold(true)
        .add_row(["name", "age", "city"])
        .add_row(["Ada", "36", "London"])
        .add_row(["Grace", "28", "New York"])
        .write()
}
```

Values convert into `Cell` with `Into`: strings become text and are never inferred as numbers or formulas, so `"42"`, `"007"`, and `"=2+2"` all read back as the text you wrote, in every format. Pass numbers as numbers when you want number cells, and mix types in one row with explicit cells:

```rust
use rupirate::excel::{Cell, ExcelError, SpreadsheetWriter};

fn write_typed_users() -> Result<(), ExcelError> {
    SpreadsheetWriter::create_without_bom("users.csv")
        .add_row([Cell::Text("name".into()), Cell::Text("age".into())])
        .add_row([Cell::Text("Ada".into()), Cell::Number(36.0)])
        .write()
}
```

| Method | What it does |
|---|---|
| `add_row([...])` | Add one row of values to the current sheet. |
| `add_row_map([("name", "Ada")])` | Add one row as ordered pairs. The first row sets the header from its keys. |
| `add_rows([...])` | Add several rows of values. |
| `add_header([...])` | Set the header row of the current sheet explicitly. |
| `no_header_row()` | Write no header row. Stops `add_row_map` from creating one. |
| `use_delimiter(b)` | Use this byte as the CSV/TSV field delimiter. |
| `use_field_enclosure(b)` | Use this byte as the CSV/TSV quote character. |
| `set_header_bold(true)` | Render the header row bold in XLSX files. CSV, TSV, and ODS ignore it. |
| `add_new_sheet(name)` | Add a new sheet and make it current. |
| `name_current_sheet(name)` | Rename the current sheet. |
| `get_path()` | The path this writer writes to. |

`add_row_map` sets the header from the first row's keys, in the order you give them. Pass the pairs as an array or a vector so the order is stable. A `HashMap` iterates in an arbitrary order. Later map rows are ordered by that header, values for missing keys are empty cells, and keys past the header are dropped. An explicit `add_header` wins over the keys from map rows.

Sheet names follow Excel's rules on XLSX write: 1 to 31 characters, no `[ ] : * ? / \` characters, not the reserved `History`, no leading or trailing apostrophe, and no duplicates in one workbook (case-insensitively). ODS names must be non-empty, free of `[ ] : * ? / \`, and unique. A bad name returns an `InvalidSheetName` error and no file is created or truncated. The same validate-before-create rule covers CSV options and the XLSX/ODS dimension limits.

### Writing several sheets

```rust
use rupirate::excel::{ExcelError, SpreadsheetWriter};

fn write_two_sheets() -> Result<(), ExcelError> {
    SpreadsheetWriter::create("users.ods")
        .add_row(["name", "age"])
        .add_row(["Ada", "36"])
        .add_new_sheet("Cities")
        .add_row(["city"])
        .add_row(["London"])
        .write()
}
```

`add_new_sheet` adds a sheet and makes it current, so later rows go there. XLSX and ODS files write every sheet. CSV and TSV files write the first sheet only and drop the rest.

### Streaming to a writer

```rust
use rupirate::excel::{ExcelError, SpreadsheetWriter};

fn users_csv_bytes() -> Result<Vec<u8>, ExcelError> {
    SpreadsheetWriter::create("users.csv")
        .add_row(["name", "age"])
        .add_row(["Ada", "36"])
        .write_to(Vec::new())
}
```

`write_to` writes the file into any writer, such as an HTTP response body or a `Vec<u8>`. The format still comes from the path's extension, so keep the filename right even though no file is created. The writer is not closed, and is returned. CSV/TSV rows stream one at a time. XLSX streams through the workbook writer's sink, which is why the sink must be `Send`. ODS is built in memory and written in one go. Rows are accumulated in the builder either way, so this bounds the serialization, not the row storage.

### Working with rows as maps

Rows of strings are a view of the typed sheet, in both directions:

```rust
use rupirate::excel::Sheet;

fn users_as_maps() {
    let sheet = Sheet::from_string_rows(
        "Users",
        vec![
            vec!["name".to_string(), "age".to_string(), "city".to_string()],
            vec!["Ada".to_string(), "36".to_string(), "London".to_string()],
            vec!["Grace".to_string(), "28".to_string(), "New York".to_string()],
        ],
        true,
    );

    let maps = sheet.rows_as_maps();
    assert_eq!(maps[0]["name"], "Ada");
    assert_eq!(maps[1]["city"], "New York");

    let strings = sheet.string_rows();
    assert_eq!(strings[1][0], "Ada");
}
```

`Sheet::from_string_rows(name, rows, has_headers)` builds a sheet from string rows. Every value is a text cell, never inferred as a number. `string_rows` reads the whole sheet back as strings, headings included. `rows_as_maps` returns the data rows as maps from heading to cell value. Rows shorter than the heading row get empty strings for the missing cells, and cells past the last heading are dropped. When a heading repeats, the last column with that name wins. A sheet without headings keys every row by column index instead. `Spreadsheet::from_string_rows` builds a one-sheet spreadsheet the same way.

## Formulas and Dates

You write a formula cell with `Cell::Formula`:

```rust
use rupirate::excel::{Cell, Excel, ExcelError, Spreadsheet};

fn ages_with_total() -> Result<Vec<u8>, ExcelError> {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Ada", "Grace", "Total"],
        [vec![
            Cell::Number(36.0),
            Cell::Number(28.0),
            Cell::Formula("=SUM(A2:B2)".into()),
        ]],
    );
    Excel::default().write_xlsx(&sheet)
}
```

The formula is written as a live formula in XLSX and ODS, verbatim, with no syntax translation between Excel form (`=SUM(A2:B2)`) and ODF form (`of:=SUM([.A2:.B2])`) and no cached value in ODS. This crate never evaluates formulas: XLSX readers return the file's cached value for a formula cell, ODS readers return the formula text. Build the formula string yourself, in the syntax of the format you are writing, and never put untrusted input in one. Nothing in a formula is sanitized.

Dates stay as Excel serial numbers in `Cell::DateTime`, so nothing is lost. You convert a serial to a calendar date with `as_date_parts`:

```rust
use rupirate::excel::Cell;

fn joined_date() {
    let parts = Cell::DateTime(44927.0).as_date_parts();
    assert_eq!(parts, Some((2023, 1, 1, 0, 0, 0)));
}
```

You get `(year, month, day, hour, minute, second)`. Serial 0 is 1899-12-31, and serial 44927 is 2023-01-01. Serial 60 converts to 1900-02-28: Excel wrongly treats 1900 as a leap year, so its serial 60 means the nonexistent 1900-02-29, and this conversion follows the real calendar instead. Out-of-range serials return `None`. The free function `excel_serial_to_date_parts` converts a plain serial number the same way, and `date_parts_to_excel_serial` converts a calendar date back to a serial (1900-02-28 becomes serial 59; the fake leap day is never produced).

## Styling and Document Properties

You set column widths, a bold header, and frozen panes on a sheet:

```rust
use rupirate::excel::{Cell, Excel, ExcelError, Spreadsheet};

fn styled_users() -> Result<Vec<u8>, ExcelError> {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age", "City"],
        [vec![
            Cell::Text("Ada".into()),
            Cell::Number(36.0),
            Cell::Text("London".into()),
        ]],
    )
    .first_sheet()
    .unwrap()
    .clone()
    .set_column_width(0, 20.0)
    .set_bold_header(true)
    .freeze_header_row();

    let spreadsheet = Spreadsheet::new().add_sheet(sheet);
    Excel::default().write_xlsx(&spreadsheet)
}
```

These apply to XLSX export only and are ignored for ODS and CSV. `set_column_width` takes the column index and a width in characters. `freeze_header_row` freezes the header row. `freeze_panes(row, column)` freezes at any cell.

You set document properties on the spreadsheet:

```rust
use rupirate::excel::{DocumentProperties, Spreadsheet};

fn users_with_properties(sheet: Spreadsheet) -> Spreadsheet {
    sheet.set_properties(
        DocumentProperties::new()
            .title("User export")
            .author("Ada")
            .company("Rupirate"),
    )
}
```

The properties land in the XLSX file's core properties: title, subject, author, company, category, keywords, and comment, each with its own builder method. They have no effect on ODS or CSV.

## CSV Safety

Text cells are escaped against formula injection when you write CSV or TSV. When a value starts with `=`, `+`, `-`, `@`, `|`, or `%`, even after leading spaces, tabs, or carriage returns, the writer prefixes it with a single quote, so spreadsheet apps treat it as text instead of executing it as a formula. This covers the classic vectors, including `@SUM(1+1)` and values with leading whitespace.

Plain numbers are exempt: `-42` and `+42` are numbers, not formulas, and pass through unchanged, while `-2+3` is escaped. Numeric, boolean, and date cells pass through untouched because they can never be formulas. The free function `escape_csv_formula` is the same escaping, for CSV you build by hand:

```rust
use rupirate::excel::escape_csv_formula;

fn escaping() {
    assert_eq!(escape_csv_formula("=2+5"), "'=2+5");
    assert_eq!(escape_csv_formula("-42"), "-42");
}
```

Formula cells are escaped the same way in CSV. A formula belongs in XLSX or ODS, where it is written as a formula. In CSV it would execute on open, so it is neutralized here.

A text cell that looks like a formula stays a plain string when you write XLSX or ODS. Text is always written as a string cell, never as a formula or a number, so `=2+5` and `42` in `Text` cells cannot become a live formula or a number.

A leading UTF-8 byte order mark in CSV and TSV input is stripped before parsing. You can write one with `csv_use_bom` (see [Configuration](#configuration)) for Excel versions that need the mark to open UTF-8 CSV files correctly. The writer builder writes one by default with `create`, and skips it with `create_without_bom`.

**Warning:** CSV injection escaping covers the first character of each value. If you build CSV text by hand instead of using `write_csv`, you get no escaping. Always export through the crate.

## Limits for Untrusted Files

Spreadsheet files come from untrusted sources, so you bound what a read can do. On the service, set the limits in the environment (with the `laravel` feature) or on `ExcelConfig`:

```bash
EXCEL_MAX_FILE_BYTES=10485760
EXCEL_MAX_ROWS=100000
EXCEL_MAX_COLUMNS=256
EXCEL_MAX_CELLS=1000000
```

On the reader builder and the model reads, pass a `ReadLimits` value, which also carries the uncompressed-size and sheet-count limits:

```rust
use std::collections::HashMap;

use rupirate::excel::{ExcelError, ReadLimits, SpreadsheetReader};

fn read_upload() -> Result<Vec<HashMap<String, String>>, ExcelError> {
    let limits = ReadLimits::new()
        .max_file_bytes(10_000_000)
        .max_rows(100_000)
        .max_uncompressed_bytes(50_000_000)
        .max_columns(256)
        .max_cells(1_000_000)
        .max_sheets(64);

    SpreadsheetReader::create("upload.xlsx")
        .with_limits(limits)
        .get_rows()
}
```

`0` in any field means no limit. Set all of them for untrusted files, because a row limit alone cannot stop one very wide row or a many-sheet expansion.

| Limit | What it checks |
|---|---|
| `max_file_bytes` | Refuse input larger than this many bytes, before parsing. `ExcelError::FileTooLarge`. |
| `max_rows` | Refuse sheets with more rows than this. The header row counts. `ExcelError::TooManyRows`. |
| `max_columns` | Refuse sheets with more columns than this in any row. `ExcelError::TooManyColumns`. |
| `max_cells` | Refuse workbooks with more cells than this in total, across all sheets. `ExcelError::TooManyCells`. |
| `max_uncompressed_bytes` | Refuse XLSX and ODS files whose zip entries expand past this many bytes in total. `ExcelError::UncompressedTooLarge`. |
| `max_sheets` | Refuse workbooks with more sheets than this. |

The limits apply to the whole workbook, not just the selected sheet, and to `sheet_names` and the lazy iterator too. The service config sets the file-size, row, column, and cell limits from the environment. The uncompressed-size and sheet limits are set through `ReadLimits` on the reader builder or the model reads. The same limits apply to chunked CSV imports, including the file-size limit.

`max_file_bytes` is checked from the file size before opening it. `max_uncompressed_bytes` is checked from the zip headers before parsing starts, which stops a zip bomb before the parser decompresses it. `max_rows`, `max_columns`, and `max_cells` are checked while CSV records are read (including the lazy iterator), from a workbook sheet's declared dimensions before its cells are cloned, and inside the ODS parser as repeated rows and columns expand.

**Warning:** The uncompressed size comes from the zip headers, so a forged header can understate it. Set `max_rows`, `max_columns`, and `max_cells` too. XLS files are not zip-based, so the uncompressed limit does not apply to them.

ODS reads additionally enforce hard format ceilings whether or not you set limits: a 32 MiB decompressed `content.xml` (read through a capped reader, never fully decompressed past the cap), 1,048,576 rows, 16,384 columns, 4,194,304 cells per sheet, 1,024 sheets, and 8,388,608 workbook cells. Your limits can only tighten these, never raise them.

The reader itself never writes to disk, so a zip entry named `../evil.txt` cannot escape anywhere: entries are parsed in memory, by name. XML entities in XLSX files are never expanded, so a `DOCTYPE` entity definition fails the read instead of expanding. Non-UTF-8 CSV input is an error, not mojibake.

## ODS in Detail

ODS is read and written by the codec in `src/ods.rs`. The writer produces a minimal valid ODS document: the `mimetype` entry first and stored, then `content.xml` and the manifest. It opens in LibreOffice Calc. There is no styling, merged-cell, column-width, or freeze-pane support in ODS output. Those sheet settings are XLSX-only and are ignored here. Repeated rows and columns expand on read, as LibreOffice writes them, under the ceilings above. Significant whitespace (leading, trailing, and repeated spaces, tabs, line breaks, multiple paragraphs) round-trips through the `text:s`, `text:tab`, and `text:line-break` encoding. Characters that cannot appear in XML 1.0 are replaced with U+FFFD on write.

Typed cells map as follows:

| Cell | ODS write | ODS read |
|---|---|---|
| `Text` | String cell, always (never float-inferred) | `Text` |
| `Number` | Float cell (non-finite numbers write as text) | `Number` (percentage and currency cells too) |
| `Bool` | Boolean cell | `Bool` |
| `Empty` | Empty cell | `Empty` |
| `DateTime(serial)` | ISO date, or datetime when the serial has a time part | `DateTime` serial (time-only and duration cells read as `Text`) |
| `Formula` | `table:formula` verbatim, no cached value | `Formula` text. The cached value is dropped. |

Formulas are never translated between Excel syntax (`=SUM(A1:A3)`) and ODF syntax (`of:=SUM([.A1:.A3])`). Write the syntax of the format you are writing. Nothing in a formula is sanitized, so never put untrusted input in one.

## Configuration

The environment variables apply with the `laravel` feature. Without it, set the same fields on a plain `ExcelConfig` struct. The config section lives in `src/config.rs`:

| Env var | Field | Default | Description |
|---|---|---|---|
| `EXCEL_CHUNK_SIZE` | `chunk_size` | `1000` | Rows per chunk in a chunked import. Values below 1 clamp to 1. |
| `EXCEL_CSV_DELIMITER` | `delimiter` | `,` | CSV delimiter. Only its first byte is used, and an invalid byte falls back to a comma. |
| `EXCEL_CSV_HAS_HEADERS` | `has_headers` | `true` | CSV and TSV files have a header row. |
| `EXCEL_XLSX_HAS_HEADERS` | `xlsx_has_headers` | `true` | XLSX, XLS, and ODS sheets have a header row. |
| `EXCEL_MAX_FILE_BYTES` | `max_file_bytes` | `0` | Largest input the service reads. `0` means no limit. |
| `EXCEL_MAX_ROWS` | `max_rows` | `0` | Largest sheet in rows, headings included. `0` means no limit. |
| `EXCEL_MAX_COLUMNS` | `max_columns` | `0` | Largest sheet in columns. `0` means no limit. |
| `EXCEL_MAX_CELLS` | `max_cells` | `0` | Largest workbook in total cells. `0` means no limit. |
| `EXCEL_CSV_USE_BOM` | `csv_use_bom` | `false` | Write a UTF-8 byte order mark at the start of CSV and TSV exports. |

When a file has no header row, set the matching flag to `false` and read columns by index (`row.cell(0)`).

### Building the service in code

`Excel::default()` uses the defaults above. `Excel::new(config)` takes your own `ExcelConfig`, framework-free or not:

```rust
use rupirate::excel::{Excel, ExcelConfig};

fn bounded_excel() -> Excel {
    let mut config = ExcelConfig::default();
    config.chunk_size = 500;
    config.max_file_bytes = 10_485_760;
    config.max_rows = 100_000;
    config.max_columns = 256;
    config.max_cells = 1_000_000;
    Excel::new(config)
}
```

The service reads its settings back through `chunk_size()`, `max_file_bytes()`, `max_rows()`, and `limits()`.

## Errors

All failures come back as `ExcelError` in `src/error.rs`, which is `#[non_exhaustive]`: match the variants you handle and keep a wildcard arm.

| Variant | When it happens |
|---|---|
| `InvalidFormat(message)` | Unknown extension, writing XLS, or bytes that are not the claimed format. |
| `InvalidRow { row, message }` | A row could not be mapped to your type. |
| `FileTooLarge { size, max }` | The input passes `max_file_bytes`. |
| `TooManyRows { rows, max }` | A sheet passes `max_rows`. |
| `TooManyColumns { columns, max }` | A sheet passes `max_columns`. |
| `TooManyCells { cells, max }` | The workbook passes `max_cells`. |
| `UncompressedTooLarge { size, max }` | The zip entries pass `max_uncompressed_bytes`. |
| `NoSuchSheet(name)` | No sheet with that name or index exists. |
| `Unreadable { path, source }` | The file cannot be opened or read. |
| `Unwritable { path, source }` | The file cannot be created or written. |
| `InvalidSheetName(name)` | A sheet name breaks the workbook rules or repeats. |
| `InvalidCsvOptions(message)` | The delimiter/enclosure combination is invalid. |
| `Csv(error)` | The CSV data cannot be parsed. |
| `XlsxRead` / `XlsxOpen` / `XlsxWrite` | The XLSX/XLS reader or writer failed. |
| `Zip(error)` / `Xml(error)` | The ODS archive or its `content.xml` failed. |
| `Io(error)` | A plain I/O error. |

A missing file reports `Unreadable`, not a parse error. A file with the wrong extension reports `InvalidFormat`.

## API Reference

### Excel

`Excel` lives in `src/excel.rs`. Every method returns `Result<T, ExcelError>`.

| Method | What it does |
|---|---|
| `default()` / `new(config)` | Build the service, with default or given configuration. |
| `read_xlsx` / `read_xls` / `read_ods` / `read_csv` / `read_tsv` | Read bytes in one format into a `Spreadsheet`. |
| `read(bytes, extension)` / `read_path(path)` | Read bytes or a file, guessing the format from the extension. |
| `read_xlsx_sheet(bytes, name)` | Read one XLSX sheet by name. |
| `write_xlsx` / `write_ods` / `write_csv` / `write_tsv` | Write a spreadsheet to bytes. CSV and TSV write the first sheet. |
| `save_xlsx` / `save_ods` / `save_csv` / `save_tsv` | Write a spreadsheet to a file. |
| `download_xlsx` / `download_ods` / `download_csv` / `download_tsv` | A download response for a handler. `laravel` feature only. |
| `rows_as(sheet)` / `rows_as_collecting(sheet)` | Map data rows to your `FromExcelRow` type, stopping or collecting failures. |
| `import_xlsx_in_chunks` / `import_csv_in_chunks` | Import in chunks of data rows. CSV streams. |
| `import_xlsx_in_chunks_with_options` / `import_csv_in_chunks_with_options` | The same, shaped by `ImportOptions`. |
| `import_xlsx_all_sheets_in_chunks` | Import every XLSX sheet, with the sheet name per chunk. |
| `chunk_size()` / `max_file_bytes()` / `max_rows()` / `limits()` | Read the configured settings back. |

### The model

| Type | What it is |
|---|---|
| `Spreadsheet` | A workbook: sheets plus document properties. `new`, `add_sheet`, `set_properties`, `from_rows`, `from_string_rows`, `first_sheet`, `sheet`, `sheet_names`, the `from_*_bytes` reads, and the `to_*_bytes` writes. |
| `Sheet` | One sheet: `name`, `rows`, `has_headers`. `new`, `with_rows`, `from_string_rows`, `string_rows`, `rows_as_maps`, `headings`, `data_rows`, `rows`, `data`, `get`, `row_count`, `column_count`, plus `set_column_width`, `set_bold_header`, `freeze_panes`, and `freeze_header_row`. |
| `Row` | One borrowed row with headings attached: `cells`, `headings`, `index`, `cell`, `by_heading`, `string`, `string_by_heading`, `is_empty`. |
| `Cell` | `Empty`, `Text`, `Number`, `Bool`, `DateTime`, or `Formula`, with `as_str`, `as_f64`, `as_i64`, `as_bool`, `is_empty`, `as_date_parts`, and `to_string_value`. |
| `Format` | `Xlsx`, `Xls`, `Ods`, `Csv`, or `Tsv`, with `from_extension`. |
| `ReadLimits` | The read bounds, built with `max_rows`, `max_columns`, `max_cells`, `max_file_bytes`, `max_uncompressed_bytes`, and `max_sheets`. `0` means no limit. |
| `DocumentProperties` | XLSX core properties: `title`, `subject`, `author`, `company`, `category`, `keywords`, `comment`. |
| `FromExcelRow` / `ToExcelRow` / `from_typed_rows` | Typed row mapping, both directions. |
| `ImportOptions` / `ImportFailure` | Chunked import shaping, and one failed row from `rows_as_collecting`. |
| `escape_csv_formula` | The CSV formula-injection escaping, for CSV you build by hand. |
| `excel_serial_to_date_parts` / `date_parts_to_excel_serial` | Date serial conversion. |
| `invalid_row(row, message)` | Build an `ExcelError::InvalidRow` from `from_row`. |

### Builders

| Type | What it is |
|---|---|
| `SpreadsheetReader` | The fluent reader: `create`, `from_bytes`, header options, sheet selection, `skip`, `take`, `with_limits`, then `read`, `get_rows`, `get_headers`, `sheet_names`, or `rows_lazy`. |
| `CsvRows` | The lazy CSV/TSV row iterator from `rows_lazy`, with `headers()`. |
| `SpreadsheetWriter` | The fluent writer: `create`, `create_without_bom`, `add_row`, `add_row_map`, `add_rows`, `add_header`, `no_header_row`, delimiter and enclosure, `set_header_bold`, `add_new_sheet`, `name_current_sheet`, `get_path`, then `write` or `write_to`. |
| `ExcelConfig` / `ExcelServiceProvider` | Configuration, and the Laravel Rust provider (`laravel` feature). |
| `ExcelError` | The typed error. See [Errors](#errors). |

## Limitations

- XLS is read-only. There is no XLS writer, and no HTML, Gnumeric, or SLK reader.
- XLSX files are fully parsed before chunking starts. Set `max_file_bytes`, `max_rows`, `max_columns`, and `max_cells` for untrusted files, and `max_uncompressed_bytes` on the reader builder.
- There is no queued export or import, and no import or export events. The chunk callback is the hook for progress and batching.
- There are no charts, drawings, or automatic column sizing. Column widths are set by hand.
- There is no rule-engine validator. Validate rows in `FromExcelRow` and collect failures with `rows_as_collecting`.
- Formula cells are never evaluated and never translated between Excel and ODF syntax. XLSX reads return a formula's cached value. ODS reads return the formula text with the cached value dropped. ODS writes carry no cached value.
- `Cell::DateTime` keeps the raw Excel serial. Convert it with `as_date_parts`, `excel_serial_to_date_parts`, and `date_parts_to_excel_serial`. ODS time-only and duration cells read as text. There is no duration variant.
- Column widths, bold headers, freeze panes, and document properties apply to XLSX export only and are ignored for ODS and CSV. ODS output is plain tables: no styling, merged cells, charts, or images.
- CSV and TSV files have one sheet, always named `Sheet1`, blank lines are skipped, and multi-sheet CSV/TSV writes keep the first sheet only. The writer builder accumulates rows in memory. `write_to` streams the serialization, not the row storage.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/LICENSE).
