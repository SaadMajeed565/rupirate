//! The fluent reader: [`SpreadsheetReader`] and the lazy CSV/TSV
//! iterator [`CsvRows`].
//!
//! This is the former `simple` module's reader builder, rebuilt on
//! the unified typed model: the builder options (header processing,
//! sheet selection, skip/take, delimiter/enclosure, read limits) are
//! the same, but [`read`](SpreadsheetReader::read) returns a typed
//! [`Spreadsheet`] and the string views
//! ([`get_rows`](SpreadsheetReader::get_rows),
//! [`rows_lazy`](SpreadsheetReader::rows_lazy)) stringify typed
//! cells. There is one read engine per format — calamine for
//! XLSX/XLS, the internal ODS codec for ODS, the `csv` crate for
//! CSV/TSV — and header/skip/take processing is applied once, over
//! the typed sheet.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::ExcelError;
use crate::spreadsheet::{
    check_file_bytes, read_file_capped, validate_csv_options, Cell, Format, ReadLimits, Sheet,
    Spreadsheet,
};

/// Which sheet to read from a workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SheetSelection {
    /// The first sheet, in workbook order.
    First,
    /// The sheet at this zero-based index.
    Index(usize),
    /// The sheet with this name.
    Name(String),
}

/// Where the bytes come from: a file path (format from the
/// extension) or bytes already in memory (format given).
#[derive(Debug, Clone)]
enum Source {
    Path(PathBuf),
    Bytes(Vec<u8>, Format),
}

/// A fluent reader for one spreadsheet file.
///
/// Create it for a path with [`create`](Self::create) (format from
/// the extension: `.csv`, `.tsv`, `.xlsx`, `.xls`, or `.ods`) or for
/// bytes in memory with [`from_bytes`](Self::from_bytes), tune the
/// header and sheet options, then finish with
/// [`read`](Self::read) for the typed sheet,
/// [`get_rows`](Self::get_rows) for rows as maps,
/// [`get_headers`](Self::get_headers) for the header row,
/// [`sheet_names`](Self::sheet_names), or
/// [`rows_lazy`](Self::rows_lazy) to stream a CSV/TSV one row at a
/// time without loading it all.
///
/// ```rust
/// use rupirate_excel::{SpreadsheetReader, SpreadsheetWriter};
///
/// let path = std::env::temp_dir().join("rupirate-excel-doctest.csv");
/// SpreadsheetWriter::create(&path)
///     .add_row(["name", "age"])
///     .add_row(["Ada", "36"])
///     .write()
///     .unwrap();
///
/// let rows = SpreadsheetReader::create(&path)
///     .trim_header_row()
///     .get_rows()
///     .unwrap();
/// assert_eq!(rows[0]["name"], "Ada");
/// let _ = std::fs::remove_file(&path);
/// ```
#[derive(Debug, Clone)]
pub struct SpreadsheetReader {
    source: Source,
    process_header: bool,
    custom_headers: Option<Vec<String>>,
    header_on_row: usize,
    trim_header_row: bool,
    headers_to_snake_case: bool,
    delimiter: Option<u8>,
    quote: u8,
    sheet: SheetSelection,
    skip: usize,
    take: Option<usize>,
    limits: ReadLimits,
}

impl SpreadsheetReader {
    /// Create a reader for the file at `path`. The format is
    /// detected from the extension: `.csv`, `.tsv`, `.xlsx`, `.xls`,
    /// or `.ods`. A missing or unreadable file reports
    /// [`ExcelError::Unreadable`] with the path; an unknown
    /// extension reports [`ExcelError::InvalidFormat`].
    pub fn create(path: impl AsRef<Path>) -> Self {
        Self::with_source(Source::Path(path.as_ref().to_path_buf()))
    }

    /// Create a reader for bytes already in memory, in the given
    /// format. Everything [`create`](Self::create) offers works the
    /// same, including lazy CSV/TSV rows.
    pub fn from_bytes(bytes: Vec<u8>, format: Format) -> Self {
        Self::with_source(Source::Bytes(bytes, format))
    }

