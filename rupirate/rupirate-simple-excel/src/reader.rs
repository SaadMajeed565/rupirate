//! Reading spreadsheets: the [`SimpleExcelReader`] builder, lazy CSV
//! rows, and the low-level read helpers used by [`SimpleExcel`](crate::SimpleExcel).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::error::SimpleExcelError;
use crate::extension_of;
use crate::sheet::Sheet;

/// Limits for reading files from untrusted sources.
///
/// A small zip can expand to a huge sheet, so check the file size before
/// opening it and cap the rows you accept. Both limits are off (`None`)
/// by default; set them when the file comes from outside your control.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadLimits {
    /// Refuse files larger than this many bytes. `None` means no limit.
    pub max_file_bytes: Option<u64>,
    /// Refuse sheets with more rows than this. `None` means no limit.
    /// The header row counts toward the total.
    pub max_rows: Option<usize>,
    /// Refuse zip-based files (XLSX, ODS) whose entries expand to more
    /// than this many bytes in total. `None` means no limit. The size
    /// comes from the zip headers, so a forged header can understate it;
    /// set `max_rows` too. XLS files are not zip-based, so this limit
    /// does not apply to them.
    pub max_uncompressed_bytes: Option<u64>,
}

impl ReadLimits {
    /// Limits with everything off.
    pub fn new() -> Self {
        Self::default()
    }

    /// Refuse files larger than `max` bytes.
    pub fn with_max_file_bytes(mut self, max: u64) -> Self {
        self.max_file_bytes = Some(max);
        self
    }

    /// Refuse sheets with more than `max` rows.
    pub fn with_max_rows(mut self, max: usize) -> Self {
        self.max_rows = Some(max);
        self
    }

    /// Refuse zip-based files whose entries expand to more than `max`
    /// bytes in total.
    pub fn with_max_uncompressed_bytes(mut self, max: u64) -> Self {
        self.max_uncompressed_bytes = Some(max);
        self
    }
}

/// Which sheet to read from a workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SheetSelection {
    /// The first sheet, in workbook order.
    First,
    /// The sheet at this zero-based index.
    Index(usize),
    /// The sheet with this name.
    Name(String),
}

/// A fluent reader for one spreadsheet file.
///
/// This mirrors Spatie's `SimpleExcelReader`: create it for a path, tune
/// the header and sheet options, then call [`get_rows`](Self::get_rows)
/// for the rows as maps, [`get_headers`](Self::get_headers) for the
/// header row, or [`rows_lazy`](Self::rows_lazy) to stream a CSV one row
/// at a time without loading it all.
///
/// ```rust
/// use rupirate_simple_excel::{SimpleExcelReader, SimpleExcelWriter};
///
/// let path = std::env::temp_dir().join("rupirate-simple-excel-doctest.csv");
/// SimpleExcelWriter::create(&path)
///     .add_row(["name", "age"])
///     .add_row(["Ada", "36"])
///     .write()
///     .unwrap();
///
/// let rows = SimpleExcelReader::create(&path)
///     .trim_header_row()
///     .get_rows()
///     .unwrap();
/// assert_eq!(rows[0]["name"], "Ada");
/// let _ = std::fs::remove_file(&path);
/// ```
#[derive(Debug, Clone)]
pub struct SimpleExcelReader {
    path: PathBuf,
    process_header: bool,
    custom_headers: Option<Vec<String>>,
    header_on_row: usize,
    trim_header_row: bool,
    headers_to_snake_case: bool,
    delimiter: u8,
    quote: u8,
    sheet: SheetSelection,
    skip: usize,
    take: Option<usize>,
    limits: ReadLimits,
}

