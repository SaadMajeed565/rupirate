//! The spreadsheet model: [`Cell`], [`Row`], [`Sheet`], [`Spreadsheet`].
//!
//! Framework-free: nothing here knows about Laravel, so it is usable
//! from any Rust code and trivially unit-testable.

use std::io::Cursor;
use std::rc::Rc;

use calamine::{Data, Ods, Reader, Xls, Xlsx};

use crate::error::ExcelError;

/// A spreadsheet format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Excel 2007+ (`.xlsx`).
    Xlsx,
    /// Excel 97-2003 (`.xls`).
    Xls,
    /// OpenDocument spreadsheet (`.ods`).
    Ods,
    /// Comma-separated values (`.csv`).
    Csv,
    /// Tab-separated values (`.tsv`).
    Tsv,
}

impl Format {
    /// Guess the format from a file extension (`xlsx`, `xls`, `ods`,
    /// `csv`, `tsv`), with or without a leading dot, or `None`.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "xlsx" => Some(Self::Xlsx),
            "xls" => Some(Self::Xls),
            "ods" => Some(Self::Ods),
            "csv" => Some(Self::Csv),
            "tsv" => Some(Self::Tsv),
            _ => None,
        }
    }
}

/// One cell of a spreadsheet.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// No value.
    Empty,
    /// Text.
    Text(String),
    /// A number. Integers read from XLSX arrive as floats; use
    /// [`as_i64`](Self::as_i64) when you need an integer.
    Number(f64),
    /// `TRUE` / `FALSE`.
    Bool(bool),
    /// An Excel date/time serial number (days since 1899-12-30, with the
    /// time as the fractional part). Kept as the raw serial so no
    /// information is lost; convert it with
    /// [`as_date_parts`](Self::as_date_parts) or
    /// [`excel_serial_to_date_parts`].
    DateTime(f64),
    /// A formula, written as-is (for example `"=SUM(A1:A3)"`). Only
    /// written, never evaluated: readers return the file's cached value
    /// for a formula cell, not the formula text. Build the formula
    /// string yourself; nothing in it is sanitized, so never put
    /// untrusted input in one.
    Formula(String),
}

impl Cell {
    /// The cell as text, or `None` for [`Cell::Empty`]. Numbers render
    /// without a trailing `.0` when they are whole.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Cell::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The cell as a string: text as-is, numbers without a trailing
    /// `.0` when whole, booleans as `true`/`false`, dates as their
    /// serial, formulas as the formula text, empty as `""`.
    pub fn to_string_value(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Text(text) => text.clone(),
            Cell::Number(number) => format_number(*number),
            Cell::Bool(value) => value.to_string(),
            Cell::DateTime(serial) => format_number(*serial),
            Cell::Formula(formula) => formula.clone(),
        }
    }

    /// The cell as a number: numbers as-is, text parsed as a number,
    /// booleans as `1`/`0`, dates as their serial. `None` otherwise.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Cell::Number(number) => Some(*number),
            Cell::Text(text) => text.trim().parse().ok(),
            Cell::Bool(value) => Some(if *value { 1.0 } else { 0.0 }),
            Cell::DateTime(serial) => Some(*serial),
            Cell::Empty | Cell::Formula(_) => None,
        }
    }

    /// The cell as an integer: whole numbers, text parsed as an integer,
    /// booleans as `1`/`0`. `None` for fractions and non-numbers.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Cell::Number(number) if number.fract() == 0.0 => Some(*number as i64),
            Cell::Text(text) => text.trim().parse().ok(),
            Cell::Bool(value) => Some(if *value { 1 } else { 0 }),
            _ => None,
        }
    }

    /// The cell as a boolean: booleans as-is, `1`/`0`, and the text
    /// `true`/`false`/`yes`/`no` (case-insensitive).
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Cell::Bool(value) => Some(*value),
            Cell::Number(number) if *number == 1.0 => Some(true),
            Cell::Number(number) if *number == 0.0 => Some(false),
            Cell::Text(text) => match text.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "1" => Some(true),
                "false" | "no" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether the cell holds no value: [`Cell::Empty`], or text that
    /// is empty.
    pub fn is_empty(&self) -> bool {
        match self {
            Cell::Empty => true,
            Cell::Text(text) => text.is_empty(),
            _ => false,
        }
    }

    /// The cell as a calendar date and time, `(year, month, day, hour,
    /// minute, second)`, for [`Cell::DateTime`] cells. `None` for other
    /// cells and for serials outside the Excel date range 0 to 2958465
    /// (1899-12-31 to 9999-12-31). Serial 60 reads as 1900-02-28: Excel
    /// wrongly treats 1900 as a leap year, so its serial 60 means the
    /// nonexistent 1900-02-29; this conversion follows the real calendar.
    pub fn as_date_parts(&self) -> Option<(i32, u32, u32, u32, u32, u32)> {
        match self {
            Cell::DateTime(serial) => excel_serial_to_date_parts(*serial),
            _ => None,
        }
    }
}

