//! The [`Excel`] service: read/write spreadsheets, import in chunks,
//! map rows to your own types.

use std::path::Path;

#[cfg(feature = "laravel")]
use laravel::http::Download;

use crate::config::ExcelConfig;
use crate::error::{invalid_row, ExcelError};
use crate::spreadsheet::{validate_delimiter, Cell, Format, ReadLimits, Row, Sheet, Spreadsheet};

/// Map a spreadsheet row to your own type.
///
/// ```rust
/// use rupirate_excel::{ExcelError, FromExcelRow, Row};
///
/// struct User {
///     name: String,
///     age: i64,
/// }
///
/// impl FromExcelRow for User {
///     fn from_row(row: Row<'_>) -> Result<Self, ExcelError> {
///         Ok(Self {
///             name: row
///                 .string_by_heading("Name")
///                 .ok_or_else(|| ExcelError::InvalidRow {
///                     row: row.index,
///                     message: "missing Name".into(),
///                 })?
///                 .to_owned(),
///             age: row
///                 .by_heading("Age")
///                 .and_then(|cell| cell.as_i64())
///                 .ok_or_else(|| ExcelError::InvalidRow {
///                     row: row.index,
///                     message: "Age is not a number".into(),
///                 })?,
///         })
///     }
/// }
/// ```
pub trait FromExcelRow: Sized {
    /// Build one value from a row. Return [`ExcelError::InvalidRow`]
    /// (see [`invalid_row`]) when the row can't be mapped.
    fn from_row(row: Row<'_>) -> Result<Self, ExcelError>;
}

impl FromExcelRow for Vec<Cell> {
    fn from_row(row: Row<'_>) -> Result<Self, ExcelError> {
        Ok(row.cells.to_vec())
    }
}

impl FromExcelRow for Vec<String> {
    fn from_row(row: Row<'_>) -> Result<Self, ExcelError> {
        Ok(row.cells.iter().map(Cell::to_string_value).collect())
    }
}

/// Write your own type as a spreadsheet row.
pub trait ToExcelRow {
    /// The headings for the sheet, in column order.
    fn headings() -> Vec<String>;

    /// The row's cells, in the same order as [`headings`](Self::headings).
    fn to_row(&self) -> Vec<Cell>;
}

/// One row that failed to map, from [`Excel::rows_as_collecting`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFailure {
    /// The 0-based row in the sheet, headings included.
    pub row: usize,
    /// What was wrong.
    pub message: String,
}

/// Options for a chunked import. All fields default to "import
/// everything": first sheet, from the first data row, no limit, empty
/// rows included.
#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Import this sheet instead of the first one. `None` means the
    /// first sheet.
    pub sheet: Option<String>,
    /// Data rows to skip before the first row handed to the callback.
    pub start_row: usize,
    /// Stop after this many data rows. `None` means no limit.
    pub limit: Option<usize>,
    /// Skip rows where every cell is empty.
    pub skip_empty_rows: bool,
}

impl ImportOptions {
    /// An empty options set: first sheet, all data rows.
    pub fn new() -> Self {
        Self::default()
    }

    /// Import this sheet instead of the first one.
    pub fn sheet(mut self, name: impl Into<String>) -> Self {
        self.sheet = Some(name.into());
        self
    }

    /// Skip this many data rows before the first row handed to the
    /// callback.
    pub fn start_row(mut self, start_row: usize) -> Self {
        self.start_row = start_row;
        self
    }

    /// Stop after this many data rows.
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Skip rows where every cell is empty.
    pub fn skip_empty_rows(mut self, skip: bool) -> Self {
        self.skip_empty_rows = skip;
        self
    }
}

/// The excel service. Build it directly with [`Excel::default`] or
/// [`Excel::new`]; with the `laravel` feature, resolve it from the
/// container instead:
///
/// ```ignore
/// use laravel::container::Inject;
/// use rupirate_excel::Excel;
///
/// pub async fn export(excel: Inject<Excel>) -> laravel::Result<Download> {
///     let sheet = rupirate_excel::Spreadsheet::from_rows(
///         "Users",
///         ["Name", "Age"],
///         [vec![rupirate_excel::Cell::Text("Taylor".into()), rupirate_excel::Cell::Number(30.0)]],
///     );
///     Ok(excel.download_xlsx(&sheet, "users.xlsx")?)
/// }
/// ```
pub struct Excel {
    chunk_size: usize,
    csv_delimiter: u8,
    csv_has_headers: bool,
    xlsx_has_headers: bool,
    max_file_bytes: usize,
    limits: ReadLimits,
    csv_use_bom: bool,
}

