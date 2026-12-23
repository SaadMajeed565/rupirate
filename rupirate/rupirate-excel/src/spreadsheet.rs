//! The spreadsheet model: [`Cell`], [`Row`], [`Sheet`], [`Spreadsheet`],
//! plus the format codecs behind them (calamine for XLSX/XLS, the
//! internal ODS codec, the `csv` crate, rust_xlsxwriter).
//!
//! Framework-free: nothing here knows about Laravel, so it is usable
//! from any Rust code and trivially unit-testable.

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::sync::Arc;

use calamine::{Data, Reader, Xls, Xlsx};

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
    /// A formula, written as-is (for example `"=SUM(A1:A3)"` for XLSX,
    /// `"of:=SUM([.A1:.A3])"` for ODS; no syntax translation happens
    /// between the two). Only written, never evaluated: XLSX readers
    /// return the file's cached value for a formula cell, ODS readers
    /// return the formula text with the cached value dropped. Build
    /// the formula string yourself; nothing in it is sanitized, so
    /// never put untrusted input in one.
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
            Cell::Number(number)
                if number.fract() == 0.0
                    && *number >= i64::MIN as f64
                    && *number < 9_223_372_036_854_776_000.0 =>
            {
                Some(*number as i64)
            }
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
        // Rounding the last second of 9999-12-31 up would land in the
        // year 10000, outside the documented range.
        if days > 2_958_465 {
            return None;
        }
        // Rounding up across the fake leap day: serial 59.99999... is
        // 1900-02-28 23:59:59.999, which rounds to 1900-03-01; the
        // shift below must not double-count it.
        if serial < 60.0 && days == 60 {
            days = 61;
        }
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

/// Convert a calendar date and time to an Excel serial number, the
/// inverse of [`excel_serial_to_date_parts`]. Returns `None` for
/// invalid dates (for example 2023-02-29), times past 23:59:59, and
/// dates outside 1899-12-31 to 9999-12-31. The fake Excel leap day
/// has no date: 1900-02-28 converts to serial 59 (serial 60 also
/// reads back as 1900-02-28, but is never produced here).
pub fn date_parts_to_excel_serial(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<f64> {
    if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > days_in_month {
        return None;
    }
    // Howard Hinnant's days-from-civil algorithm.
    let y = if month <= 2 {
        year as i64 - 1
    } else {
        year as i64
    };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 {
        month as i64 - 3
    } else {
        month as i64 + 9
    };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_since_epoch = era * 146_097 + doe - 719_468;
    // Serial 0 is 1899-12-31. Dates before the fake 1900-02-29 count
    // from there; dates from 1900-03-01 on count one extra day for
    // the leap day Excel invented.
    let base = days_since_epoch + 25_569;
    let days = if (year, month, day) >= (1900, 3, 1) {
        base
    } else {
        base - 1
    };
    if !(0..=2_958_465).contains(&days) {
        return None;
    }
    let serial = days as f64 + (hour * 3_600 + minute * 60 + second) as f64 / 86_400.0;
    // excel_serial_to_date_parts rejects serials past 2958465, so a
    // time on 9999-12-31 has no round-trippable serial.
    if serial > 2_958_465.0 {
        return None;
    }
    Some(serial)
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

impl From<i32> for Cell {
    fn from(value: i32) -> Self {
        Cell::Number(value as f64)
    }
}

impl From<u32> for Cell {
    fn from(value: u32) -> Self {
        Cell::Number(value as f64)
    }
}

impl From<usize> for Cell {
    fn from(value: usize) -> Self {
        Cell::Number(value as f64)
    }
}

impl From<f32> for Cell {
    fn from(value: f32) -> Self {
        Cell::Number(value as f64)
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
    pub headings: Arc<Vec<String>>,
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
        // Columns past the XLSX limit (16,384) and non-finite or
        // negative widths are ignored instead of wrapping onto an
        // unrelated column.
        if column >= 16_384 || !width.is_finite() || width < 0.0 {
            return self;
        }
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
        let headings = Arc::new(self.headings());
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
        let headings = Arc::new(self.headings());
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

    /// A sheet from rows of strings. Every value becomes a
    /// [`Cell::Text`] cell: `"42"` stays text and is never inferred
    /// as a number on write, in any format. Pass typed cells (or
    /// numbers through the writer builder) when you want numbers.
    pub fn from_string_rows(
        name: impl Into<String>,
        rows: Vec<Vec<String>>,
        has_headers: bool,
    ) -> Self {
        Self::with_rows(
            name,
            rows.into_iter()
                .map(|row| row.into_iter().map(Cell::Text).collect())
                .collect(),
            has_headers,
        )
    }

    /// Every row as strings, headings included: text as-is, numbers
    /// without a trailing `.0` when whole, booleans as
    /// `true`/`false`, dates as their serial, formulas as the
    /// formula text, empty cells as `""`. This is the rows-of-strings
    /// view of the typed sheet.
    pub fn string_rows(&self) -> Vec<Vec<String>> {
        self.rows
            .iter()
            .map(|row| row.iter().map(Cell::to_string_value).collect())
            .collect()
    }

    /// The data rows as maps from heading to cell value (values
    /// stringified as in [`string_rows`](Self::string_rows)). Rows
    /// shorter than the heading row get empty strings for the
    /// missing cells; cells past the last heading are dropped. When
    /// a heading repeats, the last column with that name wins (note
    /// [`Row::by_heading`] is first-wins). A sheet without headings
    /// keys every row by column index (`"0"`, `"1"`, ...) instead.
    pub fn rows_as_maps(&self) -> Vec<HashMap<String, String>> {
        if !self.has_headers {
            return self
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .enumerate()
                        .map(|(i, cell)| (i.to_string(), cell.to_string_value()))
                        .collect()
                })
                .collect();
        }
        let headings = self.headings();
        self.data_rows()
            .iter()
            .map(|row| {
                headings
                    .iter()
                    .enumerate()
                    .map(|(i, heading)| {
                        (
                            heading.clone(),
                            row.get(i).map(Cell::to_string_value).unwrap_or_default(),
                        )
                    })
                    .collect()
            })
            .collect()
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

    /// Set the subject. Returns `self` so calls chain.
    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = subject.into();
        self
    }

    /// Set the category. Returns `self` so calls chain.
    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.category = category.into();
        self
    }

    /// Set the keywords. Returns `self` so calls chain.
    pub fn keywords(mut self, keywords: impl Into<String>) -> Self {
        self.keywords = keywords.into();
        self
    }

    /// Set the comment. Returns `self` so calls chain.
    pub fn comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = comment.into();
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

/// Read limits for untrusted files. `0` in any field means no limit
/// for that dimension; set them all when the file is untrusted,
/// because a small zip can expand to a huge sheet and a row limit
/// alone cannot stop one very wide row or a many-sheet expansion.
///
/// ODS reads additionally enforce hard format ceilings (a 32 MiB
/// `content.xml`, 1,048,576 rows, 16,384 columns, 4,194,304 cells
/// per sheet, 1,024 sheets, 8,388,608 workbook cells) whether or
/// not you set limits; your limits can only tighten them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadLimits {
    /// Maximum rows per sheet, headings included.
    pub max_rows: usize,
    /// Maximum columns per sheet.
    pub max_columns: usize,
    /// Maximum cells across the whole workbook (all sheets summed).
    pub max_cells: usize,
    /// Maximum input size in bytes, checked before parsing.
    pub max_file_bytes: usize,
    /// Maximum total uncompressed size in bytes of a zip-based file
    /// (XLSX, ODS), checked from the zip headers before parsing. A
    /// forged header can understate it, so set the row/column/cell
    /// limits too. XLS and CSV are not zip-based; this does not
    /// apply to them.
    pub max_uncompressed_bytes: u64,
    /// Maximum number of sheets in the workbook.
    pub max_sheets: usize,
}