impl SimpleExcelReader {
    /// Create a reader for the file at `path`. The format is detected
    /// from the extension: `.csv`, `.xlsx`, `.xls`, or `.ods`.
    pub fn create(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            process_header: true,
            custom_headers: None,
            header_on_row: 0,
            trim_header_row: false,
            headers_to_snake_case: false,
            delimiter: b',',
            quote: b'"',
            sheet: SheetSelection::First,
            skip: 0,
            take: None,
            limits: ReadLimits::default(),
        }
    }

    /// Treat the file as having no header row. Rows are keyed by column
    /// index (`"0"`, `"1"`, ...) instead of header names.
    pub fn no_header_row(mut self) -> Self {
        self.process_header = false;
        self
    }

    /// Use these headers instead of the ones in the file. The first data
    /// row is the row after the header row, as usual.
    pub fn use_headers<I, S>(mut self, headers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.custom_headers = Some(headers.into_iter().map(Into::into).collect());
        self
    }

    /// Take the header from this zero-based row instead of the first row.
    /// Rows above it are ignored. Has no effect with
    /// [`no_header_row`](Self::no_header_row).
    pub fn header_on_row(mut self, row: usize) -> Self {
        self.header_on_row = row;
        self
    }

    /// Trim surrounding whitespace from each header cell.
    pub fn trim_header_row(mut self) -> Self {
        self.trim_header_row = true;
        self
    }

    /// Convert headers to `snake_case` (`"First Name"` becomes
    /// `"first_name"`).
    pub fn headers_to_snake_case(mut self) -> Self {
        self.headers_to_snake_case = true;
        self
    }

    /// Use this byte as the CSV field delimiter (CSV only).
    pub fn use_delimiter(mut self, delimiter: u8) -> Self {
        self.delimiter = delimiter;
        self
    }

    /// Use this byte as the CSV field enclosure, the quote character
    /// (CSV only).
    pub fn use_field_enclosure(mut self, enclosure: u8) -> Self {
        self.quote = enclosure;
        self
    }

    /// Read the sheet at this zero-based index instead of the first
    /// sheet (workbooks only; ignored for CSV).
    pub fn from_sheet(mut self, index: usize) -> Self {
        self.sheet = SheetSelection::Index(index);
        self
    }

    /// Read the sheet with this name instead of the first sheet
    /// (workbooks only; ignored for CSV).
    pub fn from_sheet_name(mut self, name: impl Into<String>) -> Self {
        self.sheet = SheetSelection::Name(name.into());
        self
    }

    /// Skip this many data rows before the first returned row.
    pub fn skip(mut self, count: usize) -> Self {
        self.skip = count;
        self
    }

    /// Return at most this many data rows.
    pub fn take(mut self, count: usize) -> Self {
        self.take = Some(count);
        self
    }

    /// Apply read limits for untrusted files.
    pub fn with_limits(mut self, limits: ReadLimits) -> Self {
        self.limits = limits;
        self
    }

    /// The headers, as resolved from the file and the options on this
    /// reader. Returns `None` when the file has no header row and no
    /// custom headers were set.
    pub fn get_headers(&self) -> Result<Option<Vec<String>>, SimpleExcelError> {
        let sheet = self.read_raw_sheet()?;
        Ok(split_header(
            &sheet.rows,
            self.process_header,
            &self.custom_headers,
            self.header_on_row,
            self.trim_header_row,
            self.headers_to_snake_case,
        )
        .headers)
    }

    /// All data rows as maps from header name to cell value. When the
    /// file has no header row, the keys are column indexes (`"0"`,
    /// `"1"`, ...). `skip` and `take` apply to the data rows.
    pub fn get_rows(&self) -> Result<Vec<HashMap<String, String>>, SimpleExcelError> {
        let sheet = self.read_raw_sheet()?;
        let split = split_header(
            &sheet.rows,
            self.process_header,
            &self.custom_headers,
            self.header_on_row,
            self.trim_header_row,
            self.headers_to_snake_case,
        );
        let mut data: &[Vec<String>] = if split.data_start <= sheet.rows.len() {
            &sheet.rows[split.data_start..]
        } else {
            &[]
        };
        if self.skip < data.len() {
            data = &data[self.skip..];
        } else {
            data = &[];
        }
        if let Some(take) = self.take {
            if take < data.len() {
                data = &data[..take];
            }
        }
        Ok(maps_from_rows(data, &split.headers))
    }

    /// The names of the sheets in the file, in workbook order. CSV
    /// files always report `["Sheet1"]`.
    pub fn sheet_names(&self) -> Result<Vec<String>, SimpleExcelError> {
        spreadsheet_sheet_names(&self.path)
    }

    /// Stream the rows of a CSV file one at a time, as maps, without
    /// loading the whole file. Only CSV files stream; for workbooks use
    /// [`get_rows`](Self::get_rows), which loads the selected sheet.
    /// The iterator yields [`SimpleExcelError`] if a record fails to
    /// parse or a read limit is hit.
    pub fn rows_lazy(&self) -> Result<CsvRows, SimpleExcelError> {
        if extension_of(&self.path) != "csv" {
            return Err(SimpleExcelError::UnsupportedFormat(
                "rows_lazy streams CSV files only".to_string(),
            ));
        }
        CsvRows::new(self)
    }

    fn read_raw_sheet(&self) -> Result<Sheet, SimpleExcelError> {
        match extension_of(&self.path).as_str() {
            "csv" => read_csv_sheet(&self.path, self.delimiter, self.quote, &self.limits),
            "xlsx" | "xls" | "ods" => read_spreadsheet_sheet(&self.path, &self.sheet, &self.limits),
            _ => Err(SimpleExcelError::UnsupportedFormat(
                self.path.display().to_string(),
            )),
        }
    }
}