impl Default for Excel {
    /// The service with the default [`ExcelConfig`]: chunk size 1000,
    /// comma delimiter, headers on, no read limits, no CSV BOM.
    fn default() -> Self {
        Self::new(ExcelConfig::default())
    }
}

impl Excel {
    /// Build from the package config.
    pub fn new(config: ExcelConfig) -> Self {
        Self {
            chunk_size: config.chunk_size.max(1),
            // A multi-byte or quote/terminator delimiter would make
            // the csv crate panic; fall back to a comma instead.
            csv_delimiter: config
                .delimiter
                .as_bytes()
                .first()
                .copied()
                .filter(|b| validate_delimiter(*b).is_ok())
                .unwrap_or(b','),
            csv_has_headers: config.has_headers,
            xlsx_has_headers: config.xlsx_has_headers,
            max_file_bytes: config.max_file_bytes,
            limits: ReadLimits {
                max_rows: config.max_rows,
                max_columns: config.max_columns,
                max_cells: config.max_cells,
                max_file_bytes: config.max_file_bytes,
                max_uncompressed_bytes: 0,
                max_sheets: 0,
            },
            csv_use_bom: config.csv_use_bom,
        }
    }

    /// The default chunk size for imports.
    pub fn chunk_size(&self) -> usize {
        self.chunk_size
    }

    /// The configured maximum input file size in bytes (`0` means no
    /// limit).
    pub fn max_file_bytes(&self) -> usize {
        self.max_file_bytes
    }

    /// The configured maximum rows per sheet (`0` means no limit).
    pub fn max_rows(&self) -> usize {
        self.limits.max_rows
    }

    /// The configured read limits (rows, columns, total cells,
    /// file size).
    pub fn limits(&self) -> ReadLimits {
        self.limits
    }

    fn check_file_size(&self, bytes: &[u8]) -> Result<(), ExcelError> {
        if self.max_file_bytes > 0 && bytes.len() > self.max_file_bytes {
            return Err(ExcelError::FileTooLarge {
                size: bytes.len(),
                max: self.max_file_bytes,
            });
        }
        Ok(())
    }

    /// Read XLSX bytes into a spreadsheet, with the configured header
    /// setting and row limit.
    pub fn read_xlsx(&self, bytes: &[u8]) -> Result<Spreadsheet, ExcelError> {
        self.check_file_size(bytes)?;
        Spreadsheet::from_xlsx_bytes_with_limits(bytes, self.xlsx_has_headers, self.limits)
    }

    /// Read a legacy Excel 97-2003 (`.xls`) file from bytes.
    pub fn read_xls(&self, bytes: &[u8]) -> Result<Spreadsheet, ExcelError> {
        self.check_file_size(bytes)?;
        Spreadsheet::from_xls_bytes_with_limits(bytes, self.xlsx_has_headers, self.limits)
    }

    /// Read an OpenDocument (`.ods`) file from bytes.
    pub fn read_ods(&self, bytes: &[u8]) -> Result<Spreadsheet, ExcelError> {
        self.check_file_size(bytes)?;
        Spreadsheet::from_ods_bytes_with_limits(bytes, self.xlsx_has_headers, self.limits)
    }

    /// Read CSV bytes into a spreadsheet, with the configured delimiter
    /// and header setting.
    pub fn read_csv(&self, bytes: &[u8]) -> Result<Spreadsheet, ExcelError> {
        self.check_file_size(bytes)?;
        Spreadsheet::from_csv_bytes_with_limits(
            bytes,
            self.csv_delimiter,
            self.csv_has_headers,
            self.limits,
        )
    }

    /// Read TSV bytes into a spreadsheet, with the configured header
    /// setting.
    pub fn read_tsv(&self, bytes: &[u8]) -> Result<Spreadsheet, ExcelError> {
        self.check_file_size(bytes)?;
        Spreadsheet::from_csv_bytes_with_limits(bytes, b'\t', self.csv_has_headers, self.limits)
    }