impl ReadLimits {
    /// No limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the row limit.
    pub fn max_rows(mut self, max: usize) -> Self {
        self.max_rows = max;
        self
    }

    /// Set the column limit.
    pub fn max_columns(mut self, max: usize) -> Self {
        self.max_columns = max;
        self
    }

    /// Set the total-cell limit (workbook-wide).
    pub fn max_cells(mut self, max: usize) -> Self {
        self.max_cells = max;
        self
    }

    /// Set the input file-size limit, in bytes.
    pub fn max_file_bytes(mut self, max: usize) -> Self {
        self.max_file_bytes = max;
        self
    }

    /// Set the uncompressed zip-size limit, in bytes (XLSX/ODS).
    pub fn max_uncompressed_bytes(mut self, max: u64) -> Self {
        self.max_uncompressed_bytes = max;
        self
    }

    /// Set the sheet-count limit.
    pub fn max_sheets(mut self, max: usize) -> Self {
        self.max_sheets = max;
        self
    }
}

fn check_dimensions(
    rows: usize,
    columns: usize,
    limits: ReadLimits,
    total_cells: &mut usize,
) -> Result<(), ExcelError> {
    if limits.max_rows > 0 && rows > limits.max_rows {
        return Err(ExcelError::TooManyRows {
            rows,
            max: limits.max_rows,
        });
    }
    if limits.max_columns > 0 && columns > limits.max_columns {
        return Err(ExcelError::TooManyColumns {
            columns,
            max: limits.max_columns,
        });
    }
    *total_cells = total_cells.saturating_add(rows.saturating_mul(columns));
    if limits.max_cells > 0 && *total_cells > limits.max_cells {
        return Err(ExcelError::TooManyCells {
            cells: *total_cells,
            max: limits.max_cells,
        });
    }
    Ok(())
}

