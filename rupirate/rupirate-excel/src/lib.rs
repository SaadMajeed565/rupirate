//! Excel — spreadsheet import/export, framework-free by default.
//!
//! One crate, one vocabulary: [`Excel`], [`Spreadsheet`], [`Sheet`],
//! [`Cell`], [`Row`], [`ReadLimits`], [`ExcelError`]. It reads XLSX,
//! XLS, ODS, CSV, and TSV and writes XLSX, ODS, CSV, and TSV (XLS is
//! read-only). This is the maatwebsite/excel idea, in Rust, with the
//! fluent reader/writer builders and the ODS codec that used to live
//! in the `simple` module and the `rupirate-spreadsheet-ods` crate
//! folded into the same typed model (0.5.0; see the changelog for the
//! migration table).
//!
//! Three entry points over the one model:
//!
//! * [`Excel`], the service: read/write/save per format, chunked
//!   imports, and typed row mapping with [`FromExcelRow`] and
//!   [`ToExcelRow`].
//! * [`SpreadsheetReader`], the fluent reader: header options
//!   (trim, snake_case, custom headers, header on a later row), sheet
//!   selection by name or index, skip/take, custom CSV delimiter and
//!   enclosure, read limits for untrusted files, and a lazy CSV/TSV
//!   row iterator ([`CsvRows`]).
//! * [`SpreadsheetWriter`], the fluent writer: incremental rows and
//!   map rows, multi-sheet XLSX/ODS, BOM control, and streaming into
//!   any writer sink.
//!
//! Rows of strings are a view of the typed model, not a second one:
//! [`Sheet::from_string_rows`] builds a sheet from string rows and
//! [`Sheet::string_rows`] / [`Sheet::rows_as_maps`] read one back.
//!
//! A plain install pulls in no framework:
//!
//! ```rust
//! use rupirate_excel::{Cell, Excel, Spreadsheet};
//!
//! let excel = Excel::default();
//! let sheet = Spreadsheet::from_rows(
//!     "Users",
//!     ["Name", "Age"],
//!     [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
//! );
//! let csv = excel.write_csv(&sheet).unwrap();
//! assert_eq!(String::from_utf8(csv).unwrap(), "Name,Age\nTaylor,30\n");
//! let ods = excel.write_ods(&sheet).unwrap();
//! assert_eq!(excel.read_ods(&ods).unwrap().first_sheet().unwrap().name, "Users");
//! ```
//!
//! The `laravel` feature adds the Laravel Rust integration: the
//! `ExcelServiceProvider`, environment-backed [`ExcelConfig`], and the
//! `download_xlsx` / `download_ods` / `download_csv` /
//! `download_tsv` response helpers. It is opt-in, never default.
//! With it enabled:
//!
//! ```ignore
//! // src/app.rs
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate_excel::ExcelServiceProvider);
//! })
//! ```
//!
//! ```ignore
//! use laravel::container::Inject;
//! use rupirate_excel::Excel;
//!
//! pub async fn import(excel: Inject<Excel>, bytes: Vec<u8>) -> laravel::Result<usize> {
//!     // Process the file 1,000 rows at a time.
//!     Ok(excel.import_xlsx_in_chunks(&bytes, None, |rows| {
//!         for row in rows {
//!             let name = row.by_heading("Name").and_then(|c| c.as_str());
//!             // ... store the row ...
//!         }
//!         Ok(())
//!     })?)
//! }
//! ```

mod config;
mod error;
mod excel;
mod ods;
#[cfg(feature = "laravel")]
mod provider;
mod reader;
mod spreadsheet;
mod writer;

pub use config::ExcelConfig;
pub use error::{invalid_row, ExcelError};
pub use excel::{from_typed_rows, Excel, FromExcelRow, ImportFailure, ImportOptions, ToExcelRow};
#[cfg(feature = "laravel")]
pub use provider::ExcelServiceProvider;
pub use reader::{CsvRows, SpreadsheetReader};
pub use spreadsheet::{
    date_parts_to_excel_serial, escape_csv_formula, excel_serial_to_date_parts, Cell,
    DocumentProperties, Format, ReadLimits, Row, Sheet, Spreadsheet,
};
pub use writer::SpreadsheetWriter;