    /// Read bytes, guessing the format from the file extension (`xlsx`,
    /// `xls`, `ods`, `csv`, `tsv`, with or without a leading dot).
    pub fn read(&self, bytes: &[u8], extension: &str) -> Result<Spreadsheet, ExcelError> {
        match Format::from_extension(extension) {
            Some(Format::Xlsx) => self.read_xlsx(bytes),
            Some(Format::Xls) => self.read_xls(bytes),
            Some(Format::Ods) => self.read_ods(bytes),
            Some(Format::Csv) => self.read_csv(bytes),
            Some(Format::Tsv) => self.read_tsv(bytes),
            None => Err(ExcelError::InvalidFormat(format!(
                "don't know how to read `.{extension}` files; use xlsx, xls, ods, csv, or tsv"
            ))),
        }
    }

    /// Read a file from disk, guessing the format from its
    /// extension (`.xlsx`, `.xls`, `.ods`, `.csv`, `.tsv`), with the
    /// configured header settings and limits. A missing or
    /// unreadable file reports [`ExcelError::Unreadable`] with the
    /// path. For header options, sheet selection, or lazy rows, use
    /// [`SpreadsheetReader`](crate::SpreadsheetReader) instead.
    pub fn read_path(&self, path: impl AsRef<Path>) -> Result<Spreadsheet, ExcelError> {
        let path = path.as_ref();
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if Format::from_extension(extension).is_none() {
            return Err(ExcelError::InvalidFormat(format!(
                "don't know how to read {}: use a .csv, .tsv, .xlsx, .xls, or .ods file",
                path.display()
            )));
        }
        if self.max_file_bytes > 0 {
            let size = std::fs::metadata(path)
                .map_err(|e| ExcelError::Unreadable {
                    path: path.display().to_string(),
                    source: e,
                })?
                .len();
            crate::spreadsheet::check_file_bytes(
                usize::try_from(size).unwrap_or(usize::MAX),
                self.limits,
            )?;
        }
        let bytes = std::fs::read(path).map_err(|e| ExcelError::Unreadable {
            path: path.display().to_string(),
            source: e,
        })?;
        self.read(&bytes, extension)
    }

    /// Read one XLSX sheet by name, or `NoSuchSheet` when the file has
    /// no sheet by that name.
    pub fn read_xlsx_sheet(&self, bytes: &[u8], name: &str) -> Result<Sheet, ExcelError> {
        let spreadsheet = self.read_xlsx(bytes)?;
        spreadsheet
            .sheet(name)
            .cloned()
            .ok_or_else(|| ExcelError::NoSuchSheet(name.to_owned()))
    }

    /// Write a spreadsheet as XLSX bytes.
    pub fn write_xlsx(&self, spreadsheet: &Spreadsheet) -> Result<Vec<u8>, ExcelError> {
        spreadsheet.to_xlsx_bytes()
    }

    /// Write a spreadsheet as ODS bytes, one table per sheet.
    /// Formula cells are written verbatim as `table:formula` (write
    /// ODF syntax, for example `of:=SUM([.A1:.A3])`); date cells
    /// are written as ISO date/datetime values.
    pub fn write_ods(&self, spreadsheet: &Spreadsheet) -> Result<Vec<u8>, ExcelError> {
        spreadsheet.to_ods_bytes()
    }

    /// Write a spreadsheet's first sheet as CSV bytes. A UTF-8 byte
    /// order mark is prepended when `csv_use_bom` is set.
    pub fn write_csv(&self, spreadsheet: &Spreadsheet) -> Result<Vec<u8>, ExcelError> {
        let mut bytes = spreadsheet.to_csv_bytes(None, self.csv_delimiter)?;
        if self.csv_use_bom {
            let mut with_bom = b"\xEF\xBB\xBF".to_vec();
            with_bom.append(&mut bytes);
            return Ok(with_bom);
        }
        Ok(bytes)
    }