/// Convert an Excel date serial number to `(year, month, day, hour,
/// minute, second)`. Serial 0 is 1899-12-31 00:00:00 ("January 0,
/// 1900"); the fractional part is the time of day. Returns `None` for
/// negative, non-finite, or out-of-range serials (above 2958465,
/// 9999-12-31). Serial 60 converts to 1900-02-28; see
/// [`Cell::as_date_parts`] for why.
pub fn excel_serial_to_date_parts(serial: f64) -> Option<(i32, u32, u32, u32, u32, u32)> {
    if !serial.is_finite() || serial < 0.0 || serial > 2_958_465.0 {
        return None;
    }
    let mut days = serial.floor() as i64;
    let mut seconds = ((serial - days as f64) * 86_400.0).round() as i64;
    if seconds >= 86_400 {
        seconds -= 86_400;
        days += 1;
    }
    // Excel's serial 1 is 1900-01-01, one day later than "days since
    // 1899-12-30" would give, because serial 60 is the nonexistent
    // 1900-02-29. Serials below 60 shift one day forward; serial 60
    // itself lands on the real 1900-02-28; serials above 60 are
    // unaffected.
    if serial < 60.0 {
        days += 1;
    }
    // Days since 1899-12-30 to days since 1970-01-01: 25569 days apart.
    let days_since_epoch = days - 25_569;
    // Howard Hinnant's civil-from-days algorithm.
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let (hour, minute, second) = (
        (seconds / 3_600) as u32,
        ((seconds % 3_600) / 60) as u32,
        (seconds % 60) as u32,
    );
    Some((y as i32, m, d, hour, minute, second))
}

impl From<&Data> for Cell {
    fn from(value: &Data) -> Self {
        match value {
            Data::Empty => Cell::Empty,
            Data::String(text) => Cell::Text(text.clone()),
            Data::Float(number) => Cell::Number(*number),
            Data::Int(number) => Cell::Number(*number as f64),
            Data::Bool(value) => Cell::Bool(*value),
            Data::DateTime(datetime) => Cell::DateTime(datetime.as_f64()),
            Data::DateTimeIso(text) => Cell::Text(text.clone()),
            Data::DurationIso(text) => Cell::Text(text.clone()),
            Data::Error(_) => Cell::Empty,
        }
    }
}

impl From<String> for Cell {
    fn from(value: String) -> Self {
        Cell::Text(value)
    }
}

impl From<&str> for Cell {
    fn from(value: &str) -> Self {
        Cell::Text(value.to_owned())
    }
}

impl From<f64> for Cell {
    fn from(value: f64) -> Self {
        Cell::Number(value)
    }
}

impl From<i64> for Cell {
    fn from(value: i64) -> Self {
        Cell::Number(value as f64)
    }
}

impl From<bool> for Cell {
    fn from(value: bool) -> Self {
        Cell::Bool(value)
    }
}

fn format_number(number: f64) -> String {
    if number.fract() == 0.0 && number.abs() < 1e15 {
        format!("{}", number as i64)
    } else {
        format!("{number}")
    }
}

/// One row of a sheet, borrowed, with its headings attached so columns
/// can be read by name. The headings are shared between a sheet's rows,
/// so cloning a row is cheap.
#[derive(Debug, Clone)]
pub struct Row<'a> {
    /// The row's cells.
    pub cells: &'a [Cell],
    /// The sheet's headings (the first row, stringified), or empty when
    /// the sheet has no header row.
    pub headings: Rc<Vec<String>>,
    /// The row's 0-based index in the sheet, headings included.
    pub index: usize,
}

impl<'a> Row<'a> {
    /// The cell at column `index`, or `None` past the end of the row.
    pub fn cell(&self, index: usize) -> Option<&'a Cell> {
        self.cells.get(index)
    }

    /// The cell under heading `name`, or `None` when the sheet has no
    /// such heading or the row is too short. When headings repeat, the
    /// first match wins.
    pub fn by_heading(&self, name: &str) -> Option<&'a Cell> {
        let index = self.headings.iter().position(|heading| heading == name)?;
        self.cells.get(index)
    }

    /// The cell at column `index` as text.
    pub fn string(&self, index: usize) -> Option<&'a str> {
        self.cell(index).and_then(Cell::as_str)
    }

    /// The cell under heading `name` as text.
    pub fn string_by_heading(&self, name: &str) -> Option<&'a str> {
        self.by_heading(name).and_then(Cell::as_str)
    }

    /// Whether every cell is empty.
    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(Cell::is_empty)
    }
}