/// The outcome of resolving a header row.
struct HeaderSplit {
    /// The resolved headers, or `None` when there is no header row.
    headers: Option<Vec<String>>,
    /// The index of the first data row.
    data_start: usize,
}

fn split_header(
    rows: &[Vec<String>],
    process_header: bool,
    custom_headers: &Option<Vec<String>>,
    header_on_row: usize,
    trim_header_row: bool,
    headers_to_snake_case: bool,
) -> HeaderSplit {
    if !process_header {
        return HeaderSplit {
            headers: custom_headers.clone(),
            data_start: 0,
        };
    }
    if rows.len() <= header_on_row {
        return HeaderSplit {
            headers: custom_headers.clone(),
            data_start: rows.len(),
        };
    }
    let headers = match custom_headers {
        Some(custom) => Some(custom.clone()),
        None => Some(process_header_cells(
            &rows[header_on_row],
            trim_header_row,
            headers_to_snake_case,
        )),
    };
    HeaderSplit {
        headers,
        data_start: header_on_row + 1,
    }
}

fn process_header_cells(
    cells: &[String],
    trim_header_row: bool,
    headers_to_snake_case: bool,
) -> Vec<String> {
    cells
        .iter()
        .map(|cell| {
            let mut cell = cell.as_str();
            let owned;
            if trim_header_row {
                owned = cell.trim().to_string();
                cell = &owned;
            }
            if headers_to_snake_case {
                to_snake_case(cell)
            } else {
                cell.to_string()
            }
        })
        .collect()
}