/// A CSV delimiter and enclosure must be distinct ASCII bytes that
/// are not line terminators; anything else makes the `csv` crate
/// panic, so it is rejected here instead.
pub(crate) fn validate_csv_options(delimiter: u8, quote: u8) -> Result<(), ExcelError> {
    let bad = |b: u8| !b.is_ascii() || matches!(b, b'\r' | b'\n' | 0);
    if bad(delimiter) || bad(quote) || delimiter == quote {
        return Err(ExcelError::InvalidCsvOptions(format!(
            "delimiter {delimiter:#04x} and enclosure {quote:#04x} must be distinct ASCII bytes and not line terminators"
        )));
    }
    Ok(())
}

/// A CSV delimiter with the default `"` enclosure.
pub(crate) fn validate_delimiter(delimiter: u8) -> Result<(), ExcelError> {
    validate_csv_options(delimiter, b'"')
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// Refuse input past `limits.max_file_bytes` before it is parsed.
pub(crate) fn check_file_bytes(len: usize, limits: ReadLimits) -> Result<(), ExcelError> {
    if limits.max_file_bytes > 0 && len > limits.max_file_bytes {
        return Err(ExcelError::FileTooLarge {
            size: len,
            max: limits.max_file_bytes,
        });
    }
    Ok(())
}

/// Read a whole file, enforcing `max_file_bytes` on the stream
/// itself. A stat-then-`fs::read` pair is a TOCTOU hole: a file
/// that grows (or a FIFO) between the check and the read is loaded
/// whole before the post-read check can refuse it. Reading through
/// `take(limit + 1)` bounds the allocation at the limit.
pub(crate) fn read_file_capped(
    path: &std::path::Path,
    limits: ReadLimits,
) -> Result<Vec<u8>, ExcelError> {
    use std::io::Read;
    let unreadable = |e: std::io::Error| ExcelError::Unreadable {
        path: path.display().to_string(),
        source: e,
    };
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let mut bytes = Vec::new();
    if limits.max_file_bytes > 0 {
        file.take((limits.max_file_bytes as u64).saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        check_file_bytes(bytes.len(), limits)?;
    } else {
        let mut file = file;
        file.read_to_end(&mut bytes).map_err(unreadable)?;
    }
    Ok(bytes)
}

/// Refuse a zip-based file whose entries expand past
/// `limits.max_uncompressed_bytes` in total, from the zip headers,
/// before the parser decompresses anything. When the bytes are not
/// a zip at all, this check passes and the format parser reports
/// the real error.
pub(crate) fn check_uncompressed_size(bytes: &[u8], limits: ReadLimits) -> Result<(), ExcelError> {
    let max = limits.max_uncompressed_bytes;
    if max == 0 {
        return Ok(());
    }
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return Ok(());
    };
    // A workbook has a handful of entries; a central directory with
    // a huge entry count is hostile or corrupt, and walking it entry
    // by entry is unbounded work.
    if archive.len() > 100_000 {
        return Err(ExcelError::UncompressedTooLarge {
            size: u64::MAX,
            max,
        });
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        // An entry that cannot be opened (encrypted, unsupported
        // method, corrupt header) has an unknown expanded size:
        // refuse rather than skip it and under-count the total.
        let entry = archive.by_index(i).map_err(|e| {
            ExcelError::InvalidFormat(format!(
                "zip entry {i} cannot be checked for uncompressed size: {e}"
            ))
        })?;
        total = total.saturating_add(entry.size());
        if total > max {
            return Err(ExcelError::UncompressedTooLarge { size: total, max });
        }
    }
    Ok(())
}

/// Refuse a workbook with more sheets than `limits.max_sheets`.
pub(crate) fn check_sheet_count(count: usize, limits: ReadLimits) -> Result<(), ExcelError> {
    if limits.max_sheets > 0 && count > limits.max_sheets {
        return Err(ExcelError::InvalidFormat(format!(
            "workbook has {count} sheets, over the {} sheet limit",
            limits.max_sheets
        )));
    }
    Ok(())
}

/// Escape one CSV field against formula injection (OWASP "CSV
/// Injection"): when the value's first character after any leading
/// spaces, tabs, carriage returns, or newlines is `=`, `+`, `-`,
/// `@`, `|`, or `%`, prefix it with a single quote so spreadsheet
/// apps treat it as text rather than executing it as a formula.
/// Other values pass through unchanged.
///
/// Plain numbers are never escaped: `-42` and `+42` are numbers, not
/// formulas, and escaping them would corrupt the data on round-trip.
/// Anything that is not a plain finite number but starts with a
/// trigger character (`-2+3`, `=2+5`, `@SUM(1+1)`) is escaped.
/// Every CSV/TSV write in this crate applies this to text and
/// formula cells; call it yourself only when building CSV by hand.
pub fn escape_csv_formula(value: &str) -> std::borrow::Cow<'_, str> {
    // Spreadsheet apps strip or ignore assorted leading controls,
    // Unicode whitespace, and invisible format characters before
    // deciding a cell is a formula, so look past all of them: a
    // NUL, NBSP, or zero-width space in front of `=2+5` must not
    // smuggle the formula past the escape.
    fn ignorable_prefix(c: char) -> bool {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '\u{00ad}'
                    | '\u{034f}'
                    | '\u{061c}'
                    | '\u{180b}'..='\u{180e}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2066}'..='\u{206f}'
                    | '\u{fe00}'..='\u{fe0f}'
                    | '\u{feff}'
                    | '\u{e0000}'..='\u{e007f}'
                    | '\u{e0100}'..='\u{e01ef}'
            )
    }
    let first = value.chars().find(|c| !ignorable_prefix(*c));
    match first {
        Some('=') | Some('+') | Some('-') | Some('@') | Some('|') | Some('%') => {
            // A plain number is not a formula: leave `-42` alone.
            let trimmed = value.trim_start_matches(ignorable_prefix).trim_end();
            if trimmed
                .parse::<f64>()
                .map(|n| n.is_finite())
                .unwrap_or(false)
            {
                return std::borrow::Cow::Borrowed(value);
            }
            std::borrow::Cow::Owned(format!("'{value}"))
        }
        _ => std::borrow::Cow::Borrowed(value),
    }
}

