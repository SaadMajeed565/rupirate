# rupirate-excel

Spreadsheet import/export for Laravel Rust: read and write XLSX, XLS, ODS, CSV, and TSV, import in chunks, and map rows to your own types.

This crate brings the [maatwebsite/excel](https://github.com/Maatwebsite/Laravel-Excel) idea to Laravel Rust: the same import and export shape, in Rust, with no PHP. It is not affiliated with Maatwebsite or Laravel Excel.

## Features

- Read XLSX, XLS, ODS, CSV, and TSV; write XLSX, CSV, and TSV
- Chunked imports that stream CSV and bound memory on XLSX
- Typed row mapping with `FromExcelRow` and `ToExcelRow`
- Import options: pick a sheet, skip rows, cap rows, skip empty rows
- Formula cells, date serial conversion, column widths, bold headers, freeze panes, and document properties
- CSV formula-injection escaping, plus file-size and row-count limits for untrusted files
- Download responses and save-to-disk exports

## Install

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

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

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

## Config

| Setting | Env | Default |
|---|---|---|
| `chunk_size` | `EXCEL_CHUNK_SIZE` | `1000` |
| `delimiter` | `EXCEL_CSV_DELIMITER` | `,` |
| `has_headers` | `EXCEL_CSV_HAS_HEADERS` | `true` |
| `xlsx_has_headers` | `EXCEL_XLSX_HAS_HEADERS` | `true` |
| `max_file_bytes` | `EXCEL_MAX_FILE_BYTES` | `0` (no limit) |
| `max_rows` | `EXCEL_MAX_ROWS` | `0` (no limit) |
| `csv_use_bom` | `EXCEL_CSV_USE_BOM` | `false` |

When a file has no header row, set the matching flag to `false` and read columns by index (`row.cell(0)`).

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/DOCUMENTATION.md) for the full guide: every format, the import options, formulas and dates, styling, CSV safety, and the limits for untrusted files.

## Limitations

- ODS and XLS are read-only in this crate. There is no ODS or XLS writer here.
- XLSX files are fully parsed before chunking starts, so set `max_file_bytes` and `max_rows` when you read files from untrusted sources.
- No queued exports or imports, charts, drawings, or rule-engine validation. Validate rows in `FromExcelRow` and collect failures with `rows_as_collecting`.
- Formula cells are written as live formulas in XLSX only. In CSV they are escaped as text.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/LICENSE).