/// Convert a header to `snake_case`: `"First Name"` becomes
/// `"first_name"`, `"firstName"` becomes `"first_name"`, `"EMAIL"`
/// becomes `"email"`.
pub(crate) fn to_snake_case(value: &str) -> String {
    let mut out = String::new();
    let mut prev_lower_or_digit = false;
    for c in value.chars() {
        if c.is_ascii_alphanumeric() {
            if c.is_ascii_uppercase() {
                if prev_lower_or_digit {
                    out.push('_');
                }
                out.push(c.to_ascii_lowercase());
                prev_lower_or_digit = false;
            } else {
                out.push(c);
                prev_lower_or_digit = true;
            }
        } else {
            if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
            prev_lower_or_digit = false;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn maps_from_rows(
    rows: &[Vec<String>],
    headers: &Option<Vec<String>>,
) -> Vec<HashMap<String, String>> {
    rows.iter()
        .map(|row| {
            let mut map = HashMap::new();
            match headers {
                Some(headers) => {
                    for (i, header) in headers.iter().enumerate() {
                        let value = row.get(i).cloned().unwrap_or_default();
                        map.insert(header.clone(), value);
                    }
                }
                None => {
                    for (i, value) in row.iter().enumerate() {
                        map.insert(i.to_string(), value.clone());
                    }
                }
            }
            map
        })
        .collect()
}

/// A lazy iterator over the data rows of a CSV file, yielded as maps
/// from header name to cell value.
///
/// Created by [`SimpleExcelReader::rows_lazy`]. The header row is read
/// when the iterator is created; data rows are read one at a time as you
/// iterate, so a large file never sits in memory whole. Blank lines are
/// skipped by the CSV parser and do not appear as rows.
pub struct CsvRows {
    reader: csv::Reader<Box<dyn std::io::Read>>,
    headers: Option<Vec<String>>,
    path: String,
    skip: usize,
    skipped: bool,
    remaining: Option<usize>,
    /// Rows read so far, header row included, for the row limit.
    count: usize,
    max_rows: Option<usize>,
    done: bool,
}

impl CsvRows {
    fn new(reader: &SimpleExcelReader) -> Result<Self, SimpleExcelError> {
        check_file_size(&reader.path, &reader.limits)?;
        let file = std::fs::File::open(&reader.path).map_err(|e| SimpleExcelError::Unreadable {
            path: reader.path.display().to_string(),
            source: e,
        })?;
        let mut csv_reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(reader.delimiter)
            .quote(reader.quote)
            .from_reader(Box::new(file) as Box<dyn std::io::Read>);
        let mut count = 0usize;
        let mut record = csv::StringRecord::new();
        if reader.process_header {
            for _ in 0..reader.header_on_row {
                if !csv_reader
                    .read_record(&mut record)
                    .map_err(|e| map_csv_error(e, &reader.path))?
                {
                    return Ok(Self::empty(reader));
                }
                count += 1;
            }
            let headers = if csv_reader
                .read_record(&mut record)
                .map_err(|e| map_csv_error(e, &reader.path))?
            {
                count += 1;
                match &reader.custom_headers {
                    Some(custom) => Some(custom.clone()),
                    None => Some(process_header_cells(
                        &record.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                        reader.trim_header_row,
                        reader.headers_to_snake_case,
                    )),
                }
            } else {
                reader.custom_headers.clone()
            };
            Ok(Self {
                reader: csv_reader,
                headers,
                path: reader.path.display().to_string(),
                skip: reader.skip,
                skipped: false,
                remaining: reader.take,
                count,
                max_rows: reader.limits.max_rows,
                done: false,
            })
        } else {
            Ok(Self {
                reader: csv_reader,
                headers: reader.custom_headers.clone(),
                path: reader.path.display().to_string(),
                skip: reader.skip,
                skipped: false,
                remaining: reader.take,
                count,
                max_rows: reader.limits.max_rows,
                done: false,
            })
        }
    }

    fn empty(reader: &SimpleExcelReader) -> Self {
        Self {
            reader: csv::ReaderBuilder::new()
                .has_headers(false)
                .flexible(true)
                .from_reader(Box::new(std::io::empty()) as Box<dyn std::io::Read>),
            headers: reader.custom_headers.clone(),
            path: reader.path.display().to_string(),
            skip: 0,
            skipped: true,
            remaining: Some(0),
            count: 0,
            max_rows: reader.limits.max_rows,
            done: true,
        }
    }

    /// The resolved headers, or `None` when the file has no header row.
    pub fn headers(&self) -> Option<&[String]> {
        self.headers.as_deref()
    }
}

impl std::fmt::Debug for CsvRows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CsvRows")
            .field("headers", &self.headers)
            .field("path", &self.path)
            .field("count", &self.count)
            .field("done", &self.done)
            .finish_non_exhaustive()
    }
}

impl Iterator for CsvRows {
    type Item = Result<HashMap<String, String>, SimpleExcelError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if !self.skipped {
            self.skipped = true;
            let mut record = csv::StringRecord::new();
            for _ in 0..self.skip {
                match self.reader.read_record(&mut record) {
                    Ok(true) => {
                        self.count += 1;
                    }
                    Ok(false) => {
                        self.done = true;
                        return None;
                    }
                    Err(e) => {
                        self.done = true;
                        return Some(Err(map_csv_error(e, Path::new(&self.path))));
                    }
                }
            }
        }
        if let Some(remaining) = self.remaining {
            if remaining == 0 {
                self.done = true;
                return None;
            }
            self.remaining = Some(remaining - 1);
        }
        let mut record = csv::StringRecord::new();
        match self.reader.read_record(&mut record) {
            Ok(true) => {
                self.count += 1;
                if let Some(max) = self.max_rows {
                    if self.count > max {
                        self.done = true;
                        return Some(Err(SimpleExcelError::TooManyRows {
                            rows: self.count,
                            max,
                        }));
                    }
                }
                let row: Vec<String> = record.iter().map(|s| s.to_string()).collect();
                let mut map = HashMap::new();
                match &self.headers {
                    Some(headers) => {
                        for (i, header) in headers.iter().enumerate() {
                            let value = row.get(i).cloned().unwrap_or_default();
                            map.insert(header.clone(), value);
                        }
                    }
                    None => {
                        for (i, value) in row.iter().enumerate() {
                            map.insert(i.to_string(), value.clone());
                        }
                    }
                }
                Some(Ok(map))
            }
            Ok(false) => {
                self.done = true;
                None
            }
            Err(e) => {
                self.done = true;
                Some(Err(map_csv_error(e, Path::new(&self.path))))
            }
        }
    }
}