    fn with_source(source: Source) -> Self {
        Self {
            source,
            process_header: true,
            custom_headers: None,
            header_on_row: 0,
            trim_header_row: false,
            headers_to_snake_case: false,
            delimiter: None,
            quote: b'"',
            sheet: SheetSelection::First,
            skip: 0,
            take: None,
            limits: ReadLimits::default(),
        }
    }

    /// Treat the file as having no header row. Rows are keyed by
    /// column index (`"0"`, `"1"`, ...) instead of header names, and
    /// [`read`](Self::read) returns a sheet with `has_headers`
    /// false. Custom headers set with
    /// [`use_headers`](Self::use_headers) still apply.
    pub fn no_header_row(mut self) -> Self {
        self.process_header = false;
        self
    }

    /// Use these headers instead of the ones in the file. The first
    /// data row is the row after the header row, as usual (or the
    /// first row, with [`no_header_row`](Self::no_header_row)).
    pub fn use_headers<I, S>(mut self, headers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.custom_headers = Some(headers.into_iter().map(Into::into).collect());
        self
    }

    /// Take the header from this zero-based row instead of the first
    /// row. Rows above it are ignored. Has no effect with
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

    /// Use this byte as the CSV/TSV field delimiter. The default is
    /// `,` for CSV and a tab for TSV.
    pub fn use_delimiter(mut self, delimiter: u8) -> Self {
        self.delimiter = Some(delimiter);
        self
    }

    /// Use this byte as the CSV/TSV field enclosure, the quote
    /// character.
    pub fn use_field_enclosure(mut self, enclosure: u8) -> Self {
        self.quote = enclosure;
        self
    }

    /// Read the sheet at this zero-based index instead of the first
    /// sheet (workbooks only; ignored for CSV/TSV). A missing index
    /// is [`ExcelError::NoSuchSheet`].
    pub fn from_sheet(mut self, index: usize) -> Self {
        self.sheet = SheetSelection::Index(index);
        self
    }

    /// Read the sheet with this name instead of the first sheet
    /// (workbooks only; ignored for CSV/TSV). A missing name is
    /// [`ExcelError::NoSuchSheet`].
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

    /// Apply read limits for untrusted files. The limits apply to
    /// the whole workbook, not just the selected sheet, and to
    /// [`sheet_names`](Self::sheet_names) and the lazy iterator too.
    pub fn with_limits(mut self, limits: ReadLimits) -> Self {
        self.limits = limits;
        self
    }

    /// The format this reader will parse, or `None` when a path's
    /// extension is not one this crate handles.
    fn format(&self) -> Result<Format, ExcelError> {
        match &self.source {
            Source::Bytes(_, format) => Ok(*format),
            Source::Path(path) => {
                let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                Format::from_extension(extension).ok_or_else(|| {
                    ExcelError::InvalidFormat(format!(
                        "don't know how to read {}: use a .csv, .tsv, .xlsx, .xls, or .ods file",
                        path.display()
                    ))
                })
            }
        }
    }

    fn delimiter(&self, format: Format) -> u8 {
        self.delimiter.unwrap_or(match format {
            Format::Tsv => b'\t',
            _ => b',',
        })
    }

    /// The input bytes, with the file-size limit enforced on the
    /// read stream itself, so a file that grows after any stat
    /// check is still refused without being loaded whole.
    fn load_bytes(&self) -> Result<Vec<u8>, ExcelError> {
        match &self.source {
            Source::Bytes(bytes, _) => {
                check_file_bytes(bytes.len(), self.limits)?;
                Ok(bytes.clone())
            }
            Source::Path(path) => read_file_capped(path, self.limits),
        }
    }

