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
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to read and write spreadsheets in a Laravel Rust app. You build a `Spreadsheet` from rows, write it as XLSX, CSV, or TSV, and read files back into the same model. You map rows to your own types with two traits, and you import large files in chunks so memory stays bounded.

The moving parts are small:

- `Spreadsheet`, `Sheet`, `Row`, and `Cell` (in `src/spreadsheet.rs`) hold the data. A `Cell` is `Empty`, `Text`, `Number`, `Bool`, `DateTime`, or `Formula`.
- `Excel` (in `src/excel.rs`) is the service you resolve from the container. It reads, writes, downloads, and imports.
- `FromExcelRow` and `ToExcelRow` (in `src/excel.rs`) map between rows and your types.
- `ExcelConfig` (in `src/config.rs`) holds the chunk size, the CSV delimiter, the header flags, and the safety limits.
- `ExcelServiceProvider` (in `src/provider.rs`) registers the service.

The running example in this guide is a users spreadsheet with two columns, `Name` and `Age`, and two rows, Taylor (30) and Abigail (25). Every example builds on it.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["excel"] }
```

```bash
# Or with cargo:
cargo add rupirate --features excel
```

Examples use the facade paths (`rupirate::excel::`). If you installed the crate directly, use `rupirate_excel::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-excel = "0.2.1"
```

Or, from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-excel = { path = "../rupirate-excel" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::excel::ExcelServiceProvider);
})
```

Then resolve `Excel` from the container in a handler. No database and no migration are needed.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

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

`read_xlsx`, `read_xls`, and `read_ods` read every sheet in the file. `read_csv` and `read_tsv` read one sheet named `Sheet1`. Each reader applies the configured header flag and row limit. A file that is not the format it claims to be returns an error.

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

`read` accepts `xlsx`, `xls`, `ods`, `csv`, and `tsv`, with or without a leading dot, in any case. Anything else returns `ExcelError::InvalidFormat`.

## Writing spreadsheets

`Excel` writes XLSX, CSV, and TSV (in `src/excel.rs`):

```rust
let bytes = excel.write_xlsx(&sheet)?;
let csv = excel.write_csv(&sheet)?;
let tsv = excel.write_tsv(&sheet)?;
```

`write_xlsx` writes every sheet in the spreadsheet. `write_csv` and `write_tsv` write the first sheet only. A spreadsheet with no sheets returns an error, and a sheet name over 31 characters fails the XLSX write. Date cells are written as their Excel serial number.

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
excel.save_csv(&sheet, "exports/users.csv")?;
excel.save_tsv(&sheet, "exports/users.tsv")?;
```

Each method creates or truncates the file. The parent directory must already exist.

### Download responses

You return a spreadsheet from a handler with a download response:

```rust
let download = excel.download_xlsx(&sheet, "users.xlsx")?;
let download = excel.download_csv(&sheet, "users.csv")?;
let download = excel.download_tsv(&sheet, "users.tsv")?;
```

The XLSX response uses `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`, CSV uses `text/csv`, and TSV uses `text/tab-separated-values`.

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

let sheet = rupirate::excel::excel::from_typed_rows("Users", &users);
```

`from_typed_rows` builds the sheet with the headings from the type. `Cell` also converts from `String`, `&str`, `f64`, `i64`, and `bool` with `From`.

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

The formula is written as a live formula in XLSX. Readers return the file's cached value for a formula cell, not the formula text, because this crate never evaluates formulas. Build the formula string yourself, and never put untrusted input in one.

Dates stay as Excel serial numbers in `Cell::DateTime`, so nothing is lost. You convert a serial to a calendar date with `as_date_parts`:

```rust
let parts = Cell::DateTime(44927.0).as_date_parts();
assert_eq!(parts, Some((2023, 1, 1, 0, 0, 0)));
```

You get `(year, month, day, hour, minute, second)`. Serial 0 is 1899-12-31, and serial 44927 is 2023-01-01. Serial 60 converts to 1900-02-28: Excel wrongly treats 1900 as a leap year, so its serial 60 means the nonexistent 1900-02-29, and this conversion follows the real calendar instead. Out-of-range serials return `None`. The free function `excel_serial_to_date_parts` converts a plain serial number the same way.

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

These apply to XLSX export only and are ignored for CSV. `set_column_width` takes the column index and a width in characters. `freeze_header_row` freezes the header row; `freeze_panes(row, column)` freezes at any cell.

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

The properties land in the XLSX file's core properties (title, subject, author, company, category, keywords, comment). They have no effect on CSV.

## CSV safety

Text cells are escaped against formula injection when you write CSV or TSV (in `src/spreadsheet.rs`). When a value starts with `=`, `+`, `-`, `@`, `|`, or `%`, even after leading whitespace, the writer prefixes it with a single quote, so a spreadsheet app treats it as text instead of executing it as a formula. Numeric, boolean, and date cells pass through untouched because they can never be formulas.

Formula cells are escaped the same way in CSV. A formula belongs in XLSX, where it is written as a formula. In CSV it would execute on open, so it is neutralized here.

A text cell that looks like a formula stays a plain string when you write XLSX. The writer uses `write_string` for text, never `write_formula`, so `=2+5` in a `Text` cell cannot become a live formula.

You can read a leading UTF-8 byte order mark in CSV and TSV input: it is stripped before parsing. You can write one with `csv_use_bom` (see [Configuration](#configuration)) for Excel versions that need the mark to open UTF-8 CSV files correctly.

> [!WARNING]
> CSV injection escaping covers the first character of each value. If you build CSV text by hand instead of using `write_csv`, you get no escaping. Always export through the crate.

## Limits for untrusted files

Spreadsheet files come from untrusted sources, so you bound what a read can do (in `src/config.rs` and `src/excel.rs`):

```rust
// In the environment, or in src/config/:
EXCEL_MAX_FILE_BYTES=10485760
EXCEL_MAX_ROWS=100000
```

`max_file_bytes` refuses an input larger than the limit before it is parsed, with `ExcelError::FileTooLarge`. `max_rows` refuses any sheet with more rows than the limit, with `ExcelError::TooManyRows`. Both default to `0`, which means no limit. Set them when you read files your users upload.

The limits matter because a small zip can expand to a huge sheet. XLSX files are fully parsed before chunking, so the row limit is the bound that stops a zip bomb from handing you millions of rows. CSV imports stream, and the row limit still applies as records arrive.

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
| `csv_use_bom` | `EXCEL_CSV_USE_BOM` | `false` |

`chunk_size` is the rows per chunk in a chunked import. `delimiter` is the CSV delimiter, and only its first byte is used. `has_headers` says CSV files have a header row; `xlsx_has_headers` says XLSX sheets have one. When a file has no header row, set the matching flag to `false` and read columns by index. `csv_use_bom` writes a UTF-8 byte order mark at the start of CSV and TSV exports.

## Limitations

- ODS and XLS are read-only. There is no ODS or XLS writer in this crate, and no HTML, Gnumeric, or SLK reader.
- XLSX files are fully parsed before chunking starts. Set `max_file_bytes` and `max_rows` for untrusted files.
- There is no queued export or import, and no import or export events. The chunk callback is the hook for progress and batching.
- There are no charts, drawings, or automatic column sizing. Column widths are set by hand.
- There is no rule-engine validator. Validate rows in `FromExcelRow` and collect failures with `rows_as_collecting`.
- Formula cells are read back as their cached values, never as formula text. The heading row is always row 1; there is no custom heading-row index.
- `Cell::DateTime` keeps the raw Excel serial. Convert it with `as_date_parts` or your date library of choice.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/LICENSE).