fn map_csv_open_error(e: csv::Error, path: &Path) -> SimpleExcelError {
    if e.is_io_error() {
        if let csv::ErrorKind::Io(io_err) = e.into_kind() {
            return SimpleExcelError::Unreadable {
                path: path.display().to_string(),
                source: io_err,
            };
        }
        unreachable!("is_io_error implies the Io kind");
    }
    SimpleExcelError::Csv(e)
}

fn map_csv_error(e: csv::Error, path: &Path) -> SimpleExcelError {
    if e.is_io_error() {
        if let csv::ErrorKind::Io(io_err) = e.into_kind() {
            return SimpleExcelError::Unreadable {
                path: path.display().to_string(),
                source: io_err,
            };
        }
        unreachable!("is_io_error implies the Io kind");
    }
    SimpleExcelError::Csv(e)
}

/// Read a CSV file into a sheet, with the given delimiter, quote
/// character, and limits.
pub(crate) fn read_csv_sheet(
    path: &Path,
    delimiter: u8,
    quote: u8,
    limits: &ReadLimits,
) -> Result<Sheet, SimpleExcelError> {
    check_file_size(path, limits)?;
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .quote(quote)
        .from_path(path)
        .map_err(|e| map_csv_open_error(e, path))?;
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record?;
        rows.push(
            record
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<String>>(),
        );
        if let Some(max) = limits.max_rows {
            if rows.len() > max {
                return Err(SimpleExcelError::TooManyRows {
                    rows: rows.len(),
                    max,
                });
            }
        }
    }
    Ok(Sheet::new("Sheet1", rows))
}

/// Read one sheet from an XLSX, XLS, or ODS workbook.
pub(crate) fn read_spreadsheet_sheet(
    path: &Path,
    sheet: &SheetSelection,
    limits: &ReadLimits,
) -> Result<Sheet, SimpleExcelError> {
    check_file_size(path, limits)?;
    if let Some(max) = limits.max_uncompressed_bytes {
        if matches!(extension_of(path).as_str(), "xlsx" | "ods") {
            check_uncompressed_size(path, max)?;
        }
    }
    // Prove the file opens before handing it to calamine, so a missing
    // or unreadable file reports Unreadable instead of a parse error.
    std::fs::File::open(path).map_err(|e| SimpleExcelError::Unreadable {
        path: path.display().to_string(),
        source: e,
    })?;
    match extension_of(path).as_str() {
        "xlsx" => {
            let workbook: calamine::Xlsx<_> = calamine::open_workbook(path)
                .map_err(|e: calamine::XlsxError| SimpleExcelError::Xlsx(e.into()))?;
            read_from_workbook(workbook, sheet, limits)
        }
        "xls" => {
            let workbook: calamine::Xls<_> = calamine::open_workbook(path)
                .map_err(|e: calamine::XlsError| SimpleExcelError::Xlsx(e.into()))?;
            read_from_workbook(workbook, sheet, limits)
        }
        "ods" => {
            let workbook: calamine::Ods<_> = calamine::open_workbook(path)
                .map_err(|e: calamine::OdsError| SimpleExcelError::Xlsx(e.into()))?;
            read_from_workbook(workbook, sheet, limits)
        }
        _ => Err(SimpleExcelError::UnsupportedFormat(
            path.display().to_string(),
        )),
    }
}

fn read_from_workbook<R, RS>(
    mut workbook: R,
    sheet: &SheetSelection,
    limits: &ReadLimits,
) -> Result<Sheet, SimpleExcelError>
where
    R: calamine::Reader<RS>,
    RS: std::io::Read + std::io::Seek,
    R::Error: Into<calamine::Error>,
{
    let names = workbook.sheet_names();
    let name = match sheet {
        SheetSelection::First => names
            .first()
            .cloned()
            .unwrap_or_else(|| "Sheet1".to_string()),
        SheetSelection::Index(i) => names
            .get(*i)
            .cloned()
            .ok_or_else(|| SimpleExcelError::SheetNotFound(format!("sheet index {i}")))?,
        SheetSelection::Name(name) => {
            if names.iter().any(|n| n == name) {
                name.clone()
            } else {
                return Err(SimpleExcelError::SheetNotFound(name.clone()));
            }
        }
    };
    let range = workbook
        .worksheet_range(&name)
        .map_err(|e| SimpleExcelError::Xlsx(e.into()))?;
    let rows: Vec<Vec<String>> = range
        .rows()
        .map(|row| row.iter().map(|cell| cell.to_string()).collect())
        .collect();
    if let Some(max) = limits.max_rows {
        if rows.len() > max {
            return Err(SimpleExcelError::TooManyRows {
                rows: rows.len(),
                max,
            });
        }
    }
    Ok(Sheet::new(name, rows))
}