    /// Read the whole workbook raw (no header processing), then
    /// return the selected sheet. CSV/TSV have one sheet, named
    /// `"Sheet1"`, and sheet selection is ignored for them.
    fn read_raw_sheet(&self) -> Result<Sheet, ExcelError> {
        let format = self.format()?;
        let bytes = self.load_bytes()?;
        let spreadsheet = match format {
            Format::Csv | Format::Tsv => Spreadsheet::from_csv_bytes_with_options(
                &bytes,
                self.delimiter(format),
                self.quote,
                false,
                self.limits,
            )?,
            _ => Spreadsheet::from_bytes_with_limits(&bytes, format, false, self.limits)?,
        };
        let sheet = match &self.sheet {
            SheetSelection::First => spreadsheet
                .sheets
                .into_iter()
                .next()
                .unwrap_or_else(|| Sheet::new("Sheet1")),
            SheetSelection::Index(index) => spreadsheet
                .sheets
                .into_iter()
                .nth(*index)
                .ok_or_else(|| ExcelError::NoSuchSheet(format!("sheet index {index}")))?,
            SheetSelection::Name(name) => spreadsheet
                .sheets
                .into_iter()
                .find(|sheet| &sheet.name == name)
                .ok_or_else(|| ExcelError::NoSuchSheet(name.clone()))?,
        };
        Ok(sheet)
    }

    fn header_split(&self, sheet: &Sheet) -> HeaderSplit {
        split_header(
            &sheet.string_rows(),
            self.process_header,
            &self.custom_headers,
            self.header_on_row,
            self.trim_header_row,
            self.headers_to_snake_case,
        )
    }

    /// Read the selected sheet as a typed [`Spreadsheet`] holding
    /// that one sheet, with the header options, `skip`, and `take`
    /// applied: the resolved header row (trimmed, snake_cased, or
    /// custom) becomes row 0 with `has_headers` true, followed by
    /// the data rows. With [`no_header_row`](Self::no_header_row)
    /// and no custom headers, every row is a data row and
    /// `has_headers` is false. For every sheet at once, use
    /// [`Excel::read`](crate::Excel::read) or
    /// [`Spreadsheet::from_bytes`].
    pub fn read(&self) -> Result<Spreadsheet, ExcelError> {
        let sheet = self.read_raw_sheet()?;
        let split = self.header_split(&sheet);
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        if let Some(headers) = &split.headers {
            rows.push(headers.iter().cloned().map(Cell::Text).collect());
        }
        let data: &[Vec<Cell>] = if split.data_start <= sheet.rows.len() {
            &sheet.rows[split.data_start..]
        } else {
            &[]
        };
        rows.extend(
            data.iter()
                .skip(self.skip)
                .take(self.take.unwrap_or(usize::MAX))
                .cloned(),
        );
        let mut out = Sheet::with_rows(sheet.name, rows, split.headers.is_some());
        out.column_widths = sheet.column_widths;
        Ok(Spreadsheet {
            sheets: vec![out],
            properties: None,
        })
    }

    /// The headers, as resolved from the file and the options on
    /// this reader. Returns `None` when the file has no header row
    /// and no custom headers were set.
    pub fn get_headers(&self) -> Result<Option<Vec<String>>, ExcelError> {
        let sheet = self.read_raw_sheet()?;
        Ok(self.header_split(&sheet).headers)
    }