    /// Write a spreadsheet's first sheet as TSV bytes. A UTF-8 byte
    /// order mark is prepended when `csv_use_bom` is set.
    pub fn write_tsv(&self, spreadsheet: &Spreadsheet) -> Result<Vec<u8>, ExcelError> {
        let mut bytes = spreadsheet.to_tsv_bytes(None)?;
        if self.csv_use_bom {
            let mut with_bom = b"\xEF\xBB\xBF".to_vec();
            with_bom.append(&mut bytes);
            return Ok(with_bom);
        }
        Ok(bytes)
    }

    /// Write bytes to a file, naming the path in any error.
    fn save_bytes(&self, bytes: &[u8], path: &Path) -> Result<(), ExcelError> {
        std::fs::write(path, bytes).map_err(|e| ExcelError::Unwritable {
            path: path.display().to_string(),
            source: e,
        })
    }

    /// Write a spreadsheet to a file as XLSX, creating or truncating
    /// it. The parent directory must already exist.
    pub fn save_xlsx(
        &self,
        spreadsheet: &Spreadsheet,
        path: impl AsRef<Path>,
    ) -> Result<(), ExcelError> {
        let bytes = self.write_xlsx(spreadsheet)?;
        self.save_bytes(&bytes, path.as_ref())
    }

    /// Write a spreadsheet to a file as ODS, creating or truncating
    /// it. The parent directory must already exist.
    pub fn save_ods(
        &self,
        spreadsheet: &Spreadsheet,
        path: impl AsRef<Path>,
    ) -> Result<(), ExcelError> {
        let bytes = self.write_ods(spreadsheet)?;
        self.save_bytes(&bytes, path.as_ref())
    }

    /// Write a spreadsheet's first sheet to a file as CSV, creating or
    /// truncating it. The parent directory must already exist.
    pub fn save_csv(
        &self,
        spreadsheet: &Spreadsheet,
        path: impl AsRef<Path>,
    ) -> Result<(), ExcelError> {
        let bytes = self.write_csv(spreadsheet)?;
        self.save_bytes(&bytes, path.as_ref())
    }

    /// Write a spreadsheet's first sheet to a file as TSV, creating or
    /// truncating it. The parent directory must already exist.
    pub fn save_tsv(
        &self,
        spreadsheet: &Spreadsheet,
        path: impl AsRef<Path>,
    ) -> Result<(), ExcelError> {
        let bytes = self.write_tsv(spreadsheet)?;
        self.save_bytes(&bytes, path.as_ref())
    }

    /// A download response for an XLSX file, for a handler to return.
    /// Requires the `laravel` feature.
    #[cfg(feature = "laravel")]
    pub fn download_xlsx(
        &self,
        spreadsheet: &Spreadsheet,
        filename: &str,
    ) -> Result<Download, ExcelError> {
        let bytes = self.write_xlsx(spreadsheet)?;
        Ok(Download::new(filename, bytes)
            .content_type("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"))
    }

    /// A download response for an ODS file, for a handler to return.
    /// Requires the `laravel` feature.
    #[cfg(feature = "laravel")]
    pub fn download_ods(
        &self,
        spreadsheet: &Spreadsheet,
        filename: &str,
    ) -> Result<Download, ExcelError> {
        let bytes = self.write_ods(spreadsheet)?;
        Ok(Download::new(filename, bytes)
            .content_type("application/vnd.oasis.opendocument.spreadsheet"))
    }

    /// A download response for a CSV file, for a handler to return.
    /// Requires the `laravel` feature.
    #[cfg(feature = "laravel")]
    pub fn download_csv(
        &self,
        spreadsheet: &Spreadsheet,
        filename: &str,
    ) -> Result<Download, ExcelError> {
        let bytes = self.write_csv(spreadsheet)?;
        Ok(Download::new(filename, bytes).content_type("text/csv"))
    }

    /// A download response for a TSV file, for a handler to return.
    /// Requires the `laravel` feature.
    #[cfg(feature = "laravel")]
    pub fn download_tsv(
        &self,
        spreadsheet: &Spreadsheet,
        filename: &str,
    ) -> Result<Download, ExcelError> {
        let bytes = self.write_tsv(spreadsheet)?;
        Ok(Download::new(filename, bytes).content_type("text/tab-separated-values"))
    }

