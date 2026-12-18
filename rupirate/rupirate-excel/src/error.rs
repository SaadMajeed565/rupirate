//! What can go wrong reading or writing a spreadsheet.

/// A spreadsheet error.
///
/// One error type for every format and every entry point: the
/// [`Excel`](crate::Excel) service, the
/// [`SpreadsheetReader`](crate::SpreadsheetReader) and
/// [`SpreadsheetWriter`](crate::SpreadsheetWriter) builders, and the
/// [`Spreadsheet`](crate::Spreadsheet) model methods.
///
/// The enum is `#[non_exhaustive]`: match the variants you handle and
/// keep a wildcard arm for the rest, so new variants in a later
/// release do not break your code.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExcelError {
    /// The bytes aren't the format they claim to be, or the format
    /// isn't supported (for example an unknown file extension, or
    /// writing the read-only XLS format).
    #[error("invalid spreadsheet: {0}")]
    InvalidFormat(String),

    /// A row couldn't be mapped to the target type.
    #[error("row {row}: {message}")]
    InvalidRow {
        /// The 0-based row in the sheet.
        row: usize,
        /// What was wrong.
        message: String,
    },

    /// The input file is larger than the configured `max_file_bytes`.
    #[error("file is {size} bytes, over the {max} byte limit")]
    FileTooLarge {
        /// The input size in bytes.
        size: usize,
        /// The configured limit in bytes.
        max: usize,
    },

    /// A sheet has more rows than the configured `max_rows`.
    #[error("sheet has {rows} rows, over the {max} row limit")]
    TooManyRows {
        /// The sheet's row count, headings included.
        rows: usize,
        /// The configured limit in rows.
        max: usize,
    },

    /// A sheet has more columns than the configured `max_columns`.
    #[error("sheet has {columns} columns, over the {max} column limit")]
    TooManyColumns {
        /// The sheet's column count.
        columns: usize,
        /// The configured limit in columns.
        max: usize,
    },

    /// The workbook has more cells than the configured `max_cells`
    /// (a workbook total, across all sheets).
    #[error("workbook has {cells} cells, over the {max} cell limit")]
    TooManyCells {
        /// The total cell count found.
        cells: usize,
        /// The configured limit in cells.
        max: usize,
    },

    /// A sheet by that name (or at that index) doesn't exist.
    #[error("no sheet named `{0}`")]
    NoSuchSheet(String),

    /// The file could not be read. The path is kept so the error
    /// names the file that failed.
    #[error("could not read spreadsheet {path}: {source}")]
    Unreadable {
        /// The file path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// The file could not be written. The path is kept so the error
    /// names the file that failed.
    #[error("could not write spreadsheet {path}: {source}")]
    Unwritable {
        /// The file path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// A sheet name breaks the workbook rules: empty, longer than 31
    /// characters (XLSX), containing `[ ] : * ? / \`, reserved
    /// (`History`, XLSX), starting or ending with an apostrophe
    /// (XLSX), or duplicated in a multi-sheet workbook
    /// (case-insensitively).
    #[error("invalid sheet name {0:?}: sheet names must be 1-31 characters for XLSX, must not contain [ ] : * ? / \\, and must be unique in a workbook")]
    InvalidSheetName(String),

    /// The CSV delimiter/enclosure combination is invalid: both must
    /// be distinct ASCII bytes, and neither may be a line terminator.
    #[error("invalid CSV delimiter/enclosure: {0}")]
    InvalidCsvOptions(String),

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

    /// The underlying reader or writer failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),

    /// The XLSX/XLS reader failed.
    #[error(transparent)]
    XlsxRead(#[from] calamine::Error),

    /// The XLSX file itself failed to open.
    #[error(transparent)]
    XlsxOpen(#[from] calamine::XlsxError),

    /// The CSV reader or writer failed.
    #[error(transparent)]
    Csv(#[from] csv::Error),

    /// The XLSX writer failed.
    #[error(transparent)]
    XlsxWrite(#[from] rust_xlsxwriter::XlsxError),

    /// A ZIP archive error while reading or writing ODS, or while
    /// checking a zip-based file's uncompressed size.
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),

    /// An XML error while parsing an ODS file's `content.xml`.
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
}

/// A row that couldn't be mapped, as a [`ExcelError::InvalidRow`].
pub fn invalid_row(row: usize, message: impl Into<String>) -> ExcelError {
    ExcelError::InvalidRow {
        row,
        message: message.into(),
    }
}