    /// All data rows as maps from header name to cell value (values
    /// stringified: numbers without a trailing `.0`, booleans as
    /// `true`/`false`, dates as their serial, formulas as the
    /// formula text). When the file has no header row, the keys are
    /// column indexes (`"0"`, `"1"`, ...). `skip` and `take` apply
    /// to the data rows. When a header repeats, the last column
    /// with that name wins.
    pub fn get_rows(&self) -> Result<Vec<HashMap<String, String>>, ExcelError> {
        let sheet = self.read_raw_sheet()?;
        let split = self.header_split(&sheet);
        let string_rows = sheet.string_rows();
        let mut data: &[Vec<String>] = if split.data_start <= string_rows.len() {
            &string_rows[split.data_start..]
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

    /// The names of the sheets in the file, in workbook order.
    /// CSV/TSV files always report `["Sheet1"]`. The file-size,
    /// uncompressed-size, and sheet-count limits apply.
    pub fn sheet_names(&self) -> Result<Vec<String>, ExcelError> {
        let format = self.format()?;
        let bytes = self.load_bytes()?;
        Spreadsheet::sheet_names_in_bytes(&bytes, format, self.limits)
    }

    /// Stream the rows of a CSV/TSV file one at a time, as maps,
    /// without loading the whole file. Only CSV/TSV stream; for
    /// workbooks use [`get_rows`](Self::get_rows), which loads the
    /// selected sheet. The iterator yields [`ExcelError`] if a
    /// record fails to parse or a read limit is hit, and stopping
    /// early never reads the rest of the file.
    pub fn rows_lazy(&self) -> Result<CsvRows, ExcelError> {
        let format = self.format()?;
        if !matches!(format, Format::Csv | Format::Tsv) {
            return Err(ExcelError::InvalidFormat(
                "rows_lazy streams CSV and TSV files only".to_string(),
            ));
        }
        CsvRows::new(self, format)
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
            // A byte order mark rides on the first header cell of a
            // BOM-marked CSV; it is never part of the name.
            let cell = cell.strip_prefix('\u{feff}').unwrap_or(cell);
            let mut cell = cell;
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

/// A lazy iterator over the data rows of a CSV/TSV file, yielded as
/// maps from header name to cell value.
///
/// Created by [`SpreadsheetReader::rows_lazy`]. The header row is
/// read when the iterator is created; data rows are read one at a
/// time as you iterate, so a large file never sits in memory whole.
/// Blank lines are skipped by the CSV parser and do not appear as
/// rows. `skip`, `take`, and the read limits are enforced while
/// streaming.
pub struct CsvRows {
    reader: csv::Reader<Box<dyn Read>>,
    headers: Option<Vec<String>>,
    path: String,
    skip: usize,
    skipped: bool,
    remaining: Option<usize>,
    /// Rows read so far, header row included, for the row limit.
    count: usize,
    limits: ReadLimits,
    total_cells: usize,
    /// Whether the next record is the file's first (for BOM
    /// stripping when there is no header row).
    first_record: bool,
    done: bool,
}

impl CsvRows {
    fn new(reader: &SpreadsheetReader, format: Format) -> Result<Self, ExcelError> {
        let delimiter = reader.delimiter(format);
        validate_csv_options(delimiter, reader.quote)?;
        let (source, path): (Box<dyn Read>, String) = match &reader.source {
            Source::Bytes(bytes, _) => {
                check_file_bytes(bytes.len(), reader.limits)?;
                (
                    Box::new(std::io::Cursor::new(bytes.clone())),
                    "<bytes>".to_string(),
                )
            }
            Source::Path(path) => {
                let file = std::fs::File::open(path).map_err(|e| ExcelError::Unreadable {
                    path: path.display().to_string(),
                    source: e,
                })?;
                (Box::new(file), path.display().to_string())
            }
        };
        // Enforce max_file_bytes on the stream: a stat check at
        // creation cannot see a file that grows (or a FIFO) while
        // rows are being pulled.
        let source: Box<dyn Read> = if reader.limits.max_file_bytes > 0 {
            Box::new(ByteLimitReader {
                inner: source,
                remaining: reader.limits.max_file_bytes as u64,
                limit: reader.limits.max_file_bytes,
            })
        } else {
            source
        };
        let csv_reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(delimiter)
            .quote(reader.quote)
            .from_reader(source);
        let mut rows = Self {
            reader: csv_reader,
            headers: None,
            path,
            skip: reader.skip,
            skipped: false,
            remaining: reader.take,
            count: 0,
            limits: reader.limits,
            total_cells: 0,
            first_record: true,
            done: false,
        };
        if reader.process_header {
            let mut record = csv::StringRecord::new();
            for _ in 0..reader.header_on_row {
                if !rows.read_record(&mut record)? {
                    rows.headers = reader.custom_headers.clone();
                    rows.done = true;
                    return Ok(rows);
                }
            }
            if rows.read_record(&mut record)? {
                // The header row is bound by the column/cell limits
                // too: a hostile header must not slip past them.
                rows.check_row_shape(record.len())?;
                rows.headers = match &reader.custom_headers {
                    Some(custom) => Some(custom.clone()),
                    None => Some(process_header_cells(
                        &record.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                        reader.trim_header_row,
                        reader.headers_to_snake_case,
                    )),
                };
            } else {
                rows.headers = reader.custom_headers.clone();
            }
            rows.first_record = false;
        } else {
            rows.headers = reader.custom_headers.clone();
        }
        Ok(rows)
    }

    /// The resolved headers, or `None` when the file has no header
    /// row.
    pub fn headers(&self) -> Option<&[String]> {
        self.headers.as_deref()
    }

    /// Read one record, enforcing the row limit. `Ok(false)` at end
    /// of file.
    fn read_record(&mut self, record: &mut csv::StringRecord) -> Result<bool, ExcelError> {
        match self.reader.read_record(record) {
            Ok(true) => {
                self.count += 1;
                if self.limits.max_rows > 0 && self.count > self.limits.max_rows {
                    return Err(ExcelError::TooManyRows {
                        rows: self.count,
                        max: self.limits.max_rows,
                    });
                }
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(e) => Err(map_csv_error(e, &self.path)),
        }
    }

    fn check_row_shape(&mut self, columns: usize) -> Result<(), ExcelError> {
        if self.limits.max_columns > 0 && columns > self.limits.max_columns {
            return Err(ExcelError::TooManyColumns {
                columns,
                max: self.limits.max_columns,
            });
        }
        self.total_cells = self.total_cells.saturating_add(columns);
        if self.limits.max_cells > 0 && self.total_cells > self.limits.max_cells {
            return Err(ExcelError::TooManyCells {
                cells: self.total_cells,
                max: self.limits.max_cells,
            });
        }
        Ok(())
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
    type Item = Result<HashMap<String, String>, ExcelError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        // take(0) must not still walk the skip rows.
        if self.remaining == Some(0) {
            self.done = true;
            return None;
        }
        if !self.skipped {
            self.skipped = true;
            let mut record = csv::StringRecord::new();
            for _ in 0..self.skip {
                match self.read_record(&mut record) {
                    Ok(true) => {}
                    Ok(false) => {
                        self.done = true;
                        return None;
                    }
                    Err(e) => {
                        self.done = true;
                        return Some(Err(e));
                    }
                }
            }
            if self.skip > 0 {
                self.first_record = false;
            }
        }
        if let Some(remaining) = self.remaining {
            self.remaining = Some(remaining - 1);
        }
        let mut record = csv::StringRecord::new();
        match self.read_record(&mut record) {
            Ok(true) => {
                if let Err(e) = self.check_row_shape(record.len()) {
                    self.done = true;
                    return Some(Err(e));
                }
                let mut row: Vec<String> = record.iter().map(|s| s.to_string()).collect();
                if self.first_record {
                    self.first_record = false;
                    if let Some(first) = row.first_mut() {
                        if let Some(stripped) = first.strip_prefix('\u{feff}') {
                            *first = stripped.to_string();
                        }
                    }
                }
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
                Some(Err(e))
            }
        }
    }
}

/// Marker prefix for the byte-limit reader's io error, so
/// `map_csv_error` can surface it as `FileTooLarge`, not a generic
/// unreadable-file error.
const BYTE_LIMIT_MARKER: &str = "rupirate-excel: file byte limit exceeded:";

/// A reader that fails once more than `limit` bytes have been
/// pulled through it.
struct ByteLimitReader {
    inner: Box<dyn Read>,
    remaining: u64,
    limit: usize,
}

impl Read for ByteLimitReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.remaining == 0 {
            // At the limit: one more byte means the input is over.
            let mut probe = [0u8; 1];
            return match self.inner.read(&mut probe)? {
                0 => Ok(0),
                _ => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{BYTE_LIMIT_MARKER}{}", self.limit),
                )),
            };
        }
        let cap = usize::try_from(self.remaining).unwrap_or(usize::MAX);
        let take = buf.len().min(cap);
        let n = self.inner.read(&mut buf[..take])?;
        self.remaining -= n as u64;
        Ok(n)
    }
}

fn map_csv_error(e: csv::Error, path: &str) -> ExcelError {
    if e.is_io_error() {
        if let csv::ErrorKind::Io(io_err) = e.into_kind() {
            if let Some(limit) = io_err
                .to_string()
                .strip_prefix(BYTE_LIMIT_MARKER)
                .and_then(|rest| rest.trim().parse::<usize>().ok())
            {
                return ExcelError::FileTooLarge {
                    size: limit.saturating_add(1),
                    max: limit,
                };
            }
            return ExcelError::Unreadable {
                path: path.to_string(),
                source: io_err,
            };
        }
        unreachable!("is_io_error implies the Io kind");
    }
    ExcelError::Csv(e)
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