/// One sheet of a spreadsheet: a name and a grid of cells.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    /// The sheet's name.
    pub name: String,
    /// Rows of cells. Row 0 is the header row when [`has_headers`](Self::has_headers) is true.
    pub rows: Vec<Vec<Cell>>,
    /// Whether row 0 holds headings. True for sheets read from a file
    /// with headers; set it yourself for sheets you build.
    pub has_headers: bool,
    /// Column widths in characters, as `(column, width)` pairs. Applied
    /// on XLSX export; ignored for CSV.
    pub column_widths: Vec<(u16, f64)>,
    /// Whether the header row is written bold on XLSX export.
    pub bold_header: bool,
    /// Freeze panes at `(row, column)`: rows above and columns left of
    /// the cell stay visible while scrolling. Applied on XLSX export.
    pub freeze_panes: Option<(u32, u16)>,
}

impl Sheet {
    /// An empty sheet.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            rows: Vec::new(),
            has_headers: false,
            column_widths: Vec::new(),
            bold_header: false,
            freeze_panes: None,
        }
    }

    /// A sheet from raw rows.
    pub fn with_rows(name: impl Into<String>, rows: Vec<Vec<Cell>>, has_headers: bool) -> Self {
        Self {
            name: name.into(),
            rows,
            has_headers,
            column_widths: Vec::new(),
            bold_header: false,
            freeze_panes: None,
        }
    }

    /// Set a column's width in characters (XLSX export only). Returns
    /// `self` so calls chain.
    pub fn set_column_width(mut self, column: usize, width: f64) -> Self {
        let column = column as u16;
        if let Some(entry) = self.column_widths.iter_mut().find(|(c, _)| *c == column) {
            entry.1 = width;
        } else {
            self.column_widths.push((column, width));
        }
        self
    }

    /// Write the header row bold on XLSX export. Returns `self` so
    /// calls chain.
    pub fn set_bold_header(mut self, bold: bool) -> Self {
        self.bold_header = bold;
        self
    }

    /// Freeze panes at `(row, column)` on XLSX export: rows above and
    /// columns left of the cell stay visible while scrolling. Returns
    /// `self` so calls chain.
    pub fn freeze_panes(mut self, row: u32, column: u16) -> Self {
        self.freeze_panes = Some((row, column));
        self
    }

    /// Freeze the header row on XLSX export. Returns `self` so calls
    /// chain.
    pub fn freeze_header_row(self) -> Self {
        self.freeze_panes(1, 0)
    }

    /// The headings: row 0 stringified, or empty when the sheet has no
    /// header row.
    pub fn headings(&self) -> Vec<String> {
        if !self.has_headers {
            return Vec::new();
        }
        self.rows
            .first()
            .map(|row| row.iter().map(Cell::to_string_value).collect())
            .unwrap_or_default()
    }

    /// The data rows: every row except the header row when
    /// [`has_headers`](Self::has_headers) is true, else every row.
    pub fn data_rows(&self) -> &[Vec<Cell>] {
        if self.has_headers && !self.rows.is_empty() {
            &self.rows[1..]
        } else {
            &self.rows[..]
        }
    }

    /// Every row as a [`Row`] with headings attached (header row
    /// included, at index 0).
    pub fn rows(&self) -> Vec<Row<'_>> {
        let headings = Rc::new(self.headings());
        self.rows
            .iter()
            .enumerate()
            .map(|(index, cells)| Row {
                cells,
                headings: headings.clone(),
                index,
            })
            .collect()
    }

    /// Every data row as a [`Row`] with headings attached.
    pub fn data(&self) -> Vec<Row<'_>> {
        let headings = Rc::new(self.headings());
        self.data_rows()
            .iter()
            .enumerate()
            .map(|(offset, cells)| Row {
                cells,
                headings: headings.clone(),
                index: offset + usize::from(self.has_headers),
            })
            .collect()
    }

    /// The cell at row `row`, column `col`.
    pub fn get(&self, row: usize, col: usize) -> Option<&Cell> {
        self.rows.get(row)?.get(col)
    }

    /// Number of rows, headings included.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Number of columns in the widest row.
    pub fn column_count(&self) -> usize {
        self.rows.iter().map(Vec::len).max().unwrap_or(0)
    }
}

/// Document properties written into an exported XLSX file (title,
/// author, and the rest show up in the file's properties dialog).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentProperties {
    /// The document title.
    pub title: String,
    /// The document subject.
    pub subject: String,
    /// The document author.
    pub author: String,
    /// The company.
    pub company: String,
    /// The document category.
    pub category: String,
    /// Keywords, comma-separated.
    pub keywords: String,
    /// A comment about the document.
    pub comment: String,
}

impl DocumentProperties {
    /// An empty set of properties.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the title. Returns `self` so calls chain.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Set the author. Returns `self` so calls chain.
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = author.into();
        self
    }

    /// Set the company. Returns `self` so calls chain.
    pub fn company(mut self, company: impl Into<String>) -> Self {
        self.company = company.into();
        self
    }
}

/// A whole spreadsheet: one or more named sheets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spreadsheet {
    /// The sheets, in file order.
    pub sheets: Vec<Sheet>,
    /// Document properties written on XLSX export, if set.
    pub properties: Option<DocumentProperties>,
}