/// The sheet names of a file, in workbook order. CSV files report
/// `["Sheet1"]`.
pub(crate) fn spreadsheet_sheet_names(path: &Path) -> Result<Vec<String>, SimpleExcelError> {
    use calamine::Reader;
    match extension_of(path).as_str() {
        "csv" => Ok(vec!["Sheet1".to_string()]),
        "xlsx" | "xls" | "ods" => {
            std::fs::File::open(path).map_err(|e| SimpleExcelError::Unreadable {
                path: path.display().to_string(),
                source: e,
            })?;
            match extension_of(path).as_str() {
                "xlsx" => {
                    let workbook: calamine::Xlsx<_> = calamine::open_workbook(path)
                        .map_err(|e: calamine::XlsxError| SimpleExcelError::Xlsx(e.into()))?;
                    Ok(workbook.sheet_names())
                }
                "xls" => {
                    let workbook: calamine::Xls<_> = calamine::open_workbook(path)
                        .map_err(|e: calamine::XlsError| SimpleExcelError::Xlsx(e.into()))?;
                    Ok(workbook.sheet_names())
                }
                _ => {
                    let workbook: calamine::Ods<_> = calamine::open_workbook(path)
                        .map_err(|e: calamine::OdsError| SimpleExcelError::Xlsx(e.into()))?;
                    Ok(workbook.sheet_names())
                }
            }
        }
        _ => Err(SimpleExcelError::UnsupportedFormat(
            path.display().to_string(),
        )),
    }
}

pub(crate) fn check_file_size(path: &Path, limits: &ReadLimits) -> Result<(), SimpleExcelError> {
    if let Some(max) = limits.max_file_bytes {
        let size = std::fs::metadata(path)
            .map_err(|e| SimpleExcelError::Unreadable {
                path: path.display().to_string(),
                source: e,
            })?
            .len();
        if size > max {
            return Err(SimpleExcelError::FileTooLarge { size, max });
        }
    }
    Ok(())
}

/// Refuse a zip-based file whose entries expand past `max` bytes in
/// total. The sizes come from the zip headers. When the file is not a
/// zip at all, this check passes and calamine reports the real error
/// when it tries to parse it.
fn check_uncompressed_size(path: &Path, max: u64) -> Result<(), SimpleExcelError> {
    let Ok(file) = std::fs::File::open(path) else {
        return Ok(());
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return Ok(());
    };
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            total = total.saturating_add(entry.size());
            if total > max {
                return Err(SimpleExcelError::UncompressedTooLarge { size: total, max });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_case_conversions() {
        assert_eq!(to_snake_case("First Name"), "first_name");
        assert_eq!(to_snake_case("firstName"), "first_name");
        assert_eq!(to_snake_case("EMAIL"), "email");
        assert_eq!(to_snake_case("user_id"), "user_id");
        assert_eq!(to_snake_case("Age"), "age");
        assert_eq!(to_snake_case("a1B"), "a1_b");
        assert_eq!(to_snake_case("  spaced  out "), "spaced_out");
    }

    #[test]
    fn split_header_with_custom_headers_keeps_them() {
        let rows = vec![vec!["a".to_string(), "b".to_string()]];
        let split = split_header(&rows, true, &Some(vec!["x".to_string()]), 0, false, false);
        assert_eq!(split.headers, Some(vec!["x".to_string()]));
        assert_eq!(split.data_start, 1);
    }

    #[test]
    fn split_header_past_the_end_has_no_data() {
        let rows = vec![vec!["a".to_string()]];
        let split = split_header(&rows, true, &None, 5, false, false);
        assert_eq!(split.headers, None);
        assert_eq!(split.data_start, 1);
    }

    #[test]
    fn split_header_on_row_two_skips_the_rows_above() {
        let rows = vec![
            vec!["title".to_string()],
            vec!["note".to_string()],
            vec!["name".to_string(), "age".to_string()],
            vec!["Ada".to_string(), "36".to_string()],
        ];
        let split = split_header(&rows, true, &None, 2, false, false);
        assert_eq!(
            split.headers,
            Some(vec!["name".to_string(), "age".to_string()])
        );
        assert_eq!(split.data_start, 3);
    }
}
