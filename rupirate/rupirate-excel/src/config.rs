use laravel::config::Section;

/// Configuration for the excel package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct ExcelConfig {
    /// Rows per chunk in a chunked import.
    #[env("EXCEL_CHUNK_SIZE", default = 1000)]
    pub chunk_size: usize,

    /// The CSV delimiter: the first byte of this string.
    #[env("EXCEL_CSV_DELIMITER", default = ",")]
    pub delimiter: String,

    /// Whether CSV files have a header row. When true, the first row
    /// becomes the sheet's headings and is skipped by data rows.
    #[env("EXCEL_CSV_HAS_HEADERS", default = true)]
    pub has_headers: bool,

    /// Whether XLSX sheets have a header row. When true, the first row
    /// of each sheet becomes its headings and is skipped by data rows.
    #[env("EXCEL_XLSX_HAS_HEADERS", default = true)]
    pub xlsx_has_headers: bool,

    /// Largest input file the service will read, in bytes. `0` means no
    /// limit. Set this when you read files from untrusted sources: a
    /// small zip can expand to a huge sheet, so bound the input before
    /// it is parsed.
    #[env("EXCEL_MAX_FILE_BYTES", default = 0)]
    pub max_file_bytes: usize,

    /// Largest sheet the service will read, in rows (headings included).
    /// `0` means no limit. Set this when you read files from untrusted
    /// sources: it bounds how much memory one sheet can take after the
    /// zip is expanded.
    #[env("EXCEL_MAX_ROWS", default = 0)]
    pub max_rows: usize,

    /// Write a UTF-8 byte order mark at the start of CSV and TSV
    /// exports. Some versions of Excel need the mark to open UTF-8 CSV
    /// files with non-ASCII text correctly.
    #[env("EXCEL_CSV_USE_BOM", default = false)]
    pub csv_use_bom: bool,
}