fn check_row_limit(rows: usize, max_rows: usize) -> Result<(), ExcelError> {
    if max_rows > 0 && rows > max_rows {
        return Err(ExcelError::TooManyRows {
            rows,
            max: max_rows,
        });
    }
    Ok(())
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

impl Spreadsheet {
    /// An empty spreadsheet.
    pub fn new() -> Self {
        Self {
            sheets: Vec::new(),
            properties: None,
        }
    }

    /// Add a sheet. Returns `self` so calls chain.
    pub fn add_sheet(mut self, sheet: Sheet) -> Self {
        self.sheets.push(sheet);
        self
    }

    /// Set the document properties written on XLSX export. Returns
    /// `self` so calls chain.
    pub fn set_properties(mut self, properties: DocumentProperties) -> Self {
        self.properties = Some(properties);
        self
    }

    /// Read an XLSX file from bytes. When `has_headers` is true, the
    /// first row of each sheet becomes its headings.
    pub fn from_xlsx_bytes(bytes: &[u8], has_headers: bool) -> Result<Self, ExcelError> {
        Self::from_xlsx_bytes_with_limits(bytes, has_headers, 0)
    }

    /// Read an XLSX file from bytes, refusing any sheet with more than
    /// `max_rows` rows (`0` means no limit). Use this for files from
    /// untrusted sources: a small zip can expand to a huge sheet.
    pub fn from_xlsx_bytes_with_limits(
        bytes: &[u8],
        has_headers: bool,
        max_rows: usize,
    ) -> Result<Self, ExcelError> {
        let mut workbook: Xlsx<Cursor<&[u8]>> = Xlsx::new(Cursor::new(bytes))?;
        let mut sheets = Vec::new();
        for (name, range) in workbook.worksheets() {
            let rows = range
                .rows()
                .map(|row| row.iter().map(Cell::from).collect())
                .collect::<Vec<Vec<Cell>>>();
            check_row_limit(rows.len(), max_rows)?;
            sheets.push(Sheet::with_rows(name, rows, has_headers));
        }
        Ok(Self {
            sheets,
            properties: None,
        })
    }

    /// Read a legacy Excel 97-2003 (`.xls`) file from bytes. When
    /// `has_headers` is true, the first row of each sheet becomes its
    /// headings.
    pub fn from_xls_bytes(bytes: &[u8], has_headers: bool) -> Result<Self, ExcelError> {
        Self::from_xls_bytes_with_limits(bytes, has_headers, 0)
    }

    /// Read a legacy `.xls` file from bytes, refusing any sheet with
    /// more than `max_rows` rows (`0` means no limit).
    pub fn from_xls_bytes_with_limits(
        bytes: &[u8],
        has_headers: bool,
        max_rows: usize,
    ) -> Result<Self, ExcelError> {
        let mut workbook: Xls<Cursor<&[u8]>> =
            Xls::new(Cursor::new(bytes)).map_err(calamine::Error::Xls)?;
        let mut sheets = Vec::new();
        for (name, range) in workbook.worksheets() {
            let rows = range
                .rows()
                .map(|row| row.iter().map(Cell::from).collect())
                .collect::<Vec<Vec<Cell>>>();
            check_row_limit(rows.len(), max_rows)?;
            sheets.push(Sheet::with_rows(name, rows, has_headers));
        }
        Ok(Self {
            sheets,
            properties: None,
        })
    }

    /// Read an OpenDocument (`.ods`) file from bytes. When `has_headers`
    /// is true, the first row of each sheet becomes its headings.
    pub fn from_ods_bytes(bytes: &[u8], has_headers: bool) -> Result<Self, ExcelError> {
        Self::from_ods_bytes_with_limits(bytes, has_headers, 0)
    }

    /// Read an `.ods` file from bytes, refusing any sheet with more
    /// than `max_rows` rows (`0` means no limit).
    pub fn from_ods_bytes_with_limits(
        bytes: &[u8],
        has_headers: bool,
        max_rows: usize,
    ) -> Result<Self, ExcelError> {
        let mut workbook: Ods<Cursor<&[u8]>> =
            Ods::new(Cursor::new(bytes)).map_err(calamine::Error::Ods)?;
        let mut sheets = Vec::new();
        for (name, range) in workbook.worksheets() {
            let rows = range
                .rows()
                .map(|row| row.iter().map(Cell::from).collect())
                .collect::<Vec<Vec<Cell>>>();
            check_row_limit(rows.len(), max_rows)?;
            sheets.push(Sheet::with_rows(name, rows, has_headers));
        }
        Ok(Self {
            sheets,
            properties: None,
        })
    }

    /// Read a CSV file from bytes. `delimiter` is one byte (`,` by
    /// default); when `has_headers` is true, the first record becomes
    /// the sheet's headings. A leading UTF-8 byte order mark is
    /// stripped. Non-UTF-8 input is an error.
    pub fn from_csv_bytes(
        bytes: &[u8],
        delimiter: u8,
        has_headers: bool,
    ) -> Result<Self, ExcelError> {
        Self::from_csv_bytes_with_limits(bytes, delimiter, has_headers, 0)
    }

    /// Read a CSV file from bytes, refusing more than `max_rows` rows
    /// (`0` means no limit).
    pub fn from_csv_bytes_with_limits(
        bytes: &[u8],
        delimiter: u8,
        has_headers: bool,
        max_rows: usize,
    ) -> Result<Self, ExcelError> {
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .has_headers(has_headers)
            .flexible(true)
            .from_reader(strip_bom(bytes));
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        if has_headers {
            let headers = reader
                .headers()?
                .iter()
                .map(|h| Cell::Text(h.to_owned()))
                .collect();
            rows.push(headers);
        }
        for record in reader.records() {
            let record = record?;
            rows.push(
                record
                    .iter()
                    .map(|field| Cell::Text(field.to_owned()))
                    .collect(),
            );
            check_row_limit(rows.len(), max_rows)?;
        }
        check_row_limit(rows.len(), max_rows)?;
        Ok(Self {
            sheets: vec![Sheet::with_rows("Sheet1", rows, has_headers)],
            properties: None,
        })
    }

    /// Read a TSV file from bytes. Same as
    /// [`from_csv_bytes`](Self::from_csv_bytes) with a tab delimiter.
    pub fn from_tsv_bytes(bytes: &[u8], has_headers: bool) -> Result<Self, ExcelError> {
        Self::from_csv_bytes_with_limits(bytes, b'\t', has_headers, 0)
    }

    /// Read bytes as `format`. The first row is treated as headings.
    pub fn from_bytes(bytes: &[u8], format: Format) -> Result<Self, ExcelError> {
        match format {
            Format::Xlsx => Self::from_xlsx_bytes(bytes, true),
            Format::Xls => Self::from_xls_bytes(bytes, true),
            Format::Ods => Self::from_ods_bytes(bytes, true),
            Format::Csv => Self::from_csv_bytes(bytes, b',', true),
            Format::Tsv => Self::from_tsv_bytes(bytes, true),
        }
    }

    /// The first sheet, or `None` when the file has no sheets.
    pub fn first_sheet(&self) -> Option<&Sheet> {
        self.sheets.first()
    }

    /// The sheet named `name`, or `None`.
    pub fn sheet(&self, name: &str) -> Option<&Sheet> {
        self.sheets.iter().find(|sheet| sheet.name == name)
    }

    /// Build a spreadsheet from one sheet of raw rows.
    pub fn from_rows(
        name: impl Into<String>,
        headings: impl IntoIterator<Item = impl Into<String>>,
        rows: impl IntoIterator<Item = Vec<Cell>>,
    ) -> Self {
        let headings: Vec<Cell> = headings.into_iter().map(|h| Cell::Text(h.into())).collect();
        let mut all = vec![headings];
        all.extend(rows);
        Self {
            sheets: vec![Sheet::with_rows(name, all, true)],
            properties: None,
        }
    }

    /// Write the spreadsheet as XLSX bytes. Formula cells are written
    /// as formulas; date cells are written as their serial number.
    pub fn to_xlsx_bytes(&self) -> Result<Vec<u8>, ExcelError> {
        use rust_xlsxwriter::{DocProperties, Format as XlsxFormat, Workbook};

        let mut workbook = Workbook::new();
        if let Some(properties) = &self.properties {
            let mut doc = DocProperties::new();
            if !properties.title.is_empty() {
                doc = doc.set_title(&properties.title);
            }
            if !properties.subject.is_empty() {
                doc = doc.set_subject(&properties.subject);
            }
            if !properties.author.is_empty() {
                doc = doc.set_author(&properties.author);
            }
            if !properties.company.is_empty() {
                doc = doc.set_company(&properties.company);
            }
            if !properties.category.is_empty() {
                doc = doc.set_category(&properties.category);
            }
            if !properties.keywords.is_empty() {
                doc = doc.set_keywords(&properties.keywords);
            }
            if !properties.comment.is_empty() {
                doc = doc.set_comment(&properties.comment);
            }
            workbook.set_properties(&doc);
        }
        let bold = XlsxFormat::new().set_bold();
        for sheet in &self.sheets {
            let worksheet = workbook.add_worksheet();
            worksheet.set_name(&sheet.name)?;
            for (column, width) in &sheet.column_widths {
                worksheet.set_column_width(*column, *width)?;
            }
            if let Some((row, column)) = sheet.freeze_panes {
                worksheet.set_freeze_panes(row, column)?;
            }
            for (r, row) in sheet.rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    let (r, c) = (r as u32, c as u16);
                    let is_header = sheet.bold_header && sheet.has_headers && r == 0;
                    match cell {
                        Cell::Empty => {
                            worksheet.write_blank(r, c, &XlsxFormat::default())?;
                        }
                        Cell::Text(text) => {
                            if is_header {
                                worksheet.write_string_with_format(r, c, text, &bold)?;
                            } else {
                                worksheet.write_string(r, c, text)?;
                            }
                        }
                        Cell::Number(number) => {
                            if is_header {
                                worksheet.write_number_with_format(r, c, *number, &bold)?;
                            } else {
                                worksheet.write_number(r, c, *number)?;
                            }
                        }
                        Cell::Bool(value) => {
                            if is_header {
                                worksheet.write_boolean_with_format(r, c, *value, &bold)?;
                            } else {
                                worksheet.write_boolean(r, c, *value)?;
                            }
                        }
                        Cell::DateTime(serial) => {
                            if is_header {
                                worksheet.write_number_with_format(r, c, *serial, &bold)?;
                            } else {
                                worksheet.write_number(r, c, *serial)?;
                            }
                        }
                        Cell::Formula(formula) => {
                            if is_header {
                                worksheet.write_formula_with_format(
                                    r,
                                    c,
                                    formula.as_str(),
                                    &bold,
                                )?;
                            } else {
                                worksheet.write_formula(r, c, formula.as_str())?;
                            }
                        }
                    }
                }
            }
        }
        Ok(workbook.save_to_buffer()?)
    }

    /// Escape one CSV field against formula injection (OWASP "CSV
    /// Injection"): when the value's first character after any leading
    /// spaces, tabs, carriage returns, or newlines is `=`, `+`, `-`,
    /// `@`, `|`, or `%`, prefix it with a single quote so spreadsheet
    /// apps treat it as text rather than executing it as a formula.
    /// Other values pass through unchanged.
    pub fn escape_csv_formula(value: &str) -> std::borrow::Cow<'_, str> {
        let first = value
            .chars()
            .find(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'));
        match first {
            Some('=') | Some('+') | Some('-') | Some('@') | Some('|') | Some('%') => {
                std::borrow::Cow::Owned(format!("'{value}"))
            }
            _ => std::borrow::Cow::Borrowed(value),
        }
    }

    /// Write one sheet as CSV bytes (the first sheet when `sheet` is
    /// `None`). Headings are written when the sheet has them.
    pub fn to_csv_bytes(&self, sheet: Option<&str>, delimiter: u8) -> Result<Vec<u8>, ExcelError> {
        let sheet = match sheet {
            Some(name) => self
                .sheet(name)
                .ok_or_else(|| ExcelError::NoSuchSheet(name.to_owned()))?,
            None => self
                .first_sheet()
                .ok_or_else(|| ExcelError::InvalidFormat("the spreadsheet has no sheets".into()))?,
        };
        let mut writer = csv::WriterBuilder::new()
            .delimiter(delimiter)
            .from_writer(Vec::new());
        for row in &sheet.rows {
            // Text cells are escaped against formula injection; numeric,
            // boolean, and date cells serialize as plain values and are
            // never formulas, so they pass through untouched.
            writer.write_record(row.iter().map(|cell| match cell {
                Cell::Text(text) => Self::escape_csv_formula(text).into_owned(),
                // Formula cells are escaped too: a formula belongs in
                // XLSX, where it is written as a formula; in CSV it
                // would execute on open, so it is neutralized here.
                Cell::Formula(formula) => Self::escape_csv_formula(formula).into_owned(),
                other => other.to_string_value(),
            }))?;
        }
        writer
            .into_inner()
            .map_err(|error| ExcelError::Io(error.into_error()))
    }

    /// Write one sheet as a CSV string (the first sheet when `sheet` is
    /// `None`).
    pub fn to_csv_string(&self, sheet: Option<&str>) -> Result<String, ExcelError> {
        let bytes = self.to_csv_bytes(sheet, b',')?;
        String::from_utf8(bytes)
            .map_err(|error| ExcelError::InvalidFormat(format!("CSV is not UTF-8: {error}")))
    }

    /// Write one sheet as TSV bytes (the first sheet when `sheet` is
    /// `None`).
    pub fn to_tsv_bytes(&self, sheet: Option<&str>) -> Result<Vec<u8>, ExcelError> {
        self.to_csv_bytes(sheet, b'\t')
    }

    /// Write one sheet as a TSV string (the first sheet when `sheet` is
    /// `None`).
    pub fn to_tsv_string(&self, sheet: Option<&str>) -> Result<String, ExcelError> {
        let bytes = self.to_tsv_bytes(sheet)?;
        String::from_utf8(bytes)
            .map_err(|error| ExcelError::InvalidFormat(format!("TSV is not UTF-8: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_convert() {
        assert_eq!(Cell::Number(42.0).as_i64(), Some(42));
        assert_eq!(Cell::Number(42.5).as_i64(), None);
        assert_eq!(Cell::Text("42".into()).as_i64(), Some(42));
        assert_eq!(Cell::Text("yes".into()).as_bool(), Some(true));
        assert_eq!(Cell::Text("TRUE".into()).as_bool(), Some(true));
        assert_eq!(Cell::Number(1.0).as_bool(), Some(true));
        assert_eq!(Cell::Number(42.0).to_string_value(), "42");
        assert_eq!(Cell::Number(42.5).to_string_value(), "42.5");
        assert_eq!(Cell::Empty.to_string_value(), "");
        assert!(Cell::Empty.is_empty());
        assert!(Cell::Text(String::new()).is_empty());
        assert!(!Cell::Text(" ".into()).is_empty());
        assert_eq!(
            Cell::Formula("=SUM(A1:A3)".into()).to_string_value(),
            "=SUM(A1:A3)"
        );
        assert_eq!(Cell::Formula("=1+1".into()).as_f64(), None);
        assert!(!Cell::Formula("=1+1".into()).is_empty());
    }

    #[test]
    fn date_serials_convert() {
        assert_eq!(
            excel_serial_to_date_parts(44927.0),
            Some((2023, 1, 1, 0, 0, 0))
        );
        assert_eq!(
            excel_serial_to_date_parts(44927.5),
            Some((2023, 1, 1, 12, 0, 0))
        );
        assert_eq!(
            excel_serial_to_date_parts(0.0),
            Some((1899, 12, 31, 0, 0, 0))
        );
        assert_eq!(excel_serial_to_date_parts(1.0), Some((1900, 1, 1, 0, 0, 0)));
        // Excel's fake leap day: serial 60 is the real calendar's 1900-02-28.
        assert_eq!(
            excel_serial_to_date_parts(60.0),
            Some((1900, 2, 28, 0, 0, 0))
        );
        assert_eq!(
            excel_serial_to_date_parts(61.0),
            Some((1900, 3, 1, 0, 0, 0))
        );
        assert_eq!(
            excel_serial_to_date_parts(2_958_465.0),
            Some((9999, 12, 31, 0, 0, 0))
        );
        assert_eq!(excel_serial_to_date_parts(-1.0), None);
        assert_eq!(excel_serial_to_date_parts(f64::NAN), None);
        assert_eq!(excel_serial_to_date_parts(2_958_466.0), None);
        assert_eq!(
            Cell::DateTime(44927.0).as_date_parts(),
            Some((2023, 1, 1, 0, 0, 0))
        );
        assert_eq!(Cell::Number(44927.0).as_date_parts(), None);
    }

    #[test]
    fn headings_and_data_rows() {
        let sheet = Sheet::with_rows(
            "Users",
            vec![
                vec![Cell::Text("Name".into()), Cell::Text("Age".into())],
                vec![Cell::Text("Taylor".into()), Cell::Number(30.0)],
            ],
            true,
        );
        assert_eq!(sheet.headings(), vec!["Name", "Age"]);
        assert_eq!(sheet.data_rows().len(), 1);
        let row = sheet.data().into_iter().next().unwrap();
        assert_eq!(row.string_by_heading("Name"), Some("Taylor"));
        assert_eq!(row.cell(1).and_then(Cell::as_i64), Some(30));
        assert_eq!(row.index, 1);
    }

    #[test]
    fn formula_cells_are_neutralized_in_csv() {
        // A Formula cell is written as a live formula in XLSX, but in
        // CSV it must not execute on open.
        let sheet =
            Spreadsheet::from_rows("S", ["sum"], [vec![Cell::Formula("=SUM(A2:A3)".into())]]);
        let csv = sheet.to_csv_string(None).unwrap();
        assert!(csv.contains("'=SUM(A2:A3)"), "{csv:?}");
    }

    #[test]
    fn csv_escapes_formula_injection() {
        // SECURITY: cells starting with =, +, -, @, |, or % (even after
        // leading whitespace) must not reach a CSV verbatim — a
        // spreadsheet app would execute them as formulas.
        let sheet = Spreadsheet::from_rows(
            "S",
            ["name"],
            [
                vec![Cell::Text("=2+5+cmd|' /C calc'!A0".into())],
                vec![Cell::Text("@SUM(1+1)".into())],
                vec![Cell::Text("+2+2".into())],
                vec![Cell::Text("-2+2".into())],
                vec![Cell::Text("|calc".into())],
                vec![Cell::Text("%calc".into())],
                vec![Cell::Text("\t=2+2".into())],
                vec![Cell::Text("  @x".into())],
                vec![Cell::Text("\r=2+2".into())],
                vec![Cell::Text("safe".into())],
            ],
        );
        let csv = sheet.to_csv_string(None).unwrap();
        for line in csv.lines().skip(1) {
            let first = line.chars().find(|c| !matches!(c, ' ' | '\t' | '\r'));
            if let Some(first) = first {
                assert!(
                    !matches!(first, '=' | '+' | '-' | '@' | '|' | '%'),
                    "formula cell leaked unescaped: {line:?} in {csv:?}"
                );
            }
        }
        assert!(
            csv.contains("'=2+5+cmd"),
            "formula must be quote-prefixed: {csv:?}"
        );
        assert!(csv.contains("'|calc"), "{csv:?}");
        assert!(csv.contains("safe"), "{csv:?}");
    }

    #[test]
    fn csv_round_trip() {
        let original = Spreadsheet::from_rows(
            "Users",
            ["Name", "Age"],
            [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
        );
        let csv = original.to_csv_string(None).unwrap();
        assert!(csv.contains("Taylor"));
        let read = Spreadsheet::from_csv_bytes(csv.as_bytes(), b',', true).unwrap();
        let sheet = read.first_sheet().unwrap();
        assert_eq!(sheet.headings(), vec!["Name", "Age"]);
        assert_eq!(sheet.data_rows().len(), 1);
        assert_eq!(sheet.get(1, 0).unwrap().as_str(), Some("Taylor"));
    }

    #[test]
    fn csv_bom_is_stripped() {
        let with_headers = "\u{feff}Name,Age\nTaylor,30\n";
        let read = Spreadsheet::from_csv_bytes(with_headers.as_bytes(), b',', true).unwrap();
        assert_eq!(read.first_sheet().unwrap().headings(), vec!["Name", "Age"]);
        let no_headers = "\u{feff}Name,Age\nTaylor,30\n";
        let read = Spreadsheet::from_csv_bytes(no_headers.as_bytes(), b',', false).unwrap();
        assert_eq!(
            read.first_sheet().unwrap().get(0, 0).unwrap().as_str(),
            Some("Name")
        );
    }

    #[test]
    fn tsv_round_trip() {
        let original = Spreadsheet::from_rows(
            "Users",
            ["Name", "Age"],
            [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
        );
        let tsv = original.to_tsv_string(None).unwrap();
        assert!(tsv.contains("Taylor\t30"));
        let read = Spreadsheet::from_tsv_bytes(tsv.as_bytes(), true).unwrap();
        assert_eq!(read.first_sheet().unwrap().headings(), vec!["Name", "Age"]);
    }

    #[test]
    fn xlsx_round_trip() {
        let original = Spreadsheet::from_rows(
            "Users",
            ["Name", "Age", "Active"],
            [
                vec![
                    Cell::Text("Taylor".into()),
                    Cell::Number(30.0),
                    Cell::Bool(true),
                ],
                vec![
                    Cell::Text("Abigail".into()),
                    Cell::Number(25.0),
                    Cell::Bool(false),
                ],
            ],
        );
        let bytes = original.to_xlsx_bytes().unwrap();
        let read = Spreadsheet::from_xlsx_bytes(&bytes, true).unwrap();
        let sheet = read.first_sheet().unwrap();
        assert_eq!(sheet.name, "Users");
        assert_eq!(sheet.row_count(), 3);
        assert_eq!(sheet.get(1, 0).unwrap().as_str(), Some("Taylor"));
        assert_eq!(sheet.get(1, 1).unwrap().as_f64(), Some(30.0));
        assert_eq!(sheet.get(1, 2).unwrap().as_bool(), Some(true));
        assert_eq!(sheet.get(2, 0).unwrap().as_str(), Some("Abigail"));
    }

    #[test]
    fn xlsx_text_starting_with_equals_stays_a_string() {
        // SECURITY: a Text cell that looks like a formula must not become
        // a live formula when written to XLSX.
        let original = Spreadsheet::from_rows(
            "S",
            ["v"],
            [vec![Cell::Text("=2+5+cmd|' /C calc'!A0".into())]],
        );
        let bytes = original.to_xlsx_bytes().unwrap();
        let read = Spreadsheet::from_xlsx_bytes(&bytes, true).unwrap();
        assert_eq!(
            read.first_sheet().unwrap().get(1, 0).unwrap().as_str(),
            Some("=2+5+cmd|' /C calc'!A0")
        );
    }

    #[test]
    fn format_from_extension() {
        assert_eq!(Format::from_extension("xlsx"), Some(Format::Xlsx));
        assert_eq!(Format::from_extension(".XLSX"), Some(Format::Xlsx));
        assert_eq!(Format::from_extension("xls"), Some(Format::Xls));
        assert_eq!(Format::from_extension("ods"), Some(Format::Ods));
        assert_eq!(Format::from_extension(".tsv"), Some(Format::Tsv));
        assert_eq!(Format::from_extension("pdf"), None);
    }

    #[test]
    fn row_limit_is_enforced() {
        let sheet =
            Spreadsheet::from_rows("S", ["n"], (0..5).map(|n| vec![Cell::Number(n as f64)]));
        let bytes = sheet.to_xlsx_bytes().unwrap();
        assert!(Spreadsheet::from_xlsx_bytes_with_limits(&bytes, true, 10).is_ok());
        assert!(matches!(
            Spreadsheet::from_xlsx_bytes_with_limits(&bytes, true, 3),
            Err(ExcelError::TooManyRows { rows: 6, max: 3 })
        ));
        let csv = sheet.to_csv_string(None).unwrap();
        assert!(matches!(
            Spreadsheet::from_csv_bytes_with_limits(csv.as_bytes(), b',', true, 3),
            Err(ExcelError::TooManyRows { .. })
        ));
    }
}
