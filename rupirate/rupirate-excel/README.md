# rupirate-excel

[![crates.io](https://img.shields.io/crates/v/rupirate-excel.svg)](https://crates.io/crates/rupirate-excel)
[![downloads](https://img.shields.io/crates/d/rupirate-excel.svg)](https://crates.io/crates/rupirate-excel)
[![license](https://img.shields.io/crates/l/rupirate-excel.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/LICENSE)
[![docs.rs](https://docs.rs/rupirate-excel/badge.svg)](https://docs.rs/rupirate-excel)

Spreadsheet import and export for Rust, with one typed API. You read XLSX, XLS, ODS, CSV, and TSV and write XLSX, ODS, CSV, and TSV (XLS is read-only), import large files in chunks, and map rows to your own types. A plain install is framework-free. The Laravel Rust provider, environment-backed config, and download responses sit behind the opt-in `laravel` feature.

One vocabulary covers the whole package: `Excel`, `Spreadsheet`, `Sheet`, `Cell`, `ReadLimits`, and `ExcelError`, plus the fluent `SpreadsheetReader` and `SpreadsheetWriter` builders over the same model. Rows of strings are a view of that model (`Sheet::from_string_rows`, `Sheet::string_rows`, `Sheet::rows_as_maps`), not a second one.

## Features

- Read XLSX, XLS, ODS, CSV, and TSV. Write XLSX, ODS, CSV, and TSV.
- Fluent `SpreadsheetReader`: header options (trim, snake_case, custom headers, header on a later row), sheet selection by name or index, skip/take, custom CSV delimiter and enclosure, lazy CSV/TSV row streaming.
- Fluent `SpreadsheetWriter`: incremental rows and map rows, multi-sheet XLSX/ODS, BOM control, streaming into any writer sink.
- Chunked imports that stream CSV and bound what your callback holds on XLSX.
- Typed row mapping with `FromExcelRow` and `ToExcelRow`.
- Formula cells, date serial conversion, column widths, bold headers, freeze panes, and document properties.
- CSV formula-injection escaping (plain numbers exempt), plus file-size, uncompressed-size, row, column, cell, and sheet limits for untrusted files. ODS reads enforce hard hostile-archive ceilings.
- Save-to-disk exports, plus download responses with the `laravel` feature.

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

Or install the crate directly. A plain install is framework-free: the typed API, the reader and writer builders, the ODS codec, and `Excel::default()`, with no Laravel Rust in your dependency tree.

```toml
[dependencies]
rupirate-excel = "0.5.1"
```

For the Laravel Rust integration on a direct install, opt in. ODS read and write are always on, with no feature gate. The `laravel` feature is the only feature, and it is never default.

```toml
[dependencies]
rupirate-excel = { version = "0.5.1", features = ["laravel"] }
```

Examples use the facade paths (`rupirate::excel::...`). If you installed the crate directly, use `rupirate_excel::...` instead.

With the `laravel` feature (or the facade), register the provider in your application:

```rust
use laravel::Application;
use rupirate::excel::ExcelServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(ExcelServiceProvider);
});
```

There are no migrations. Without the feature, build the service directly with `Excel::default()` or `Excel::new(config)`.

## Quick Start

Build a users spreadsheet, write it as CSV and ODS, and read the ODS back:

```rust
use rupirate::excel::{Cell, Excel, ExcelError, Spreadsheet};

fn users_export() -> Result<(), ExcelError> {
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

    let csv = excel.write_csv(&sheet)?;
    assert_eq!(
        String::from_utf8(csv).unwrap(),
        "Name,Age,City\nAda,36,London\nGrace,28,New York\n"
    );

    let ods = excel.write_ods(&sheet)?;
    assert_eq!(excel.read_ods(&ods)?.first_sheet().unwrap().name, "Users");
    Ok(())
}
```

The fluent builders dispatch on the file extension. This writes the same users to a CSV file and reads them back as maps:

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

In a Laravel Rust handler, resolve the service and return a download:

```rust
use laravel::container::Inject;
use rupirate::excel::{Cell, Excel, Spreadsheet};

pub async fn export_users(
    excel: Inject<Excel>,
) -> laravel::Result<laravel::http::Download> {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [vec![Cell::Text("Ada".into()), Cell::Number(36.0)]],
    );
    Ok(excel.download_xlsx(&sheet, "users.xlsx")?)
}
```

## Configuration

The environment variables apply with the `laravel` feature. Without it, `ExcelConfig` is a plain struct and `ExcelConfig::default()` gives the same defaults.

| Env var | Default | Description |
|---|---|---|
| `EXCEL_CHUNK_SIZE` | `1000` | Rows per chunk in a chunked import. |
| `EXCEL_CSV_DELIMITER` | `,` | CSV delimiter. Only its first byte is used. |
| `EXCEL_CSV_HAS_HEADERS` | `true` | CSV and TSV files have a header row. |
| `EXCEL_XLSX_HAS_HEADERS` | `true` | XLSX, XLS, and ODS sheets have a header row. |
| `EXCEL_MAX_FILE_BYTES` | `0` | Largest input the service reads. `0` means no limit. |
| `EXCEL_MAX_ROWS` | `0` | Largest sheet in rows, headings included. `0` means no limit. |
| `EXCEL_MAX_COLUMNS` | `0` | Largest sheet in columns. `0` means no limit. |
| `EXCEL_MAX_CELLS` | `0` | Largest workbook in total cells. `0` means no limit. |
| `EXCEL_CSV_USE_BOM` | `false` | Write a UTF-8 byte order mark at the start of CSV and TSV exports. |

When a file has no header row, set the matching flag to `false` and read columns by index (`row.cell(0)`).

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/DOCUMENTATION.md) for the full guide: every format, the reader and writer builders, chunked imports, formulas and dates, styling, CSV safety, ODS detail, and the limits for untrusted files.

## Limitations

- XLS is read-only. There is no XLS writer. Write XLSX or ODS instead.
- XLSX files are fully parsed before chunking starts, so set `max_file_bytes`, `max_rows`, `max_columns`, and `max_cells` when you read files from untrusted sources.
- No queued exports or imports, charts, drawings, or rule-engine validation. Validate rows in `FromExcelRow` and collect failures with `rows_as_collecting`.
- Formula cells are written as live formulas in XLSX and ODS only, verbatim, with no syntax translation between Excel and ODF forms and no cached value in ODS. In CSV they are escaped as text. XLSX reads return a formula's cached value. ODS reads return the formula text.
- Column widths, bold headers, freeze panes, and document properties apply to XLSX export only and are ignored for ODS and CSV.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/LICENSE).
