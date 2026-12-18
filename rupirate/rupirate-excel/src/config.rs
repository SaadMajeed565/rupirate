#[cfg(feature = "laravel")]
use laravel::config::Section;

/// Configuration for the excel package.
///
/// With the `laravel` feature, read from the environment when the
/// provider's `config` hook runs; applications override it in
/// `src/config/` like any other section. Without the feature this is a
/// plain struct: build it directly, or use [`ExcelConfig::default`]
/// for the same defaults the environment would give.
#[derive(Clone)]
#[cfg_attr(feature = "laravel", derive(Section))]
pub struct ExcelConfig {
    /// Rows per chunk in a chunked import.
    #[cfg_attr(feature = "laravel", env("EXCEL_CHUNK_SIZE", default = 1000))]
    pub chunk_size: usize,

    /// The CSV delimiter: the first byte of this string.
    #[cfg_attr(feature = "laravel", env("EXCEL_CSV_DELIMITER", default = ","))]
    pub delimiter: String,

    /// Whether CSV files have a header row. When true, the first row
    /// becomes the sheet's headings and is skipped by data rows.
    #[cfg_attr(feature = "laravel", env("EXCEL_CSV_HAS_HEADERS", default = true))]
    pub has_headers: bool,

    /// Whether XLSX sheets have a header row. When true, the first row
    /// of each sheet becomes its headings and is skipped by data rows.
    #[cfg_attr(feature = "laravel", env("EXCEL_XLSX_HAS_HEADERS", default = true))]
    pub xlsx_has_headers: bool,

    /// Largest input file the service will read, in bytes. `0` means no
    /// limit. Set this when you read files from untrusted sources: a
    /// small zip can expand to a huge sheet, so bound the input before
    /// it is parsed.
    #[cfg_attr(feature = "laravel", env("EXCEL_MAX_FILE_BYTES", default = 0))]
    pub max_file_bytes: usize,

    /// Largest sheet the service will read, in rows (headings included).
    /// `0` means no limit. Set this when you read files from untrusted
    /// sources: it bounds how much memory one sheet can take after the
    /// zip is expanded.
    #[cfg_attr(feature = "laravel", env("EXCEL_MAX_ROWS", default = 0))]
    pub max_rows: usize,

    /// Largest sheet the service will read, in columns. `0` means no
    /// limit. Bounds a single very wide row, which `max_rows` cannot.
    #[cfg_attr(feature = "laravel", env("EXCEL_MAX_COLUMNS", default = 0))]
    pub max_columns: usize,

    /// Largest sheet the service will read, in total cells across all
    /// sheets. `0` means no limit. This is the bound that stops a
    /// many-sheet or wide-and-tall expansion that stays under the row
    /// and column limits separately.
    #[cfg_attr(feature = "laravel", env("EXCEL_MAX_CELLS", default = 0))]
    pub max_cells: usize,

    /// Write a UTF-8 byte order mark at the start of CSV and TSV
    /// exports. Some versions of Excel need the mark to open UTF-8 CSV
    /// files with non-ASCII text correctly.
    #[cfg_attr(feature = "laravel", env("EXCEL_CSV_USE_BOM", default = false))]
    pub csv_use_bom: bool,
}

/// The same defaults the `laravel` feature's `Section` derive reads
/// from the environment, for framework-free use. With the feature on,
/// the derive provides `Default` instead, so this impl is gated off to
/// avoid a conflict.
#[cfg(not(feature = "laravel"))]
impl Default for ExcelConfig {
    fn default() -> Self {
        Self {
            chunk_size: 1000,
            delimiter: ",".into(),
            has_headers: true,
            xlsx_has_headers: true,
            max_file_bytes: 0,
            max_rows: 0,
            max_columns: 0,
            max_cells: 0,
            csv_use_bom: false,
        }
    }
}
