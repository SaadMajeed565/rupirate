//! Excel — spreadsheet import/export for Laravel Rust.
//!
//! The maatwebsite/excel idea, in Rust: read and write CSV and XLSX,
//! import in chunks, and map rows to your own types.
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

pub mod config;
pub mod error;
pub mod excel;
pub mod provider;
pub mod spreadsheet;

pub use config::ExcelConfig;
pub use error::ExcelError;
pub use excel::{Excel, FromExcelRow, ImportFailure, ImportOptions, ToExcelRow};
pub use provider::ExcelServiceProvider;
pub use spreadsheet::{
    excel_serial_to_date_parts, Cell, DocumentProperties, Format, Row, Sheet, Spreadsheet,
};