    /// Map every data row of a sheet to `T`. The first row that fails
    /// stops the import with its error.
    pub fn rows_as<T: FromExcelRow>(&self, sheet: &Sheet) -> Result<Vec<T>, ExcelError> {
        sheet
            .data()
            .into_iter()
            .map(|row| {
                let index = row.index;
                T::from_row(row).map_err(|error| match error {
                    ExcelError::InvalidRow { message, .. } => invalid_row(index, message),
                    other => other,
                })
            })
            .collect()
    }

    /// Map every data row of a sheet to `T`, collecting the rows that
    /// fail instead of stopping at the first one. Returns the mapped
    /// rows and the failures, each with its row index.
    pub fn rows_as_collecting<T: FromExcelRow>(
        &self,
        sheet: &Sheet,
    ) -> (Vec<T>, Vec<ImportFailure>) {
        let mut mapped = Vec::new();
        let mut failures = Vec::new();
        for row in sheet.data() {
            let index = row.index;
            match T::from_row(row) {
                Ok(value) => mapped.push(value),
                Err(ExcelError::InvalidRow { message, .. }) => {
                    failures.push(ImportFailure {
                        row: index,
                        message,
                    });
                }
                Err(other) => {
                    failures.push(ImportFailure {
                        row: index,
                        message: other.to_string(),
                    });
                }
            }
        }
        (mapped, failures)
    }