/// Validate sheet names against Excel's rules before an XLSX write,
/// so a bad name is an [`ExcelError::InvalidSheetName`] and no file
/// is created or truncated: 1-31 characters, no `[ ] : * ? / \` or
/// control characters, not the reserved `History`, no leading or
/// trailing apostrophe, and unique case-insensitively.
pub(crate) fn validate_xlsx_sheet_names(sheets: &[Sheet]) -> Result<(), ExcelError> {
    let mut seen = std::collections::HashSet::new();
    for sheet in sheets {
        let name = &sheet.name;
        let bad = name.is_empty()
            || name.chars().count() > 31
            || name.eq_ignore_ascii_case("history")
            || name.starts_with('\'')
            || name.ends_with('\'')
            || name
                .chars()
                .any(|c| matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\') || c < ' ');
        if bad || !seen.insert(name.to_ascii_lowercase()) {
            return Err(ExcelError::InvalidSheetName(name.clone()));
        }
    }
    Ok(())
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
        Self::from_xlsx_bytes_with_limits(bytes, has_headers, ReadLimits::default())
    }

    /// Read an XLSX file from bytes, refusing input past `limits`.
    /// Use this for files from untrusted sources: a small zip can
    /// expand to a huge sheet.
    pub fn from_xlsx_bytes_with_limits(
        bytes: &[u8],
        has_headers: bool,
        limits: ReadLimits,
    ) -> Result<Self, ExcelError> {
        check_file_bytes(bytes.len(), limits)?;
        check_uncompressed_size(bytes, limits)?;
        let workbook: Xlsx<Cursor<&[u8]>> = Xlsx::new(Cursor::new(bytes))?;
        Self::from_calamine(workbook, has_headers, limits)
    }

    /// Read a legacy Excel 97-2003 (`.xls`) file from bytes. When
    /// `has_headers` is true, the first row of each sheet becomes its
    /// headings.
    pub fn from_xls_bytes(bytes: &[u8], has_headers: bool) -> Result<Self, ExcelError> {
        Self::from_xls_bytes_with_limits(bytes, has_headers, ReadLimits::default())
    }

    /// Read a legacy `.xls` file from bytes, refusing input past
    /// `limits`.
    pub fn from_xls_bytes_with_limits(
        bytes: &[u8],
        has_headers: bool,
        limits: ReadLimits,
    ) -> Result<Self, ExcelError> {
        check_file_bytes(bytes.len(), limits)?;
        let workbook: Xls<Cursor<&[u8]>> =
            Xls::new(Cursor::new(bytes)).map_err(calamine::Error::Xls)?;
        Self::from_calamine(workbook, has_headers, limits)
    }

    /// The one calamine read path, shared by XLSX and XLS. (ODS has
    /// its own codec: it keeps formula text and enforces hard
    /// hostile-archive ceilings calamine does not.)
    fn from_calamine<'a, R>(
        mut workbook: R,
        has_headers: bool,
        limits: ReadLimits,
    ) -> Result<Self, ExcelError>
    where
        R: Reader<Cursor<&'a [u8]>>,
        R::Error: Into<calamine::Error>,
    {
        let worksheets = workbook.worksheets();
        check_sheet_count(worksheets.len(), limits)?;
        let mut sheets = Vec::new();
        let mut total_cells = 0usize;
        for (name, range) in worksheets {
            // Check the declared dimensions before cloning the range
            // into owned cells, so an over-limit sheet is refused
            // without a second full copy in memory.
            check_dimensions(range.height(), range.width(), limits, &mut total_cells)?;
            let rows = range
                .rows()
                .map(|row| row.iter().map(Cell::from).collect())
                .collect::<Vec<Vec<Cell>>>();
            sheets.push(Sheet::with_rows(name, rows, has_headers));
        }
        Ok(Self {
            sheets,
            properties: None,
        })
    }

    /// Read an OpenDocument (`.ods`) file from bytes. When
    /// `has_headers` is true, the first row of each sheet becomes
    /// its headings. Formula cells keep their formula text, dates
    /// arrive as [`Cell::DateTime`] serials, and trailing empty rows
    /// are trimmed.
    pub fn from_ods_bytes(bytes: &[u8], has_headers: bool) -> Result<Self, ExcelError> {
        Self::from_ods_bytes_with_limits(bytes, has_headers, ReadLimits::default())
    }

    /// Read an `.ods` file from bytes, refusing input past `limits`.
    /// The ODS format ceilings (32 MiB `content.xml`, row/column/cell
    /// caps) apply whether or not `limits` sets tighter ones.
    pub fn from_ods_bytes_with_limits(
        bytes: &[u8],
        has_headers: bool,
        limits: ReadLimits,
    ) -> Result<Self, ExcelError> {
        check_file_bytes(bytes.len(), limits)?;
        check_uncompressed_size(bytes, limits)?;
        crate::ods::read_ods(bytes, has_headers, limits)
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
        Self::from_csv_bytes_with_limits(bytes, delimiter, has_headers, ReadLimits::default())
    }

    /// Read a CSV file from bytes, refusing input past `limits`.
    /// Rows, columns, and cells are checked as records stream in, so
    /// an over-limit file is refused without being fully read.
    pub fn from_csv_bytes_with_limits(
        bytes: &[u8],
        delimiter: u8,
        has_headers: bool,
        limits: ReadLimits,
    ) -> Result<Self, ExcelError> {
        Self::from_csv_bytes_with_options(bytes, delimiter, b'"', has_headers, limits)
    }

    /// CSV read with a custom enclosure, for the reader builder.
    pub(crate) fn from_csv_bytes_with_options(
        bytes: &[u8],
        delimiter: u8,
        quote: u8,
        has_headers: bool,
        limits: ReadLimits,
    ) -> Result<Self, ExcelError> {
        validate_csv_options(delimiter, quote)?;
        check_file_bytes(bytes.len(), limits)?;
        check_sheet_count(1, limits)?;
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .quote(quote)
            .has_headers(has_headers)
            .flexible(true)
            .from_reader(strip_bom(bytes));
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        let mut total_cells = 0usize;
        if has_headers {
            let headers: Vec<Cell> = reader
                .headers()?
                .iter()
                .map(|h| Cell::Text(h.to_owned()))
                .collect();
            // An empty file has no header row; do not invent one.
            if !headers.is_empty() || !bytes.is_empty() {
                check_dimensions(1, headers.len(), limits, &mut total_cells)?;
                rows.push(headers);
            }
        }
        for record in reader.records() {
            let record = record?;
            // Check this record before keeping it: a single huge row
            // must not slip past a row-count-only limit.
            check_dimensions(1, record.len(), limits, &mut total_cells)?;
            if limits.max_rows > 0 && rows.len() + 1 > limits.max_rows {
                return Err(ExcelError::TooManyRows {
                    rows: rows.len() + 1,
                    max: limits.max_rows,
                });
            }
            rows.push(
                record
                    .iter()
                    .map(|field| Cell::Text(field.to_owned()))
                    .collect(),
            );
        }
        Ok(Self {
            sheets: vec![Sheet::with_rows("Sheet1", rows, has_headers)],
            properties: None,
        })
    }

    /// Read a TSV file from bytes. Same as
    /// [`from_csv_bytes`](Self::from_csv_bytes) with a tab delimiter.
    pub fn from_tsv_bytes(bytes: &[u8], has_headers: bool) -> Result<Self, ExcelError> {
        Self::from_csv_bytes_with_limits(bytes, b'\t', has_headers, ReadLimits::default())
    }

    /// Read bytes as `format`. The first row is treated as headings.
    pub fn from_bytes(bytes: &[u8], format: Format) -> Result<Self, ExcelError> {
        Self::from_bytes_with_limits(bytes, format, true, ReadLimits::default())
    }

    /// Read bytes as `format`, refusing input past `limits`.
    pub fn from_bytes_with_limits(
        bytes: &[u8],
        format: Format,
        has_headers: bool,
        limits: ReadLimits,
    ) -> Result<Self, ExcelError> {
        match format {
            Format::Xlsx => Self::from_xlsx_bytes_with_limits(bytes, has_headers, limits),
            Format::Xls => Self::from_xls_bytes_with_limits(bytes, has_headers, limits),
            Format::Ods => Self::from_ods_bytes_with_limits(bytes, has_headers, limits),
            Format::Csv => Self::from_csv_bytes_with_limits(bytes, b',', has_headers, limits),
            Format::Tsv => Self::from_csv_bytes_with_limits(bytes, b'\t', has_headers, limits),
        }
    }

    /// The sheet names in a workbook's bytes, in workbook order,
    /// without keeping the rows. CSV/TSV report `["Sheet1"]`. The
    /// file-size, uncompressed-size, and sheet-count limits apply.
    pub(crate) fn sheet_names_in_bytes(
        bytes: &[u8],
        format: Format,
        limits: ReadLimits,
    ) -> Result<Vec<String>, ExcelError> {
        check_file_bytes(bytes.len(), limits)?;
        let names = match format {
            Format::Csv | Format::Tsv => vec!["Sheet1".to_string()],
            Format::Xlsx => {
                check_uncompressed_size(bytes, limits)?;
                let workbook: Xlsx<Cursor<&[u8]>> = Xlsx::new(Cursor::new(bytes))?;
                workbook.sheet_names()
            }
            Format::Xls => {
                let workbook: Xls<Cursor<&[u8]>> =
                    Xls::new(Cursor::new(bytes)).map_err(calamine::Error::Xls)?;
                workbook.sheet_names()
            }
            Format::Ods => {
                check_uncompressed_size(bytes, limits)?;
                crate::ods::ods_sheet_names(bytes, limits)?
            }
        };
        check_sheet_count(names.len(), limits)?;
        Ok(names)
    }

    /// The first sheet, or `None` when the file has no sheets.
    pub fn first_sheet(&self) -> Option<&Sheet> {
        self.sheets.first()
    }

    /// The sheet named `name`, or `None`.
    pub fn sheet(&self, name: &str) -> Option<&Sheet> {
        self.sheets.iter().find(|sheet| sheet.name == name)
    }

    /// The sheet names, in workbook order.
    pub fn sheet_names(&self) -> Vec<String> {
        self.sheets.iter().map(|sheet| sheet.name.clone()).collect()
    }

    /// Build a one-sheet spreadsheet from rows of strings. Every
    /// value becomes a [`Cell::Text`] cell; see
    /// [`Sheet::from_string_rows`].
    pub fn from_string_rows(
        name: impl Into<String>,
        rows: Vec<Vec<String>>,
        has_headers: bool,
    ) -> Self {
        Self {
            sheets: vec![Sheet::from_string_rows(name, rows, has_headers)],
            properties: None,
        }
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

    /// Refuse an XLSX write that cannot produce a valid workbook,
    /// before any file is created or truncated: no sheets, a sheet
    /// name breaking Excel's rules, dimensions past the XLSX limits
    /// (1,048,576 rows x 16,384 columns), or a text/formula cell
    /// past the 32,767-character cell limit.
    pub(crate) fn validate_xlsx(&self) -> Result<(), ExcelError> {
        if self.sheets.is_empty() {
            return Err(ExcelError::InvalidFormat(
                "the spreadsheet has no sheets".into(),
            ));
        }
        validate_xlsx_sheet_names(&self.sheets)?;
        for sheet in &self.sheets {
            let longest_cell = sheet
                .rows
                .iter()
                .flatten()
                .map(|cell| match cell {
                    Cell::Text(text) | Cell::Formula(text) => text.chars().count(),
                    _ => 0,
                })
                .max()
                .unwrap_or(0);
            if sheet.rows.len() > 1_048_576
                || sheet.column_count() > 16_384
                || longest_cell > 32_767
            {
                return Err(ExcelError::InvalidFormat(format!(
                    "sheet {:?} is {} rows x {} columns with a longest cell of {longest_cell} characters, past the XLSX limits of 1048576 rows, 16384 columns, 32767 characters per cell",
                    sheet.name,
                    sheet.rows.len(),
                    sheet.column_count()
                )));
            }
        }
        Ok(())
    }

    /// Build the rust_xlsxwriter workbook. Callers validate first
    /// with [`validate_xlsx`](Self::validate_xlsx).
    fn build_xlsx_workbook(&self) -> Result<rust_xlsxwriter::Workbook, ExcelError> {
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
                        // Text is always written as a string, never
                        // inferred as a number or a formula: "42"
                        // and "=2+2" read back as text.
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
        Ok(workbook)
    }

    /// Write the spreadsheet as XLSX bytes. Formula cells are written
    /// as formulas; date cells are written as their serial number;
    /// text cells are written as strings, never inferred as numbers.
    pub fn to_xlsx_bytes(&self) -> Result<Vec<u8>, ExcelError> {
        self.validate_xlsx()?;
        Ok(self.build_xlsx_workbook()?.save_to_buffer()?)
    }

    /// Stream the spreadsheet as XLSX into any writer sink (the sink
    /// needs no seeking). Validation runs before anything is
    /// written. The writer is returned.
    pub(crate) fn write_xlsx_to<W: Write + Send>(&self, mut writer: W) -> Result<W, ExcelError> {
        self.validate_xlsx()?;
        self.build_xlsx_workbook()?.save_to_writer(&mut writer)?;
        writer.flush()?;
        Ok(writer)
    }

    /// Write the spreadsheet as ODS bytes, one table per sheet.
    /// Formula cells are written verbatim as `table:formula` with no
    /// cached value (write ODF syntax, for example
    /// `of:=SUM([.A1:.A3])`); date cells are written as ISO
    /// date/datetime values; text cells are always string cells.
    /// Column widths, bold headers, freeze panes, and document
    /// properties are XLSX-only and are ignored here.
    pub fn to_ods_bytes(&self) -> Result<Vec<u8>, ExcelError> {
        crate::ods::write_ods(self)
    }

    /// Write one sheet as CSV bytes (the first sheet when `sheet` is
    /// `None`). Headings are written when the sheet has them. Text
    /// and formula cells are escaped against formula injection (see
    /// [`escape_csv_formula`]); plain numbers such as `-42` are not.
    pub fn to_csv_bytes(&self, sheet: Option<&str>, delimiter: u8) -> Result<Vec<u8>, ExcelError> {
        let sheet = self.pick_sheet(sheet)?;
        Self::write_sheet_csv_to(Vec::new(), sheet, delimiter, b'"', false)
    }

    fn pick_sheet(&self, sheet: Option<&str>) -> Result<&Sheet, ExcelError> {
        match sheet {
            Some(name) => self
                .sheet(name)
                .ok_or_else(|| ExcelError::NoSuchSheet(name.to_owned())),
            None => self
                .first_sheet()
                .ok_or_else(|| ExcelError::InvalidFormat("the spreadsheet has no sheets".into())),
        }
    }

    /// Stream one sheet as CSV into any writer, one row at a time,
    /// with a custom delimiter/enclosure and an optional UTF-8 byte
    /// order mark. The writer is returned.
    pub(crate) fn write_sheet_csv_to<W: Write>(
        mut writer: W,
        sheet: &Sheet,
        delimiter: u8,
        quote: u8,
        bom: bool,
    ) -> Result<W, ExcelError> {
        validate_csv_options(delimiter, quote)?;
        if bom {
            writer.write_all(&[0xEF, 0xBB, 0xBF])?;
        }
        let mut csv_writer = csv::WriterBuilder::new()
            .delimiter(delimiter)
            .quote(quote)
            .flexible(true)
            .from_writer(writer);
        for row in &sheet.rows {
            // Text cells are escaped against formula injection;
            // numeric, boolean, and date cells serialize as plain
            // values and are never formulas, so they pass through
            // untouched. Formula cells are escaped too: a formula
            // belongs in XLSX/ODS, where it is written as a formula;
            // in CSV it would execute on open, so it is neutralized.
            csv_writer.write_record(row.iter().map(|cell| match cell {
                Cell::Text(text) => escape_csv_formula(text).into_owned(),
                Cell::Formula(formula) => escape_csv_formula(formula).into_owned(),
                other => other.to_string_value(),
            }))?;
        }
        let mut writer = csv_writer
            .into_inner()
            .map_err(|error| ExcelError::Io(error.into_error()))?;
        writer.flush()?;
        Ok(writer)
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
    fn date_parts_convert_both_ways() {
        for (serial, parts) in [
            (0.0, (1899, 12, 31, 0, 0, 0)),
            (1.0, (1900, 1, 1, 0, 0, 0)),
            (59.0, (1900, 2, 28, 0, 0, 0)),
            (61.0, (1900, 3, 1, 0, 0, 0)),
            (44927.5, (2023, 1, 1, 12, 0, 0)),
            (2_958_465.0, (9999, 12, 31, 0, 0, 0)),
        ] {
            assert_eq!(excel_serial_to_date_parts(serial), Some(parts));
            let (y, mo, d, h, mi, sec) = parts;
            assert_eq!(
                date_parts_to_excel_serial(y, mo, d, h, mi, sec),
                Some(serial)
            );
        }
        assert_eq!(date_parts_to_excel_serial(2023, 2, 29, 0, 0, 0), None);
        assert_eq!(
            date_parts_to_excel_serial(2024, 2, 29, 0, 0, 0).map(excel_serial_to_date_parts),
            Some(Some((2024, 2, 29, 0, 0, 0)))
        );
        assert_eq!(date_parts_to_excel_serial(1899, 12, 30, 0, 0, 0), None);
        assert_eq!(date_parts_to_excel_serial(9999, 12, 31, 1, 0, 0), None);
        assert_eq!(date_parts_to_excel_serial(2023, 13, 1, 0, 0, 0), None);
        assert_eq!(date_parts_to_excel_serial(2023, 1, 1, 24, 0, 0), None);
    }

    #[test]
    fn string_rows_and_rows_as_maps() {
        let sheet = Sheet::from_string_rows(
            "People",
            vec![
                vec!["name".to_string(), "age".to_string(), "city".to_string()],
                vec!["Ada".to_string(), "36".to_string(), "London".to_string()],
                vec![
                    "Grace".to_string(),
                    "28".to_string(),
                    "New York".to_string(),
                ],
            ],
            true,
        );
        assert_eq!(sheet.string_rows()[1][0], "Ada");
        let maps = sheet.rows_as_maps();
        assert_eq!(maps.len(), 2);
        assert_eq!(maps[0]["name"], "Ada");
        assert_eq!(maps[0]["age"], "36");
        assert_eq!(maps[1]["city"], "New York");
    }

    #[test]
    fn rows_as_maps_on_an_empty_sheet_is_empty() {
        assert!(Sheet::new("S").rows_as_maps().is_empty());
    }

    #[test]
    fn rows_as_maps_pads_short_rows_and_drops_extra_cells() {
        let sheet = Sheet::from_string_rows(
            "S",
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["1".to_string()],
                vec!["2".to_string(), "3".to_string(), "4".to_string()],
            ],
            true,
        );
        let maps = sheet.rows_as_maps();
        assert_eq!(maps[0]["a"], "1");
        assert_eq!(maps[0]["b"], "");
        assert_eq!(maps[1]["a"], "2");
        assert_eq!(maps[1]["b"], "3");
        assert!(!maps[1].contains_key("4"));
    }

    #[test]
    fn rows_as_maps_with_duplicate_headings_keeps_the_last_value() {
        let sheet = Sheet::from_string_rows(
            "S",
            vec![
                vec!["a".to_string(), "a".to_string()],
                vec!["1".to_string(), "2".to_string()],
            ],
            true,
        );
        assert_eq!(sheet.rows_as_maps()[0]["a"], "2");
    }

    #[test]
    fn escape_csv_formula_exempts_plain_numbers() {
        assert_eq!(escape_csv_formula("-42"), "-42");
        assert_eq!(escape_csv_formula("+42"), "+42");
        assert_eq!(escape_csv_formula("-0.5"), "-0.5");
        assert_eq!(escape_csv_formula("-2+3"), "'-2+3");
        assert_eq!(escape_csv_formula("=2+5"), "'=2+5");
        assert_eq!(escape_csv_formula("safe"), "safe");
        for prefix in [
            '\u{034f}',
            '\u{061c}',
            '\u{180e}',
            '\u{fe00}',
            '\u{fe0f}',
            '\u{e0001}',
            '\u{e0020}',
            '\u{e0100}',
        ] {
            let value = format!("{prefix}=2+5");
            assert_eq!(escape_csv_formula(&value), format!("'{value}"), "{value:?}");
        }
    }

    #[test]
    fn row_limit_is_enforced() {
        let sheet =
            Spreadsheet::from_rows("S", ["n"], (0..5).map(|n| vec![Cell::Number(n as f64)]));
        let bytes = sheet.to_xlsx_bytes().unwrap();
        assert!(Spreadsheet::from_xlsx_bytes_with_limits(
            &bytes,
            true,
            ReadLimits::new().max_rows(10)
        )
        .is_ok());
        assert!(matches!(
            Spreadsheet::from_xlsx_bytes_with_limits(&bytes, true, ReadLimits::new().max_rows(3)),
            Err(ExcelError::TooManyRows { rows: 6, max: 3 })
        ));
        let csv = sheet.to_csv_string(None).unwrap();
        assert!(matches!(
            Spreadsheet::from_csv_bytes_with_limits(
                csv.as_bytes(),
                b',',
                true,
                ReadLimits::new().max_rows(3)
            ),
            Err(ExcelError::TooManyRows { .. })
        ));
    }

    #[test]
    fn security_uncompressed_check_refuses_unopenable_entries() {
        // A zip whose entry is flagged encrypted cannot be opened
        // for the size check; it must be refused, not skipped.
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            zip.start_file("a.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"hello").unwrap();
            zip.finish().unwrap();
        }
        let mut bytes = buffer.into_inner();
        // Set the encrypted flag (bit 0) in local and central headers.
        bytes[6] |= 0x01;
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[central + 8] |= 0x01;
        let err =
            check_uncompressed_size(&bytes, ReadLimits::new().max_uncompressed_bytes(1_000_000))
                .unwrap_err();
        assert!(matches!(err, ExcelError::InvalidFormat(_)), "got {err:?}");
    }
}
