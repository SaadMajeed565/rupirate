//! Errors for `rupirate-simple-excel`.

use thiserror::Error;

/// Errors that can occur while reading or writing a spreadsheet.
#[derive(Debug, Error)]
pub enum SimpleExcelError {
    /// The file could not be read.
    #[error("could not read spreadsheet {path}: {source}")]
    Unreadable {
        /// The file path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file could not be written.
    #[error("could not write spreadsheet {path}: {source}")]
    Unwritable {
        /// The file path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file extension is not one this crate supports.
    #[error("unsupported spreadsheet format for {0} (expected .csv, .xlsx, .xls or .ods for reading; .csv or .xlsx for writing)")]
    UnsupportedFormat(String),
    /// The CSV data could not be parsed.
    #[error("CSV error: {0}")]
    Csv(#[from] csv::Error),
    /// The spreadsheet file could not be parsed (XLSX, XLS, or ODS).
    #[error("spreadsheet error: {0}")]
    Xlsx(#[from] calamine::Error),
    /// A ZIP archive error while writing XLSX.
    #[error("XLSX write error: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// A plain I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// A sheet name breaks Excel's rules: empty, longer than 31
    /// characters, containing `[ ] : * ? / \`, or duplicated in a
    /// multi-sheet workbook.
    #[error("invalid sheet name {0:?}: sheet names must be 1-31 characters and must not contain [ ] : * ? / \\, and must be unique in a workbook")]
    InvalidSheetName(String),
    /// No sheet with the requested name or index exists.
    #[error("sheet not found: {0}")]
    SheetNotFound(String),
    /// The input file is larger than the configured `max_file_bytes`.
    #[error("file is {size} bytes, larger than the {max}-byte limit")]
    FileTooLarge {
        /// The file's size in bytes.
        size: u64,
        /// The configured limit in bytes.
        max: u64,
    },
    /// A sheet has more rows than the configured `max_rows`.
    #[error("sheet has {rows} rows, more than the {max}-row limit")]
    TooManyRows {
        /// The row count found.
        rows: usize,
        /// The configured limit.
        max: usize,
    },
    /// The zip entries of the file expand to more than the configured
    /// `max_uncompressed_bytes`. The size comes from the zip headers,
    /// so a forged header can understate it; set `max_rows` too.
    #[error("spreadsheet expands to {size} bytes, larger than the {max}-byte limit")]
    UncompressedTooLarge {
        /// The total uncompressed size in bytes.
        size: u64,
        /// The configured limit in bytes.
        max: u64,
    },
}