    /// Import an XLSX file in chunks: the callback runs once per chunk
    /// of data rows (the header row, when present, is skipped — read it
    /// from [`Sheet::headings`] first if you need it). Returns the number
    /// of data rows processed.
    ///
    /// `chunk_size` overrides the configured default for this import.
    /// XLSX files are fully parsed before chunking starts; chunking
    /// bounds how much your callback holds at once, not the parse.
    pub fn import_xlsx_in_chunks<F>(
        &self,
        bytes: &[u8],
        chunk_size: Option<usize>,
        mut on_chunk: F,
    ) -> Result<usize, ExcelError>
    where
        F: FnMut(Vec<Row<'_>>) -> Result<(), ExcelError>,
    {
        self.import_xlsx_in_chunks_with_options(
            bytes,
            ImportOptions::new(),
            chunk_size,
            &mut on_chunk,
        )
    }

    /// Import an XLSX file in chunks, with options: pick a sheet, skip
    /// leading data rows, cap the rows, or skip empty rows.
    pub fn import_xlsx_in_chunks_with_options<F>(
        &self,
        bytes: &[u8],
        options: ImportOptions,
        chunk_size: Option<usize>,
        mut on_chunk: F,
    ) -> Result<usize, ExcelError>
    where
        F: FnMut(Vec<Row<'_>>) -> Result<(), ExcelError>,
    {
        let spreadsheet = self.read_xlsx(bytes)?;
        let sheet = pick_sheet(&spreadsheet, options.sheet.as_deref())?;
        let rows = filter_rows(sheet.data(), &options);
        let total = rows.len();
        let chunk_size = chunk_size.unwrap_or(self.chunk_size).max(1);
        for chunk in rows.chunks(chunk_size) {
            on_chunk(chunk.to_vec())?;
        }
        Ok(total)
    }

    /// Import every sheet of an XLSX file in chunks: the callback runs
    /// once per chunk of each sheet, with the sheet name. Returns the
    /// total number of data rows processed across all sheets.
    pub fn import_xlsx_all_sheets_in_chunks<F>(
        &self,
        bytes: &[u8],
        chunk_size: Option<usize>,
        mut on_sheet_chunk: F,
    ) -> Result<usize, ExcelError>
    where
        F: FnMut(&str, Vec<Row<'_>>) -> Result<(), ExcelError>,
    {
        let spreadsheet = self.read_xlsx(bytes)?;
        let chunk_size = chunk_size.unwrap_or(self.chunk_size).max(1);
        let mut total = 0;
        for sheet in &spreadsheet.sheets {
            let rows = sheet.data();
            total += rows.len();
            for chunk in rows.chunks(chunk_size) {
                on_sheet_chunk(&sheet.name, chunk.to_vec())?;
            }
        }
        Ok(total)
    }

    /// Import a CSV file in chunks, streaming records so the whole file
    /// never sits in memory. Returns the number of data rows processed.
    pub fn import_csv_in_chunks<F>(
        &self,
        bytes: &[u8],
        chunk_size: Option<usize>,
        mut on_chunk: F,
    ) -> Result<usize, ExcelError>
    where
        F: FnMut(Vec<Row<'_>>) -> Result<(), ExcelError>,
    {
        self.import_csv_in_chunks_with_options(
            bytes,
            ImportOptions::new(),
            chunk_size,
            &mut on_chunk,
        )
    }

    /// Import a CSV file in chunks, with options: skip leading data
    /// rows, cap the rows, or skip empty rows. The `sheet` option is
    /// ignored: a CSV file has one sheet.
    pub fn import_csv_in_chunks_with_options<F>(
        &self,
        bytes: &[u8],
        options: ImportOptions,
        chunk_size: Option<usize>,
        mut on_chunk: F,
    ) -> Result<usize, ExcelError>
    where
        F: FnMut(Vec<Row<'_>>) -> Result<(), ExcelError>,
    {
        // The streaming import enforces the same limits as read_csv:
        // file size first, then rows/columns/cells as records arrive.
        self.check_file_size(bytes)?;
        let chunk_size = chunk_size.unwrap_or(self.chunk_size).max(1);
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(self.csv_delimiter)
            .has_headers(self.csv_has_headers)
            .flexible(true)
            .from_reader(strip_bom(bytes));
        let headings: Vec<String> = if self.csv_has_headers {
            reader.headers()?.iter().map(str::to_owned).collect()
        } else {
            Vec::new()
        };
        let headings = std::sync::Arc::new(headings);
        let mut processed = 0;
        let mut record_no = 0usize;
        // Cap the pre-allocation: a hostile chunk_size must not turn
        // into a capacity-overflow panic or a giant allocation.
        let mut chunk_rows: Vec<(usize, Vec<Cell>)> = Vec::with_capacity(chunk_size.min(1024));
        let flush = |chunk_rows: &mut Vec<(usize, Vec<Cell>)>,
                     on_chunk: &mut F|
         -> Result<(), ExcelError> {
            let rows: Vec<Row<'_>> = chunk_rows
                .iter()
                .map(|(index, cells)| Row {
                    cells,
                    headings: headings.clone(),
                    index: *index,
                })
                .collect();
            on_chunk(rows)?;
            chunk_rows.clear();
            Ok(())
        };
        let mut total_cells = headings.len();
        if self.limits.max_columns > 0 && headings.len() > self.limits.max_columns {
            return Err(ExcelError::TooManyColumns {
                columns: headings.len(),
                max: self.limits.max_columns,
            });
        }
        for record in reader.records() {
            let record = record?;
            if self.limits.max_columns > 0 && record.len() > self.limits.max_columns {
                return Err(ExcelError::TooManyColumns {
                    columns: record.len(),
                    max: self.limits.max_columns,
                });
            }
            total_cells = total_cells.saturating_add(record.len());
            if self.limits.max_cells > 0 && total_cells > self.limits.max_cells {
                return Err(ExcelError::TooManyCells {
                    cells: total_cells,
                    max: self.limits.max_cells,
                });
            }
            let rows_seen = record_no + 1 + usize::from(self.csv_has_headers);
            if self.limits.max_rows > 0 && rows_seen > self.limits.max_rows {
                return Err(ExcelError::TooManyRows {
                    rows: rows_seen,
                    max: self.limits.max_rows,
                });
            }
            // The row index counts every data row in the file, including
            // rows skipped by the options, so it matches the sheet.
            let index = usize::from(self.csv_has_headers) + record_no;
            record_no += 1;
            if record_no - 1 < options.start_row {
                continue;
            }
            if options.limit.is_some_and(|limit| processed >= limit) {
                break;
            }
            let cells: Vec<Cell> = record
                .iter()
                .map(|field| Cell::Text(field.to_owned()))
                .collect();
            let row = Row {
                cells: &cells,
                headings: headings.clone(),
                index,
            };
            if options.skip_empty_rows && row.is_empty() {
                continue;
            }
            chunk_rows.push((index, cells));
            processed += 1;
            if chunk_rows.len() >= chunk_size {
                flush(&mut chunk_rows, &mut on_chunk)?;
            }
        }
        if !chunk_rows.is_empty() {
            flush(&mut chunk_rows, &mut on_chunk)?;
        }
        Ok(processed)
    }
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

fn pick_sheet<'a>(
    spreadsheet: &'a Spreadsheet,
    name: Option<&str>,
) -> Result<&'a Sheet, ExcelError> {
    match name {
        Some(name) => spreadsheet
            .sheet(name)
            .ok_or_else(|| ExcelError::NoSuchSheet(name.to_owned())),
        None => spreadsheet
            .first_sheet()
            .ok_or_else(|| ExcelError::InvalidFormat("the file has no sheets".into())),
    }
}

/// Apply `start_row`, `limit`, and `skip_empty_rows` to data rows.
/// `start_row` counts data rows ordinally, including empty ones; the
/// empty filter and the limit apply after it.
fn filter_rows<'a>(rows: Vec<Row<'a>>, options: &ImportOptions) -> Vec<Row<'a>> {
    rows.into_iter()
        .skip(options.start_row)
        .filter(|row| !options.skip_empty_rows || !row.is_empty())
        .take(options.limit.unwrap_or(usize::MAX))
        .collect()
}

/// Build a spreadsheet from typed rows, with headings from the type.
pub fn from_typed_rows<T: ToExcelRow>(name: &str, rows: &[T]) -> Spreadsheet {
    Spreadsheet::from_rows(name, T::headings(), rows.iter().map(ToExcelRow::to_row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spreadsheet::Spreadsheet;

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

    impl ToExcelRow for User {
        fn headings() -> Vec<String> {
            vec!["Name".into(), "Age".into()]
        }

        fn to_row(&self) -> Vec<Cell> {
            vec![Cell::Text(self.name.clone()), Cell::Number(self.age as f64)]
        }
    }

    fn config() -> ExcelConfig {
        ExcelConfig {
            chunk_size: 2,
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

    #[test]
    fn default_service_uses_default_config() {
        let config = ExcelConfig::default();
        assert_eq!(config.chunk_size, 1000);
        assert_eq!(config.delimiter, ",");
        assert!(config.has_headers);
        assert!(config.xlsx_has_headers);
        assert_eq!(config.max_file_bytes, 0);
        assert_eq!(config.max_rows, 0);
        assert_eq!(config.max_columns, 0);
        assert_eq!(config.max_cells, 0);
        assert!(!config.csv_use_bom);
        let excel = Excel::default();
        assert_eq!(excel.chunk_size(), 1000);
        assert_eq!(excel.max_file_bytes(), 0);
        assert_eq!(excel.max_rows(), 0);
    }

    #[test]
    fn typed_rows_round_trip() {
        let users = vec![
            User {
                name: "Taylor".into(),
                age: 30,
            },
            User {
                name: "Abigail".into(),
                age: 25,
            },
        ];
        let sheet = from_typed_rows("Users", &users);
        let excel = Excel::new(config());
        let mapped = excel.rows_as::<User>(sheet.first_sheet().unwrap()).unwrap();
        assert_eq!(mapped.len(), 2);
        assert_eq!(mapped[0].name, "Taylor");
        assert_eq!(mapped[1].age, 25);
    }

    #[test]
    fn chunked_xlsx_import_counts_rows() {
        let sheet =
            Spreadsheet::from_rows("Data", ["n"], (0..7).map(|n| vec![Cell::Number(n as f64)]));
        let bytes = sheet.to_xlsx_bytes().unwrap();
        let excel = Excel::new(config());
        let mut sizes = Vec::new();
        let total = excel
            .import_xlsx_in_chunks(&bytes, None, |rows| {
                sizes.push(rows.len());
                Ok(())
            })
            .unwrap();
        assert_eq!(total, 7);
        assert_eq!(sizes, vec![2, 2, 2, 1]);
    }

    #[test]
    fn chunked_csv_import_streams() {
        let csv = "Name,Age\nTaylor,30\nAbigail,25\nDayle,40\n";
        let excel = Excel::new(config());
        let mut names = Vec::new();
        let total = excel
            .import_csv_in_chunks(csv.as_bytes(), None, |rows| {
                for row in rows {
                    names.push(row.string_by_heading("Name").unwrap().to_owned());
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(total, 3);
        assert_eq!(names, vec!["Taylor", "Abigail", "Dayle"]);
    }

    #[test]
    fn unknown_extension_is_an_error() {
        let excel = Excel::new(config());
        assert!(excel.read(b"junk", "pdf").is_err());
        assert!(excel.read(b"junk", ".PDF").is_err());
        // A known format with junk bytes is a parse error, not a success.
        assert!(excel.read(b"junk", "ods").is_err());
        assert!(excel.read(b"junk", "xlsx").is_err());
    }

    #[test]
    fn import_options_filter_xlsx_rows() {
        let sheet = Spreadsheet::from_rows(
            "Data",
            ["n"],
            [
                vec![Cell::Number(0.0)],
                vec![Cell::Empty],
                vec![Cell::Number(2.0)],
                vec![Cell::Number(3.0)],
                vec![Cell::Number(4.0)],
            ],
        );
        let bytes = sheet.to_xlsx_bytes().unwrap();
        let excel = Excel::new(config());
        let mut seen = Vec::new();
        let total = excel
            .import_xlsx_in_chunks_with_options(
                &bytes,
                ImportOptions::new()
                    .skip_empty_rows(true)
                    .start_row(1)
                    .limit(2),
                None,
                |rows| {
                    for row in rows {
                        seen.push(row.cell(0).and_then(Cell::as_i64));
                    }
                    Ok(())
                },
            )
            .unwrap();
        // start_row skips the first data row (0) ordinally; empty rows
        // drop after that; limit takes the first two that remain.
        assert_eq!(total, 2);
        assert_eq!(seen, vec![Some(2), Some(3)]);
    }

    #[test]
    fn import_options_filter_csv_rows() {
        let csv = "Name,Age\nTaylor,30\n,\nAbigail,25\nDayle,40\n";
        let excel = Excel::new(config());
        let mut names = Vec::new();
        let mut indices = Vec::new();
        let total = excel
            .import_csv_in_chunks_with_options(
                csv.as_bytes(),
                ImportOptions::new()
                    .skip_empty_rows(true)
                    .start_row(1)
                    .limit(1),
                None,
                |rows| {
                    for row in rows {
                        names.push(row.string_by_heading("Name").unwrap_or("").to_owned());
                        indices.push(row.index);
                    }
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(names, vec!["Abigail"]);
        assert_eq!(indices, vec![3]);
    }

    #[test]
    fn rows_as_collecting_reports_failures() {
        struct StrictUser {
            name: String,
        }

        impl FromExcelRow for StrictUser {
            fn from_row(row: Row<'_>) -> Result<Self, ExcelError> {
                let name = row
                    .string_by_heading("Name")
                    .ok_or_else(|| ExcelError::InvalidRow {
                        row: row.index,
                        message: "missing Name".into(),
                    })?;
                if name.is_empty() {
                    return Err(ExcelError::InvalidRow {
                        row: row.index,
                        message: "empty Name".into(),
                    });
                }
                Ok(Self {
                    name: name.to_owned(),
                })
            }
        }

        let sheet = Spreadsheet::from_rows(
            "Users",
            ["Name"],
            [
                vec![Cell::Text("Taylor".into())],
                vec![Cell::Empty],
                vec![Cell::Text("Abigail".into())],
            ],
        );
        let excel = Excel::new(config());
        let (mapped, failures) =
            excel.rows_as_collecting::<StrictUser>(sheet.first_sheet().unwrap());
        assert_eq!(mapped.len(), 2);
        assert_eq!(mapped[0].name, "Taylor");
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].row, 2);
        assert_eq!(failures[0].message, "missing Name");
    }

    #[test]
    fn file_size_limit_is_enforced() {
        let mut limited = config();
        limited.max_file_bytes = 10;
        let excel = Excel::new(limited);
        let sheet = Spreadsheet::from_rows("S", ["n"], [vec![Cell::Number(1.0)]]);
        let bytes = sheet.to_xlsx_bytes().unwrap();
        assert!(matches!(
            excel.read_xlsx(&bytes),
            Err(ExcelError::FileTooLarge { .. })
        ));
        assert_eq!(excel.max_file_bytes(), 10);
    }
}
