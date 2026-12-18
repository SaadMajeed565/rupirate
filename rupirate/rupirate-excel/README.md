# rupirate-excel

Spreadsheet import/export for Rust: one typed API to read XLSX, XLS, ODS, CSV, and TSV and write XLSX, ODS, CSV, and TSV (XLS is read-only), import in chunks, and map rows to your own types.

This crate brings the [maatwebsite/excel](https://github.com/Maatwebsite/Laravel-Excel) idea to Rust: the same import and export shape, with no PHP. It is not affiliated with Maatwebsite or Laravel Excel. A plain install is framework-free; the Laravel Rust provider and download responses are behind the opt-in `laravel` feature.

Since 0.5.0 there is one package and one vocabulary for spreadsheets in rupirate: the fluent reader/writer builders from the former `simple` module and the ODS codec from the former `rupirate-spreadsheet-ods` crate live here, on the same typed model (`Excel`, `Spreadsheet`, `Sheet`, `Cell`, `ReadLimits`, `ExcelError`). Rows of strings are a view of that model (`Sheet::from_string_rows`, `Sheet::string_rows`, `Sheet::rows_as_maps`), not a second one. See the migration notes below if you used either predecessor.

## Features

- Read XLSX, XLS, ODS, CSV, and TSV; write XLSX, ODS, CSV, and TSV
- Fluent `SpreadsheetReader`: header options (trim, snake_case, custom headers, header on a later row), sheet selection by name or index, skip/take, custom CSV delimiter and enclosure, lazy CSV/TSV row streaming
- Fluent `SpreadsheetWriter`: incremental rows and map rows, multi-sheet XLSX/ODS, BOM control, streaming into any writer sink
- Chunked imports that stream CSV and bound memory on XLSX
- Typed row mapping with `FromExcelRow` and `ToExcelRow`
- Formula cells, date serial conversion, column widths, bold headers, freeze panes, and document properties
- CSV formula-injection escaping (plain numbers exempt), plus file-size, uncompressed-size, row, column, cell, and sheet limits for untrusted files; ODS reads enforce hard hostile-archive ceilings
- Save-to-disk exports, plus download responses with the `laravel` feature

## Install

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
# the typed API, the reader/writer builders, the ODS codec, and
# `Excel::default()`, with no Laravel Rust in your dependency tree.
[dependencies]
rupirate-excel = "0.5"
```

For the Laravel Rust integration — `ExcelServiceProvider`, the
environment-backed `ExcelConfig`, and the `download_xlsx` /
`download_ods` / `download_csv` / `download_tsv` response helpers —
opt in:

```toml
[dependencies]
rupirate-excel = { version = "0.5", features = ["laravel"] }
```

ODS read/write is always on, with no feature gate: its dependencies are already in the tree, so gating it would save nothing. The `laravel` feature is the only feature, and it is never default.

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

## Quick Start

Framework-free, build the service directly:

```rust
use rupirate_excel::{Cell, Excel, Spreadsheet};

let excel = Excel::default();
let sheet = Spreadsheet::from_rows(
    "Users",
    ["Name", "Age"],
    [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
);
let csv = excel.write_csv(&sheet).unwrap();
let ods = excel.write_ods(&sheet).unwrap();
```

Or use the fluent builders, which dispatch on the file extension:

```rust
use rupirate_excel::{SpreadsheetReader, SpreadsheetWriter};

SpreadsheetWriter::create("people.csv")
    .add_row_map([("name", "Ada"), ("age", "36")])
    .add_row_map([("name", "Grace"), ("age", "28")])
    .write()
    .unwrap();

let rows = SpreadsheetReader::create("people.csv").get_rows().unwrap();
assert_eq!(rows[0]["name"], "Ada");
```

The Laravel examples below use the rupirate facade, the recommended way to use this package in a Laravel Rust app.

```rust
use laravel::container::Inject;
use rupirate::excel::{Cell, Excel, Spreadsheet};

pub async fn export_users(excel: Inject<Excel>) -> laravel::Result<laravel::http::Download> {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
    );
    Ok(excel.download_xlsx(&sheet, "users.xlsx")?)
}
```

Import it back in chunks:

```rust
let total = excel.import_xlsx_in_chunks(&bytes, None, |rows| {
    for row in rows {
        let name = row.string_by_heading("Name").unwrap_or("");
        // ... store the row ...
    }
    Ok(())
})?;
```

## Which crate?

This one. `rupirate-excel` is the only spreadsheet package in rupirate since 0.5.0:

- The former `simple` module (and the `rupirate-simple-excel` crate before it) is now `SpreadsheetReader` / `SpreadsheetWriter` / `CsvRows` on the typed model.
- The former `rupirate-spreadsheet-ods` crate is now this crate's ODS codec: ODS read and write are always on. (It was published on crates.io as 0.2.0 in December 2026; earlier docs here wrongly said it was not. It is deprecated in favour of this crate. Do not confuse either with the unrelated `spreadsheet-ods` crate on crates.io, which also reads and writes ODS with styles and round-trip support.)

## Migrating from the `simple` module

Mechanical renames; builder method names are unchanged:

| Before (0.4 `simple`) | After (0.5) |
|---|---|
| `SimpleExcelReader::create(path)` | `SpreadsheetReader::create(path)` |
| `SimpleExcelWriter::create(path)` | `SpreadsheetWriter::create(path)` |
| `SimpleExcel::read(path)` | `SpreadsheetReader::create(path).read()` (typed) or `.get_rows()` (maps) |
| `SimpleExcel::write(path, &sheet)` | `SpreadsheetWriter` builder, or `Excel::save_xlsx` / `save_csv` / `save_ods` |
| `simple::Sheet { rows }` | `Sheet::string_rows()` / `Sheet::from_string_rows(name, rows, has_headers)` |
| `SimpleExcelError` | `ExcelError` (`UnsupportedFormat` → `InvalidFormat`, `SheetNotFound` → `NoSuchSheet`) |
| `simple::ReadLimits` `Option` fields, `with_max_*` | `ReadLimits` `0 = no limit` fields, `max_*` builders |

Behaviour changes: string cells are no longer number-inferred on XLSX/ODS write (`"42"` writes as text; pass `42` or `42.0` for a number), CSV text `"-42"` is no longer formula-escaped, and the writer also writes TSV and ODS.

## Migrating from `rupirate-spreadsheet-ods`

There is no drop-in shim; the vocabulary is the typed model:

| Before (`rupirate-spreadsheet-ods` 0.2) | After (0.5) |
|---|---|
| `Ods::read(path)` | `SpreadsheetReader::create(path).read()` + `Sheet::string_rows()` |
| `Ods::read_workbook(path)` / `read_bytes` | `Excel::read_path(path)` / `Spreadsheet::from_ods_bytes(bytes, has_headers)` |
| `Ods::read_typed*` | the same typed reads; cells are already typed |
| `Ods::write(path, name, &rows)` | `Spreadsheet::from_string_rows(name, rows, true)` + `Excel::save_ods` |
| `Ods::write_bytes` / `write_workbook_bytes` | `Spreadsheet::to_ods_bytes()` |
| `Sheet` / `Workbook` / `TypedSheet` / `TypedWorkbook` | `Sheet` / `Spreadsheet` |
| `Cell::Boolean(b)` / `Cell::Date(iso)` / `Cell::Formula { formula, value }` | `Cell::Bool(b)` / `Cell::DateTime(serial)` / `Cell::Formula(formula)` |
| `OdsError` | `ExcelError` (`Invalid` → `InvalidFormat`, limit errors → `TooManyRows`/`TooManyColumns`/`TooManyCells`/`FileTooLarge`) |
| `ReadLimits` with protective defaults | `ReadLimits` (`0 = no limit`); the ODS ceilings still always apply and cannot be raised |

Behaviour changes: string rows write as text cells (no float inference, so `"1e2"` and `"007"` keep their spelling as text), a formula's cached value is dropped on read, dates arrive as `DateTime` serials, and time-only/duration cells arrive as text.

## Config

The environment variables below apply with the `laravel` feature.
Without it, `ExcelConfig` is a plain struct and
`ExcelConfig::default()` gives the same defaults.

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

When a file has no header row, set the matching flag to `false` and read columns by index (`row.cell(0)`).

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/DOCUMENTATION.md) for the full guide: every format, the reader/writer builders, the import options, formulas and dates, styling, CSV safety, and the limits for untrusted files.

## Limitations

- XLS is read-only. There is no XLS writer; write XLSX or ODS instead.
- XLSX files are fully parsed before chunking starts, so set `max_file_bytes`, `max_rows`, `max_columns`, and `max_cells` when you read files from untrusted sources.
- No queued exports or imports, charts, drawings, or rule-engine validation. Validate rows in `FromExcelRow` and collect failures with `rows_as_collecting`.
- Formula cells are written as live formulas in XLSX and ODS only, verbatim, with no syntax translation between Excel and ODF forms and no cached value in ODS. In CSV they are escaped as text. XLSX reads return a formula's cached value; ODS reads return the formula text.
- Column widths, bold headers, freeze panes, and document properties apply to XLSX export only and are ignored for ODS and CSV.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/LICENSE).
