//! ODS spreadsheet read/write.
//!
//! [`Ods`] reads and writes OpenDocument Spreadsheet (`.ods`) files,
//! the format used by LibreOffice Calc. Files are ZIP archives whose
//! `content.xml` holds the tables; this crate reads that XML with
//! quick-xml and writes a minimal valid ODS document with the `zip`
//! crate.
//!
//! The string API reads and writes sheets of strings: every cell comes
//! back as its display value, so a number reads back as `"36"`, a date
//! as its stored ISO value, and a formula as its cached result. The
//! typed API ([`Cell`], [`TypedSheet`]) keeps numbers, booleans, dates,
//! and formulas distinct, and writes them back as typed cells.
//!
//! Only the first sheet is read by [`Ods::read`]; use
//! [`Ods::read_workbook`] for every sheet, [`Ods::sheet_names`] to list
//! them, and [`Ods::read_sheet`] to pick one by name.
//!
//! Files from untrusted sources are bounded by [`ReadLimits`]: the
//! decompressed `content.xml`, the file itself, the row, column, and
//! total-cell counts are all capped, so a zip bomb or a repeated-cell
//! blowup is rejected instead of exhausting memory. The archive is
//! never extracted to disk, so there is no zip-slip path.
//!
//! ```rust
//! use rupirate_spreadsheet_ods::Ods;
//!
//! let rows = vec![
//!     vec!["name".to_string(), "age".to_string()],
//!     vec!["Ada".to_string(), "36".to_string()],
//! ];
//! Ods::write("/tmp/people.ods", "People", &rows).unwrap();
//! let sheet = Ods::read("/tmp/people.ods").unwrap();
//! assert_eq!(sheet.rows, rows);
//! ```

use std::io::{Cursor, Read, Write};
use std::path::Path;
use thiserror::Error;

/// Errors that can occur while reading or writing an ODS file.
#[derive(Debug, Error)]
pub enum OdsError {
    /// The file could not be read.
    #[error("could not read ODS file {path}: {source}")]
    Unreadable {
        /// The file path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file could not be written.
    #[error("could not write ODS file {path}: {source}")]
    Unwritable {
        /// The file path.
        path: String,
        /// The underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not a valid ODS archive, or a read/write limit was
    /// exceeded.
    #[error("invalid ODS file: {0}")]
    Invalid(String),
    /// A ZIP archive error.
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// An XML error while parsing `content.xml`.
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
    /// A plain I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// A sheet of rows, each row a list of cell values as strings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    /// The sheet's name.
    pub name: String,
    /// Rows of cell values.
    pub rows: Vec<Vec<String>>,
}

impl Sheet {
    /// Build a sheet from a name and rows.
    pub fn new(name: impl Into<String>, rows: Vec<Vec<String>>) -> Self {
        Self {
            name: name.into(),
            rows,
        }
    }
}

/// A workbook: every sheet in the file, in workbook order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Workbook {
    /// The sheets, in workbook order.
    pub sheets: Vec<Sheet>,
}

impl Workbook {
    /// Build a workbook from sheets.
    pub fn new(sheets: Vec<Sheet>) -> Self {
        Self { sheets }
    }

    /// Build a workbook with a single sheet.
    pub fn single(sheet: Sheet) -> Self {
        Self {
            sheets: vec![sheet],
        }
    }

    /// The sheet with this name, if the workbook has one.
    pub fn sheet(&self, name: &str) -> Option<&Sheet> {
        self.sheets.iter().find(|s| s.name == name)
    }

    /// The sheet names, in workbook order.
    pub fn sheet_names(&self) -> Vec<String> {
        self.sheets.iter().map(|s| s.name.clone()).collect()
    }
}

/// One typed cell value.
///
/// The string API flattens every cell to its display value; this enum
/// keeps the type, so a number stays a number, a boolean stays a
/// boolean, and a formula keeps its formula text next to its cached
/// result.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// Plain text. A value that starts with `=`, `+`, `-`, or `@` is
    /// still plain text: it is stored as a string cell, never executed.
    Text(String),
    /// A floating point number.
    Number(f64),
    /// A boolean.
    Boolean(bool),
    /// A date, datetime, or duration, as the ISO string stored in the
    /// file (for example `"2026-12-08"` or `"2026-12-08T09:30:00"`).
    Date(String),
    /// A formula cell. `formula` is the ODF formula string exactly as
    /// stored (including its namespace prefix, for example
    /// `"of:=SUM([.A1:.A2])"`); `value` is the cached result shown
    /// when the formula is not recalculated.
    Formula {
        /// The formula text.
        formula: String,
        /// The cached result.
        value: String,
    },
}

impl Cell {
    /// The display value of the cell: the text itself, the number
    /// formatted as Rust formats an `f64`, `"true"` or `"false"`, the
    /// date string, or the formula's cached result.
    pub fn to_display_string(&self) -> String {
        match self {
            Cell::Text(s) => s.clone(),
            Cell::Number(n) => format!("{n}"),
            Cell::Boolean(b) => b.to_string(),
            Cell::Date(d) => d.clone(),
            Cell::Formula { value, .. } => value.clone(),
        }
    }
}

impl std::fmt::Display for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_display_string())
    }
}

impl From<String> for Cell {
    fn from(value: String) -> Self {
        Cell::Text(value)
    }
}

impl From<&str> for Cell {
    fn from(value: &str) -> Self {
        Cell::Text(value.to_string())
    }
}

impl From<f64> for Cell {
    fn from(value: f64) -> Self {
        Cell::Number(value)
    }
}

impl From<bool> for Cell {
    fn from(value: bool) -> Self {
        Cell::Boolean(value)
    }
}

/// A sheet of typed cells.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypedSheet {
    /// The sheet's name.
    pub name: String,
    /// Rows of typed cell values.
    pub rows: Vec<Vec<Cell>>,
}

impl TypedSheet {
    /// Build a typed sheet from a name and rows.
    pub fn new(name: impl Into<String>, rows: Vec<Vec<Cell>>) -> Self {
        Self {
            name: name.into(),
            rows,
        }
    }

    /// The same sheet flattened to strings, using each cell's display
    /// value.
    pub fn as_strings(&self) -> Sheet {
        Sheet {
            name: self.name.clone(),
            rows: self
                .rows
                .iter()
                .map(|row| row.iter().map(Cell::to_display_string).collect())
                .collect(),
        }
    }
}

/// A workbook of typed sheets, in workbook order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypedWorkbook {
    /// The sheets, in workbook order.
    pub sheets: Vec<TypedSheet>,
}

impl TypedWorkbook {
    /// Build a typed workbook from sheets.
    pub fn new(sheets: Vec<TypedSheet>) -> Self {
        Self { sheets }
    }

    /// Build a typed workbook with a single sheet.
    pub fn single(sheet: TypedSheet) -> Self {
        Self {
            sheets: vec![sheet],
        }
    }

    /// The sheet with this name, if the workbook has one.
    pub fn sheet(&self, name: &str) -> Option<&TypedSheet> {
        self.sheets.iter().find(|s| s.name == name)
    }

    /// The sheet names, in workbook order.
    pub fn sheet_names(&self) -> Vec<String> {
        self.sheets.iter().map(|s| s.name.clone()).collect()
    }
}

/// Maximum decompressed size of `content.xml` accepted when reading
/// (32 MiB). A larger entry is rejected without being fully read: a
/// small archive can expand to gigabytes (zip bomb), and parsing that
/// much XML would exhaust memory.
pub const MAX_CONTENT_XML_BYTES: usize = 32 * 1024 * 1024;

/// Maximum number of rows accepted in a sheet (1,048,576, the standard
/// Excel/ODS row ceiling). A sheet with more rows is rejected.
pub const MAX_ROWS: usize = 1_048_576;

/// Maximum number of columns accepted in a row (16,384, the standard
/// Excel column ceiling). A row with more columns, including columns
/// produced by `table:number-columns-repeated`, is rejected.
pub const MAX_COLUMNS: usize = 16_384;

/// Maximum total cells accepted in a sheet (4,194,304). Repeated cells
/// count toward this total, so a single repeated cell cannot inflate a
/// sheet past the cap.
pub const MAX_CELLS: usize = 4_194_304;

/// Maximum file size accepted when reading from a path (256 MiB).
/// Files larger than this are refused before they are read. Pass
/// `max_file_bytes: None` in [`ReadLimits`] to turn the check off;
/// `read_bytes` never applies it because the bytes are already in
/// memory.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Limits for reading files from untrusted sources.
///
/// Every limit has a default from the `MAX_*` constants. Set a field
/// to a smaller value to tighten it, or to `None` for
/// `max_file_bytes` to turn that one check off. The other caps cannot
/// be turned off: an uncapped read of a hostile file can exhaust
/// memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadLimits {
    /// Refuse a `content.xml` entry larger than this many bytes.
    pub max_content_xml_bytes: usize,
    /// Refuse a sheet with more rows than this.
    pub max_rows: usize,
    /// Refuse a row with more columns than this.
    pub max_columns: usize,
    /// Refuse a sheet with more cells than this in total.
    pub max_cells: usize,
    /// Refuse a file larger than this many bytes. `None` means no
    /// limit. Only applies to the `read` methods that take a path.
    pub max_file_bytes: Option<u64>,
}

impl Default for ReadLimits {
    fn default() -> Self {
        Self {
            max_content_xml_bytes: MAX_CONTENT_XML_BYTES,
            max_rows: MAX_ROWS,
            max_columns: MAX_COLUMNS,
            max_cells: MAX_CELLS,
            max_file_bytes: Some(MAX_FILE_BYTES),
        }
    }
}

impl ReadLimits {
    /// Limits with every cap at its default.
    pub fn new() -> Self {
        Self::default()
    }

    /// Refuse a `content.xml` entry larger than `max` bytes.
    pub fn with_max_content_xml_bytes(mut self, max: usize) -> Self {
        self.max_content_xml_bytes = max;
        self
    }

    /// Refuse a sheet with more than `max` rows.
    pub fn with_max_rows(mut self, max: usize) -> Self {
        self.max_rows = max;
        self
    }

    /// Refuse a row with more than `max` columns.
    pub fn with_max_columns(mut self, max: usize) -> Self {
        self.max_columns = max;
        self
    }

    /// Refuse a sheet with more than `max` cells in total.
    pub fn with_max_cells(mut self, max: usize) -> Self {
        self.max_cells = max;
        self
    }

    /// Refuse a file larger than `max` bytes, or `None` for no limit.
    pub fn with_max_file_bytes(mut self, max: Option<u64>) -> Self {
        self.max_file_bytes = max;
        self
    }
}

/// ODS spreadsheet I/O.
pub struct Ods;

impl Ods {
    /// Read the first sheet of an ODS file.
    pub fn read(path: impl AsRef<Path>) -> Result<Sheet, OdsError> {
        Self::read_with_limits(path, ReadLimits::default())
    }

    /// Read the first sheet of an ODS file with explicit limits.
    pub fn read_with_limits(path: impl AsRef<Path>, limits: ReadLimits) -> Result<Sheet, OdsError> {
        let bytes = read_file_checked(path.as_ref(), limits)?;
        Self::read_bytes_with_limits(&bytes, limits)
    }

    /// Read the first sheet from ODS bytes in memory.
    pub fn read_bytes(bytes: &[u8]) -> Result<Sheet, OdsError> {
        Self::read_bytes_with_limits(bytes, ReadLimits::default())
    }

    /// Read the first sheet from ODS bytes in memory with explicit
    /// limits.
    pub fn read_bytes_with_limits(bytes: &[u8], limits: ReadLimits) -> Result<Sheet, OdsError> {
        let workbook = Self::read_workbook_bytes_with_limits(bytes, limits)?;
        Ok(workbook
            .sheets
            .into_iter()
            .next()
            .unwrap_or_else(|| Sheet::new("Sheet1", Vec::new())))
    }

    /// Read every sheet of an ODS file, in workbook order.
    pub fn read_workbook(path: impl AsRef<Path>) -> Result<Workbook, OdsError> {
        Self::read_workbook_with_limits(path, ReadLimits::default())
    }

    /// Read every sheet of an ODS file with explicit limits.
    pub fn read_workbook_with_limits(
        path: impl AsRef<Path>,
        limits: ReadLimits,
    ) -> Result<Workbook, OdsError> {
        let bytes = read_file_checked(path.as_ref(), limits)?;
        Self::read_workbook_bytes_with_limits(&bytes, limits)
    }

    /// Read every sheet from ODS bytes in memory, in workbook order.
    pub fn read_workbook_bytes(bytes: &[u8]) -> Result<Workbook, OdsError> {
        Self::read_workbook_bytes_with_limits(bytes, ReadLimits::default())
    }

    /// Read every sheet from ODS bytes in memory with explicit limits.
    pub fn read_workbook_bytes_with_limits(
        bytes: &[u8],
        limits: ReadLimits,
    ) -> Result<Workbook, OdsError> {
        let xml = read_content_xml(bytes, limits)?;
        parse_content_xml(&xml, limits, ParseMode::Strings).map(|parsed| parsed.into_strings())
    }

    /// Read the first sheet of an ODS file as typed cells.
    pub fn read_typed(path: impl AsRef<Path>) -> Result<TypedSheet, OdsError> {
        Self::read_typed_with_limits(path, ReadLimits::default())
    }

    /// Read the first sheet of an ODS file as typed cells with
    /// explicit limits.
    pub fn read_typed_with_limits(
        path: impl AsRef<Path>,
        limits: ReadLimits,
    ) -> Result<TypedSheet, OdsError> {
        let bytes = read_file_checked(path.as_ref(), limits)?;
        Self::read_typed_bytes_with_limits(&bytes, limits)
    }

    /// Read the first sheet from ODS bytes in memory as typed cells.
    pub fn read_typed_bytes(bytes: &[u8]) -> Result<TypedSheet, OdsError> {
        Self::read_typed_bytes_with_limits(bytes, ReadLimits::default())
    }

    /// Read the first sheet from ODS bytes in memory as typed cells
    /// with explicit limits.
    pub fn read_typed_bytes_with_limits(
        bytes: &[u8],
        limits: ReadLimits,
    ) -> Result<TypedSheet, OdsError> {
        let workbook = Self::read_workbook_typed_bytes_with_limits(bytes, limits)?;
        Ok(workbook
            .sheets
            .into_iter()
            .next()
            .unwrap_or_else(|| TypedSheet::new("Sheet1", Vec::new())))
    }

    /// Read every sheet of an ODS file as typed cells, in workbook
    /// order.
    pub fn read_workbook_typed(path: impl AsRef<Path>) -> Result<TypedWorkbook, OdsError> {
        Self::read_workbook_typed_with_limits(path, ReadLimits::default())
    }

    /// Read every sheet of an ODS file as typed cells with explicit
    /// limits.
    pub fn read_workbook_typed_with_limits(
        path: impl AsRef<Path>,
        limits: ReadLimits,
    ) -> Result<TypedWorkbook, OdsError> {
        let bytes = read_file_checked(path.as_ref(), limits)?;
        Self::read_workbook_typed_bytes_with_limits(&bytes, limits)
    }

    /// Read every sheet from ODS bytes in memory as typed cells, in
    /// workbook order.
    pub fn read_workbook_typed_bytes(bytes: &[u8]) -> Result<TypedWorkbook, OdsError> {
        Self::read_workbook_typed_bytes_with_limits(bytes, ReadLimits::default())
    }

    /// Read every sheet from ODS bytes in memory as typed cells with
    /// explicit limits.
    pub fn read_workbook_typed_bytes_with_limits(
        bytes: &[u8],
        limits: ReadLimits,
    ) -> Result<TypedWorkbook, OdsError> {
        let xml = read_content_xml(bytes, limits)?;
        parse_content_xml(&xml, limits, ParseMode::Typed).map(|parsed| parsed.into_typed())
    }

    /// The sheet names of an ODS file, in workbook order.
    pub fn sheet_names(path: impl AsRef<Path>) -> Result<Vec<String>, OdsError> {
        Self::sheet_names_with_limits(path, ReadLimits::default())
    }

    /// The sheet names of an ODS file with explicit limits.
    pub fn sheet_names_with_limits(
        path: impl AsRef<Path>,
        limits: ReadLimits,
    ) -> Result<Vec<String>, OdsError> {
        let bytes = read_file_checked(path.as_ref(), limits)?;
        Self::sheet_names_bytes_with_limits(&bytes, limits)
    }

    /// The sheet names of ODS bytes in memory, in workbook order.
    pub fn sheet_names_bytes(bytes: &[u8]) -> Result<Vec<String>, OdsError> {
        Self::sheet_names_bytes_with_limits(bytes, ReadLimits::default())
    }

    /// The sheet names of ODS bytes in memory with explicit limits.
    pub fn sheet_names_bytes_with_limits(
        bytes: &[u8],
        limits: ReadLimits,
    ) -> Result<Vec<String>, OdsError> {
        let xml = read_content_xml(bytes, limits)?;
        parse_content_xml(&xml, limits, ParseMode::NamesOnly).map(|parsed| parsed.names)
    }

    /// Read one sheet of an ODS file by name. Returns
    /// [`OdsError::Invalid`] when the file has no sheet with that
    /// name.
    pub fn read_sheet(path: impl AsRef<Path>, name: &str) -> Result<Sheet, OdsError> {
        Self::read_sheet_with_limits(path, name, ReadLimits::default())
    }

    /// Read one sheet of an ODS file by name with explicit limits.
    pub fn read_sheet_with_limits(
        path: impl AsRef<Path>,
        name: &str,
        limits: ReadLimits,
    ) -> Result<Sheet, OdsError> {
        let workbook = Self::read_workbook_with_limits(path, limits)?;
        workbook
            .sheet(name)
            .cloned()
            .ok_or_else(|| OdsError::Invalid(format!("no sheet named {name:?}")))
    }

    /// Read one sheet of an ODS file by zero-based index. Returns
    /// [`OdsError::Invalid`] when the index is out of range.
    pub fn read_sheet_at(path: impl AsRef<Path>, index: usize) -> Result<Sheet, OdsError> {
        Self::read_sheet_at_with_limits(path, index, ReadLimits::default())
    }

    /// Read one sheet of an ODS file by zero-based index with
    /// explicit limits.
    pub fn read_sheet_at_with_limits(
        path: impl AsRef<Path>,
        index: usize,
        limits: ReadLimits,
    ) -> Result<Sheet, OdsError> {
        let workbook = Self::read_workbook_with_limits(path, limits)?;
        workbook
            .sheets
            .get(index)
            .cloned()
            .ok_or_else(|| OdsError::Invalid(format!("no sheet at index {index}")))
    }

    /// Write rows as a single-sheet ODS file.
    pub fn write(
        path: impl AsRef<Path>,
        sheet_name: &str,
        rows: &[Vec<String>],
    ) -> Result<(), OdsError> {
        let path = path.as_ref();
        let bytes = Self::write_bytes(sheet_name, rows)?;
        std::fs::write(path, bytes).map_err(|e| OdsError::Unwritable {
            path: path.display().to_string(),
            source: e,
        })?;
        Ok(())
    }

    /// Build single-sheet ODS bytes in memory.
    pub fn write_bytes(sheet_name: &str, rows: &[Vec<String>]) -> Result<Vec<u8>, OdsError> {
        Self::write_workbook_bytes(&Workbook::single(Sheet::new(sheet_name, rows.to_vec())))
    }

    /// Write a workbook as an ODS file, one table per sheet.
    pub fn write_workbook(path: impl AsRef<Path>, workbook: &Workbook) -> Result<(), OdsError> {
        let path = path.as_ref();
        let bytes = Self::write_workbook_bytes(workbook)?;
        std::fs::write(path, bytes).map_err(|e| OdsError::Unwritable {
            path: path.display().to_string(),
            source: e,
        })?;
        Ok(())
    }

    /// Build multi-sheet ODS bytes in memory.
    pub fn write_workbook_bytes(workbook: &Workbook) -> Result<Vec<u8>, OdsError> {
        let xml = build_content_xml(&workbook.sheets)?;
        write_zip(&xml)
    }

    /// Write typed rows as a single-sheet ODS file.
    pub fn write_typed(
        path: impl AsRef<Path>,
        sheet_name: &str,
        rows: &[Vec<Cell>],
    ) -> Result<(), OdsError> {
        let path = path.as_ref();
        let bytes = Self::write_typed_bytes(sheet_name, rows)?;
        std::fs::write(path, bytes).map_err(|e| OdsError::Unwritable {
            path: path.display().to_string(),
            source: e,
        })?;
        Ok(())
    }

    /// Build single-sheet ODS bytes in memory from typed rows.
    pub fn write_typed_bytes(sheet_name: &str, rows: &[Vec<Cell>]) -> Result<Vec<u8>, OdsError> {
        Self::write_workbook_typed_bytes(&TypedWorkbook::single(TypedSheet::new(
            sheet_name,
            rows.to_vec(),
        )))
    }

    /// Write a typed workbook as an ODS file, one table per sheet.
    pub fn write_workbook_typed(
        path: impl AsRef<Path>,
        workbook: &TypedWorkbook,
    ) -> Result<(), OdsError> {
        let path = path.as_ref();
        let bytes = Self::write_workbook_typed_bytes(workbook)?;
        std::fs::write(path, bytes).map_err(|e| OdsError::Unwritable {
            path: path.display().to_string(),
            source: e,
        })?;
        Ok(())
    }

    /// Build multi-sheet ODS bytes in memory from typed sheets.
    pub fn write_workbook_typed_bytes(workbook: &TypedWorkbook) -> Result<Vec<u8>, OdsError> {
        let xml = build_typed_content_xml(&workbook.sheets)?;
        write_zip(&xml)
    }
}

/// Read a file, refusing it first when it exceeds the file-size limit.
fn read_file_checked(path: &Path, limits: ReadLimits) -> Result<Vec<u8>, OdsError> {
    if let Some(max) = limits.max_file_bytes {
        let len = std::fs::metadata(path)
            .map_err(|e| OdsError::Unreadable {
                path: path.display().to_string(),
                source: e,
            })?
            .len();
        if len > max {
            return Err(OdsError::Invalid(format!(
                "ODS file exceeds the {max} byte limit"
            )));
        }
    }
    std::fs::read(path).map_err(|e| OdsError::Unreadable {
        path: path.display().to_string(),
        source: e,
    })
}

/// Extract `content.xml` from ODS bytes, capped so a zip bomb cannot
/// expand unboundedly into memory.
fn read_content_xml(bytes: &[u8], limits: ReadLimits) -> Result<String, OdsError> {
    let cursor = Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| OdsError::Invalid(format!("not a ZIP archive: {e}")))?;
    let content = archive
        .by_name("content.xml")
        .map_err(|_| OdsError::Invalid("missing content.xml".to_string()))?;
    // Read through a capped reader so a zip bomb cannot expand
    // unboundedly into memory: stop one byte past the cap and reject
    // when the entry is larger.
    let mut xml = String::new();
    content
        .take((limits.max_content_xml_bytes + 1) as u64)
        .read_to_string(&mut xml)?;
    if xml.len() > limits.max_content_xml_bytes {
        return Err(OdsError::Invalid(format!(
            "content.xml exceeds the {} byte limit",
            limits.max_content_xml_bytes
        )));
    }
    Ok(xml)
}

/// Wrap a `content.xml` document in the ODS zip envelope: the mimetype
/// entry first and stored (uncompressed), per the ODF spec.
fn write_zip(content_xml: &str) -> Result<Vec<u8>, OdsError> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buffer);
        // The mimetype entry must be first and stored (uncompressed)
        // per the ODF spec.
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("mimetype", stored)?;
        zip.write_all(b"application/vnd.oasis.opendocument.spreadsheet")?;
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("content.xml", deflated)?;
        zip.write_all(content_xml.as_bytes())?;
        zip.start_file("META-INF/manifest.xml", deflated)?;
        zip.write_all(MANIFEST_XML.as_bytes())?;
        zip.finish()?;
    }
    Ok(buffer.into_inner())
}

const MANIFEST_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">
 <manifest:file-entry manifest:full-path="/" manifest:version="1.2" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/>
 <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
</manifest:manifest>"#;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Characters that are not valid in XML 1.0 text. Control characters
/// other than tab, newline, and carriage return would make the written
/// document unparseable, so they are replaced, not dropped, and the
/// replacement is documented in DOCUMENTATION.md.
fn is_valid_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r')
        || ('\u{20}'..='\u{D7FF}').contains(&c)
        || ('\u{E000}'..='\u{FFFD}').contains(&c)
        || ('\u{10000}'..='\u{10FFFF}').contains(&c)
}

/// Replace characters that cannot appear in XML 1.0 with U+FFFD.
fn sanitize_xml_text(s: &str) -> String {
    if s.chars().all(is_valid_xml_char) {
        return s.to_string();
    }
    s.chars()
        .map(|c| if is_valid_xml_char(c) { c } else { '\u{FFFD}' })
        .collect()
}

/// A sheet name as it may appear in the `table:name` attribute:
/// sanitized, and rejected when empty. An empty name produces an ODS
/// file LibreOffice refuses to open.
fn checked_sheet_name(name: &str) -> Result<String, OdsError> {
    let clean = sanitize_xml_text(name);
    if clean.is_empty() {
        return Err(OdsError::Invalid(
            "sheet name must not be empty".to_string(),
        ));
    }
    Ok(clean)
}

/// A cell value is written as a float only when it parses to a finite
/// number. `NaN`, `inf`, and overflowing exponents such as `1e999`
/// parse as floats in Rust but are not valid ODF doubles, so they stay
/// strings.
fn as_finite_float(cell: &str) -> Option<f64> {
    cell.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn string_cell_xml(cell: &str) -> String {
    let clean = sanitize_xml_text(cell);
    if !clean.is_empty() {
        // The original literal is written as office:value, not the
        // normalized number, so "1e2" reads back as "1e2" and not
        // "100". Every literal Rust parses to a finite float is also
        // a valid ODF double literal.
        if as_finite_float(&clean).is_some() {
            return format!(
                "<table:table-cell office:value-type=\"float\" office:value=\"{clean}\"><text:p>{}</text:p></table:table-cell>",
                xml_escape(&clean)
            );
        }
    }
    format!(
        "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
        xml_escape(&clean)
    )
}

fn typed_cell_xml(cell: &Cell) -> String {
    match cell {
        Cell::Text(text) => string_cell_xml(text),
        Cell::Number(number) => {
            if number.is_finite() {
                format!(
                    "<table:table-cell office:value-type=\"float\" office:value=\"{number}\"><text:p>{number}</text:p></table:table-cell>"
                )
            } else {
                // A non-finite number has no ODF representation; store
                // its text so the value survives the round trip.
                string_cell_xml(&number.to_string())
            }
        }
        Cell::Boolean(value) => format!(
            "<table:table-cell office:value-type=\"boolean\" office:boolean-value=\"{value}\"><text:p>{value}</text:p></table:table-cell>"
        ),
        Cell::Date(value) => {
            let clean = sanitize_xml_text(value);
            format!(
                "<table:table-cell office:value-type=\"date\" office:date-value=\"{}\"><text:p>{}</text:p></table:table-cell>",
                xml_escape(&clean),
                xml_escape(&clean)
            )
        }
        Cell::Formula { formula, value } => {
            let clean_formula = sanitize_xml_text(formula);
            let clean_value = sanitize_xml_text(value);
            // Keep the cached value's literal spelling, as the string
            // writer does, so "1e2" reads back as "1e2" and not "100".
            let value_attr = match as_finite_float(&clean_value) {
                Some(_) => format!(
                    " office:value-type=\"float\" office:value=\"{clean_value}\""
                ),
                None => " office:value-type=\"string\"".to_string(),
            };
            format!(
                "<table:table-cell table:formula=\"{}\"{}><text:p>{}</text:p></table:table-cell>",
                xml_escape(&clean_formula),
                value_attr,
                xml_escape(&clean_value)
            )
        }
    }
}

fn build_content_xml(sheets: &[Sheet]) -> Result<String, OdsError> {
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2">
<office:body><office:spreadsheet>"#,
    );
    for sheet in sheets {
        if sheet.rows.len() > MAX_ROWS {
            return Err(OdsError::Invalid(format!(
                "sheet has more than {MAX_ROWS} rows"
            )));
        }
        xml.push_str("<table:table table:name=\"");
        xml.push_str(&xml_escape(&checked_sheet_name(&sheet.name)?));
        xml.push_str("\">");
        for row in &sheet.rows {
            xml.push_str("<table:table-row>");
            for cell in row {
                xml.push_str(&string_cell_xml(cell));
            }
            xml.push_str("</table:table-row>");
        }
        xml.push_str("</table:table>");
    }
    xml.push_str("</office:spreadsheet></office:body></office:document-content>");
    Ok(xml)
}

fn build_typed_content_xml(sheets: &[TypedSheet]) -> Result<String, OdsError> {
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2">
<office:body><office:spreadsheet>"#,
    );
    for sheet in sheets {
        if sheet.rows.len() > MAX_ROWS {
            return Err(OdsError::Invalid(format!(
                "sheet has more than {MAX_ROWS} rows"
            )));
        }
        xml.push_str("<table:table table:name=\"");
        xml.push_str(&xml_escape(&checked_sheet_name(&sheet.name)?));
        xml.push_str("\">");
        for row in &sheet.rows {
            xml.push_str("<table:table-row>");
            for cell in row {
                xml.push_str(&typed_cell_xml(cell));
            }
            xml.push_str("</table:table-row>");
        }
        xml.push_str("</table:table>");
    }
    xml.push_str("</office:spreadsheet></office:body></office:document-content>");
    Ok(xml)
}

/// Resolve an XML entity reference (the name after `&`, before `;`)
/// to the character it stands for. Unknown entities are kept
/// literally (`&nbsp;` stays `&nbsp;`) instead of being silently
/// dropped, so no text is lost.
fn resolve_entity(name: &str) -> String {
    match name {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        _ => {
            if let Some(rest) = name.strip_prefix('#') {
                let (digits, radix) =
                    match rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
                        Some(hex) => (hex, 16),
                        None => (rest, 10),
                    };
                if let Some(c) = u32::from_str_radix(digits, radix)
                    .ok()
                    .and_then(char::from_u32)
                {
                    return c.to_string();
                }
            }
            format!("&{name};")
        }
    }
}

/// How much of `content.xml` to keep while parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseMode {
    /// Full string sheets.
    Strings,
    /// Full typed sheets.
    Typed,
    /// Sheet names only; rows and cells are skipped.
    NamesOnly,
}

/// The result of parsing `content.xml`.
struct Parsed {
    /// Sheet names, in workbook order.
    names: Vec<String>,
    /// String sheets, when the mode asked for them.
    strings: Vec<Sheet>,
    /// Typed sheets, when the mode asked for them.
    typed: Vec<TypedSheet>,
}

impl Parsed {
    fn into_strings(self) -> Workbook {
        Workbook {
            sheets: self.strings,
        }
    }

    fn into_typed(self) -> TypedWorkbook {
        TypedWorkbook { sheets: self.typed }
    }
}

/// The attributes of one `table:table-cell` element that the parser
/// needs, in the form the string and typed readers both use.
#[derive(Default)]
struct CellAttrs {
    /// The display text of the cell, from `office:value`,
    /// `office:date-value`, `office:boolean-value`, or
    /// `office:time-value`, when the cell carries one.
    value: String,
    /// Whether a value attribute was present.
    has_value: bool,
    /// The ODF formula, from `table:formula`, when present.
    formula: Option<String>,
    /// The value type, from `office:value-type`, when present.
    value_type: Option<String>,
    /// `table:number-columns-repeated`, default 1.
    repeat: usize,
}

fn parse_cell_attrs(e: &quick_xml::events::BytesStart<'_>) -> CellAttrs {
    let mut attrs = CellAttrs {
        repeat: 1,
        ..Default::default()
    };
    for attr in e.attributes().flatten() {
        let key = attr.key.local_name();
        let value = attr
            .normalized_value(quick_xml::XmlVersion::Explicit1_0)
            .map(|v| v.into_owned())
            .unwrap_or_default();
        match key.as_ref() {
            "value" | "date-value" | "boolean-value" | "time-value" => {
                attrs.value = value;
                attrs.has_value = true;
            }
            "formula" => attrs.formula = Some(value),
            "value-type" => attrs.value_type = Some(value),
            "number-columns-repeated" => {
                attrs.repeat = value.parse().unwrap_or(1);
            }
            _ => {}
        }
    }
    attrs
}

/// Parse `content.xml` into the sheets it holds.
fn parse_content_xml(xml: &str, limits: ReadLimits, mode: ParseMode) -> Result<Parsed, OdsError> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut parsed = Parsed {
        names: Vec::new(),
        strings: Vec::new(),
        typed: Vec::new(),
    };
    // One in-progress sheet per mode, built up as rows arrive.
    let mut string_sheet: Option<Sheet> = None;
    let mut typed_sheet: Option<TypedSheet> = None;
    let mut current_row_strings: Option<Vec<String>> = None;
    let mut current_row_typed: Option<Vec<Cell>> = None;
    let mut current_row_repeat: usize = 1;
    // (cell text, the cell's attributes)
    let mut current_cell: Option<(String, CellAttrs)> = None;
    let mut in_table = false;
    let mut in_text_p = false;
    let mut text_p_seen = 0usize;
    let mut buf = Vec::new();

    // Push one finished row, expanding `table:number-rows-repeated`,
    // and enforce the row, column, and total-cell limits on every
    // row, not just on empty ones. `total_cells` is a running count
    // for the current sheet so the check stays O(1) per row.
    let mut total_cells: usize = 0;
    macro_rules! push_row {
        ($row_strings:expr, $row_typed:expr, $repeat:expr) => {{
            let repeat = $repeat.max(1);
            let strings_row = $row_strings.take();
            let typed_row = $row_typed.take();
            let row_len = strings_row
                .as_ref()
                .map(|r: &Vec<String>| r.len())
                .or_else(|| typed_row.as_ref().map(|r: &Vec<Cell>| r.len()))
                .unwrap_or(0);
            if row_len > limits.max_columns {
                return Err(OdsError::Invalid(format!(
                    "row has more than {} columns",
                    limits.max_columns
                )));
            }
            let sheet_rows = match mode {
                ParseMode::Strings => string_sheet.as_ref().map(|s| s.rows.len()),
                ParseMode::Typed => typed_sheet.as_ref().map(|s| s.rows.len()),
                ParseMode::NamesOnly => None,
            };
            if let Some(count) = sheet_rows {
                if count + repeat > limits.max_rows {
                    return Err(OdsError::Invalid(format!(
                        "sheet has more than {} rows",
                        limits.max_rows
                    )));
                }
                // Cells were counted once as they were pushed; a
                // repeated row adds (repeat - 1) extra copies of each.
                if total_cells + row_len * (repeat - 1) > limits.max_cells {
                    return Err(OdsError::Invalid(format!(
                        "sheet has more than {} cells",
                        limits.max_cells
                    )));
                }
                total_cells += row_len * (repeat - 1);
            }
            for _ in 0..repeat {
                if let Some(row) = &strings_row {
                    if let Some(sheet) = string_sheet.as_mut() {
                        sheet.rows.push(row.clone());
                    }
                }
                if let Some(row) = &typed_row {
                    if let Some(sheet) = typed_sheet.as_mut() {
                        sheet.rows.push(row.clone());
                    }
                }
            }
        }};
    }

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = e.name().local_name();
                match local.as_ref() {
                    "table" => {
                        if !in_table {
                            in_table = true;
                            let mut name = "Sheet1".to_string();
                            for attr in e.attributes().flatten() {
                                if attr.key.local_name().as_ref() == "name" {
                                    name = attr
                                        .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                                        .map(|v| v.into_owned())
                                        .unwrap_or_else(|_| "Sheet1".to_string());
                                }
                            }
                            parsed.names.push(name.clone());
                            total_cells = 0;
                            if mode == ParseMode::Strings {
                                string_sheet = Some(Sheet {
                                    name,
                                    rows: Vec::new(),
                                });
                            } else if mode == ParseMode::Typed {
                                typed_sheet = Some(TypedSheet {
                                    name,
                                    rows: Vec::new(),
                                });
                            }
                        }
                    }
                    "table-row" if in_table => {
                        let mut repeat = 1usize;
                        for attr in e.attributes().flatten() {
                            if attr.key.local_name().as_ref() == "number-rows-repeated" {
                                repeat = attr
                                    .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                                    .ok()
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(1);
                            }
                        }
                        current_row_repeat = repeat;
                        if mode != ParseMode::NamesOnly {
                            current_row_strings = Some(Vec::new());
                            current_row_typed = Some(Vec::new());
                        }
                    }
                    "table-cell" if in_table && mode != ParseMode::NamesOnly => {
                        let attrs = parse_cell_attrs(&e);
                        // A value attribute already holds the cell's
                        // content; text inside <text:p> is only read
                        // when there is no value attribute.
                        let text = if attrs.has_value {
                            attrs.value.clone()
                        } else {
                            String::new()
                        };
                        current_cell = Some((text, attrs));
                        text_p_seen = 0;
                    }
                    "p" if current_cell.is_some() => {
                        // A second paragraph in one cell starts a new
                        // line; the first does not add a leading one.
                        if let Some((cell, attrs)) = current_cell.as_mut() {
                            if !attrs.has_value {
                                if text_p_seen > 0 {
                                    cell.push('\n');
                                }
                                text_p_seen += 1;
                            }
                        }
                        in_text_p = true;
                    }
                    "s" if current_cell.is_some() => {
                        // <text:s> is a run of spaces; text:c says how
                        // many (default 1). quick-xml delivers the
                        // empty form as Event::Empty instead.
                        let mut count = 1usize;
                        for attr in e.attributes().flatten() {
                            if attr.key.local_name().as_ref() == "c" {
                                count = attr
                                    .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                                    .ok()
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(1);
                            }
                        }
                        if let Some((cell, attrs)) = current_cell.as_mut() {
                            if !attrs.has_value {
                                cell.push_str(&" ".repeat(count));
                            }
                        }
                    }
                    "line-break" | "tab" if current_cell.is_some() => {
                        if let Some((cell, attrs)) = current_cell.as_mut() {
                            if !attrs.has_value {
                                cell.push(if local.as_ref() == "tab" { '\t' } else { '\n' });
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let local = e.name().local_name();
                match local.as_ref() {
                    // An empty row element is a row with no cells.
                    "table-row" if in_table && mode != ParseMode::NamesOnly => {
                        let mut repeat = 1usize;
                        for attr in e.attributes().flatten() {
                            if attr.key.local_name().as_ref() == "number-rows-repeated" {
                                repeat = attr
                                    .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                                    .ok()
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(1);
                            }
                        }
                        push_row!(Some(Vec::<String>::new()), Some(Vec::<Cell>::new()), repeat);
                    }
                    // An empty cell element is an empty cell.
                    "table-cell" if in_table && mode != ParseMode::NamesOnly => {
                        let attrs = parse_cell_attrs(&e);
                        let cell = finish_cell(String::new(), &attrs);
                        push_cells(
                            &mut current_row_strings,
                            &mut current_row_typed,
                            cell,
                            attrs.repeat,
                            limits,
                            &mut total_cells,
                        )?;
                    }
                    // Empty <text:s/> and <text:line-break/> carry the
                    // same content as their Start form.
                    "s" | "line-break" | "tab" if current_cell.is_some() => {
                        let mut count = 1usize;
                        if local.as_ref() == "s" {
                            for attr in e.attributes().flatten() {
                                if attr.key.local_name().as_ref() == "c" {
                                    count = attr
                                        .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                                        .ok()
                                        .and_then(|v| v.parse().ok())
                                        .unwrap_or(1);
                                }
                            }
                        }
                        if let Some((cell, attrs)) = current_cell.as_mut() {
                            if !attrs.has_value {
                                match local.as_ref() {
                                    "s" => cell.push_str(&" ".repeat(count)),
                                    "tab" => cell.push('\t'),
                                    _ => cell.push('\n'),
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                // Text inside <text:p> is the cell's content, unless
                // the cell already got its value from a value
                // attribute (numeric cells repeat the value as text;
                // don't double it). Text outside a paragraph is only
                // kept when it is not indentation whitespace, so a
                // pretty-printed file does not pad cells with newlines
                // while a cell that holds raw text still reads.
                let text = e.into_inner().into_owned();
                if in_text_p || !text.trim().is_empty() {
                    if let Some((cell, attrs)) = current_cell.as_mut() {
                        if !attrs.has_value {
                            cell.push_str(&text);
                        }
                    }
                }
            }
            Ok(Event::GeneralRef(e)) => {
                // quick-xml delivers `&amp;` etc. as separate events.
                if let Some((cell, attrs)) = current_cell.as_mut() {
                    if !attrs.has_value {
                        cell.push_str(&resolve_entity(&e.into_inner()));
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local = e.name().local_name();
                match local.as_ref() {
                    "p" => {
                        in_text_p = false;
                    }
                    "table-cell" => {
                        if let Some((text, attrs)) = current_cell.take() {
                            let repeat = attrs.repeat;
                            let cell = finish_cell(text, &attrs);
                            push_cells(
                                &mut current_row_strings,
                                &mut current_row_typed,
                                cell,
                                repeat,
                                limits,
                                &mut total_cells,
                            )?;
                        }
                    }
                    "table-row" => {
                        let repeat = current_row_repeat;
                        current_row_repeat = 1;
                        if mode != ParseMode::NamesOnly {
                            push_row!(current_row_strings, current_row_typed, repeat);
                        }
                    }
                    "table" => {
                        // Finish this sheet and wait for the next one.
                        in_table = false;
                        finish_sheet(&mut parsed, &mut string_sheet, &mut typed_sheet, mode);
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(OdsError::Xml(e)),
            _ => {}
        }
        buf.clear();
    }

    // A document that ends without closing its table still yields the
    // sheet collected so far.
    finish_sheet(&mut parsed, &mut string_sheet, &mut typed_sheet, mode);
    Ok(parsed)
}

/// Push one finished cell into the current row, expanding
/// `table:number-columns-repeated` up to the column and total-cell
/// limits.
fn push_cells(
    row_strings: &mut Option<Vec<String>>,
    row_typed: &mut Option<Vec<Cell>>,
    cell: (String, Cell),
    repeat: usize,
    limits: ReadLimits,
    total_cells: &mut usize,
) -> Result<(), OdsError> {
    let repeat = repeat.max(1);
    // A cell outside any row (malformed input) is dropped, not
    // counted toward the cell cap.
    if row_strings.is_none() && row_typed.is_none() {
        return Ok(());
    }
    if *total_cells + repeat > limits.max_cells {
        return Err(OdsError::Invalid(format!(
            "sheet has more than {} cells",
            limits.max_cells
        )));
    }
    if let Some(row) = row_strings.as_mut() {
        if row.len() + repeat > limits.max_columns {
            return Err(OdsError::Invalid(format!(
                "row has more than {} columns",
                limits.max_columns
            )));
        }
        for _ in 0..repeat {
            row.push(cell.0.clone());
        }
    }
    if let Some(row) = row_typed.as_mut() {
        if row.len() + repeat > limits.max_columns {
            return Err(OdsError::Invalid(format!(
                "row has more than {} columns",
                limits.max_columns
            )));
        }
        for _ in 0..repeat {
            row.push(cell.1.clone());
        }
    }
    *total_cells += repeat;
    Ok(())
}

/// Turn a finished cell's text and attributes into its string form
/// and its typed form. The string form is the display value; the typed
/// form keeps the type.
fn finish_cell(text: String, attrs: &CellAttrs) -> (String, Cell) {
    let display = if attrs.has_value {
        attrs.value.clone()
    } else {
        text.clone()
    };
    let typed = match (&attrs.formula, &attrs.value_type) {
        (Some(formula), _) => Cell::Formula {
            formula: formula.clone(),
            value: display.clone(),
        },
        (None, Some(value_type)) => match value_type.as_str() {
            "float" | "percentage" | "currency" => match attrs.value.parse::<f64>() {
                Ok(number) => Cell::Number(number),
                Err(_) => Cell::Text(display.clone()),
            },
            "boolean" => match attrs.value.as_str() {
                "true" => Cell::Boolean(true),
                "false" => Cell::Boolean(false),
                _ => Cell::Text(display.clone()),
            },
            "date" | "time" => Cell::Date(display.clone()),
            _ => Cell::Text(display.clone()),
        },
        (None, None) => Cell::Text(display.clone()),
    };
    (display, typed)
}

/// Move a finished sheet into the parsed result, dropping trailing
/// empty rows (spreadsheets often pad with them).
fn finish_sheet(
    parsed: &mut Parsed,
    string_sheet: &mut Option<Sheet>,
    typed_sheet: &mut Option<TypedSheet>,
    mode: ParseMode,
) {
    if mode == ParseMode::Strings {
        if let Some(mut sheet) = string_sheet.take() {
            while sheet
                .rows
                .last()
                .is_some_and(|r| r.iter().all(|c| c.is_empty()))
            {
                sheet.rows.pop();
            }
            parsed.strings.push(sheet);
        }
    } else if mode == ParseMode::Typed {
        if let Some(mut sheet) = typed_sheet.take() {
            while sheet
                .rows
                .last()
                .is_some_and(|r| r.iter().all(|c| matches!(c, Cell::Text(t) if t.is_empty())))
            {
                sheet.rows.pop();
            }
            parsed.typed.push(sheet);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rows() -> Vec<Vec<String>> {
        vec![
            vec!["name".to_string(), "age".to_string()],
            vec!["Ada".to_string(), "36".to_string()],
            vec!["Grace".to_string(), "28".to_string()],
        ]
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rupirate-ods-{name}"))
    }

    /// Wrap a `content.xml` body in a minimal ODS zip.
    fn wrap_ods(inner: &str) -> Vec<u8> {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet><table:table table:name="S">{inner}</table:table></office:spreadsheet></office:body></office:document-content>"#
        );
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("content.xml", options).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        buffer.into_inner()
    }

    #[test]
    fn ods_round_trip() {
        let path = temp_path("test.ods");
        Ods::write(&path, "People", &sample_rows()).unwrap();
        let sheet = Ods::read(&path).unwrap();
        assert_eq!(sheet.name, "People");
        assert_eq!(sheet.rows, sample_rows());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ods_round_trip_in_memory() {
        let bytes = Ods::write_bytes("Data", &sample_rows()).unwrap();
        // The mimetype entry must be first and stored.
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "mimetype");
        let sheet = Ods::read_bytes(&bytes).unwrap();
        assert_eq!(sheet.rows, sample_rows());
    }

    #[test]
    fn ods_handles_special_characters_and_numbers() {
        let rows = vec![
            vec!["a & b".to_string(), "<tag>".to_string()],
            vec!["1.5".to_string(), "42".to_string()],
            vec!["".to_string(), "empty-first".to_string()],
        ];
        let bytes = Ods::write_bytes("S", &rows).unwrap();
        let sheet = Ods::read_bytes(&bytes).unwrap();
        assert_eq!(sheet.rows[0][0], "a & b");
        assert_eq!(sheet.rows[0][1], "<tag>");
        assert_eq!(sheet.rows[1][0], "1.5");
        assert_eq!(sheet.rows[1][1], "42");
        assert_eq!(sheet.rows[2][0], "");
        assert_eq!(sheet.rows[2][1], "empty-first");
    }

    #[test]
    fn oversized_content_xml_is_rejected_not_decompressed() {
        // SECURITY (Phase 3): a zip bomb, a tiny archive whose
        // content.xml expands past the cap, must be rejected without
        // decompressing the whole thing into memory (decompression bomb
        // / OOM via quick-xml on the expanded XML).
        let cell = "<table:table-cell><text:p>aaaaaaaaaaaaaaaaaaaa</text:p></table:table-cell>";
        let row = format!("<table:table-row>{cell}</table:table-row>");
        let mut xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet><table:table table:name="S">"#,
        );
        while xml.len() < 33 * 1024 * 1024 {
            xml.push_str(&row);
        }
        xml.push_str("</table:table></office:spreadsheet></office:body></office:document-content>");
        assert!(xml.len() > 32 * 1024 * 1024, "fixture must exceed the cap");
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("content.xml", options).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        let bomb = buffer.into_inner();
        assert!(bomb.len() < 1024 * 1024, "fixture must compress small");
        let err = Ods::read_bytes(&bomb).unwrap_err();
        assert!(
            matches!(err, OdsError::Invalid(_)),
            "oversized content.xml must be Invalid, got {err:?}"
        );
    }

    #[test]
    fn repeated_columns_expand() {
        // A hand-built content.xml with a repeated empty cell.
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2">
<office:body><office:spreadsheet><table:table table:name="T">
<table:table-row><table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell><table:table-cell table:number-columns-repeated="3" office:value-type="string"><text:p></text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>y</text:p></table:table-cell></table:table-row>
</table:table></office:spreadsheet></office:body></office:document-content>"#;
        let sheet = parse_content_xml(xml, ReadLimits::default(), ParseMode::Strings)
            .unwrap()
            .into_strings()
            .sheets
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(
            sheet.rows,
            vec![vec![
                "x".to_string(),
                "".to_string(),
                "".to_string(),
                "".to_string(),
                "y".to_string()
            ]]
        );
    }

    #[test]
    fn invalid_bytes_are_an_error() {
        assert!(matches!(
            Ods::read_bytes(b"not a zip file").unwrap_err(),
            OdsError::Invalid(_)
        ));
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(matches!(
            Ods::read("/tmp/definitely-not-an-ods-xyz.ods").unwrap_err(),
            OdsError::Unreadable { .. }
        ));
    }

    #[test]
    fn row_limit_applies_to_non_empty_rows() {
        // F1: the old parser only checked MAX_ROWS for empty rows, so
        // a sheet of 1,048,577 data rows was accepted.
        let mut inner = String::new();
        for i in 0..5 {
            inner.push_str(&format!(
                "<table:table-row><table:table-cell><text:p>{i}</text:p></table:table-cell></table:table-row>"
            ));
        }
        let limits = ReadLimits::default().with_max_rows(4);
        let err = Ods::read_bytes_with_limits(&wrap_ods(&inner), limits).unwrap_err();
        assert!(matches!(err, OdsError::Invalid(_)), "got {err:?}");
    }

    #[test]
    fn column_repeat_is_capped() {
        // F2: a single cell with number-columns-repeated="50000000"
        // used to expand to 50M strings in memory.
        let inner = r#"<table:table-row><table:table-cell table:number-columns-repeated="50000000"><text:p>x</text:p></table:table-cell></table:table-row>"#;
        let err = Ods::read_bytes(&wrap_ods(inner)).unwrap_err();
        assert!(matches!(err, OdsError::Invalid(_)), "got {err:?}");
    }

    #[test]
    fn total_cells_are_capped() {
        // Repeats that stay under the per-row column cap can still
        // blow up the sheet: 200 rows of 200 repeated cells is 40,000
        // cells, over a 1,000-cell cap.
        let mut inner = String::new();
        for _ in 0..200 {
            inner.push_str(
                r#"<table:table-row><table:table-cell table:number-columns-repeated="200"><text:p>x</text:p></table:table-cell></table:table-row>"#,
            );
        }
        let limits = ReadLimits::default().with_max_cells(1_000);
        let err = Ods::read_bytes_with_limits(&wrap_ods(&inner), limits).unwrap_err();
        assert!(matches!(err, OdsError::Invalid(_)), "got {err:?}");
    }

    #[test]
    fn repeated_rows_expand() {
        // F3: table:number-rows-repeated was ignored; the row was read
        // once instead of three times.
        let inner = r#"<table:table-row table:number-rows-repeated="3"><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row>"#;
        let sheet = Ods::read_bytes(&wrap_ods(inner)).unwrap();
        assert_eq!(
            sheet.rows,
            vec![
                vec!["a".to_string()],
                vec!["a".to_string()],
                vec!["a".to_string()],
            ]
        );
    }

    #[test]
    fn repeated_rows_are_capped() {
        let inner = r#"<table:table-row table:number-rows-repeated="100"><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row>"#;
        let limits = ReadLimits::default().with_max_rows(4);
        let err = Ods::read_bytes_with_limits(&wrap_ods(inner), limits).unwrap_err();
        assert!(matches!(err, OdsError::Invalid(_)), "got {err:?}");
    }

    #[test]
    fn spaces_line_breaks_and_paragraphs_survive() {
        // F4: <text:s>, <text:line-break/>, and a second <text:p> in
        // one cell used to vanish, so "a   b\nc" read back as "abc".
        let inner = r#"<table:table-row><table:table-cell><text:p>a<text:s text:c="3"/>b<text:line-break/>c</text:p><text:p>second</text:p></table:table-cell></table:table-row>"#;
        let sheet = Ods::read_bytes(&wrap_ods(inner)).unwrap();
        assert_eq!(sheet.rows[0][0], "a   b\nc\nsecond");
    }

    #[test]
    fn unknown_entities_are_kept_literally() {
        // F6: &nbsp; and &copy; used to be silently dropped.
        let inner = r#"<table:table-row><table:table-cell><text:p>a&nbsp;b&copy;c</text:p></table:table-cell></table:table-row>"#;
        let sheet = Ods::read_bytes(&wrap_ods(inner)).unwrap();
        assert_eq!(sheet.rows[0][0], "a&nbsp;b&copy;c");
    }

    #[test]
    fn numeric_literals_keep_their_spelling() {
        // "1e2" is written as office:value="1e2" and reads back as
        // "1e2", not normalized to "100".
        let rows = vec![vec!["1e2".to_string(), "007".to_string(), ".5".to_string()]];
        let bytes = Ods::write_bytes("S", &rows).unwrap();
        let back = Ods::read_bytes(&bytes).unwrap();
        assert_eq!(back.rows, rows);
    }

    #[test]
    fn non_finite_numbers_are_written_as_strings() {
        // F5: NaN, inf, and 1e999 used to be written as
        // office:value="NaN" / "inf", which are not valid ODF doubles.
        let rows = vec![vec![
            "NaN".to_string(),
            "inf".to_string(),
            "-inf".to_string(),
            "1e999".to_string(),
        ]];
        let bytes = Ods::write_bytes("S", &rows).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("content.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(!xml.contains("office:value=\"NaN\""), "{xml}");
        assert!(!xml.contains("office:value=\"inf\""), "{xml}");
        assert!(!xml.contains("office:value=\"1e999\""), "{xml}");
        assert!(!xml.contains("office:value=\"-inf\""), "{xml}");
        let back = Ods::read_bytes(&bytes).unwrap();
        assert_eq!(back.rows, rows);
    }

    #[test]
    fn control_characters_are_sanitized_on_write() {
        // F7: a NUL byte in a cell used to produce unparseable XML.
        let rows = vec![vec!["a\x00b\x07c".to_string()]];
        let bytes = Ods::write_bytes("S", &rows).unwrap();
        let sheet = Ods::read_bytes(&bytes).unwrap();
        assert_eq!(sheet.rows[0][0], "a\u{FFFD}b\u{FFFD}c");
    }

    #[test]
    fn empty_sheet_name_is_rejected_on_write() {
        // F8: an empty sheet name produced a file LibreOffice refuses
        // to open.
        let err = Ods::write_bytes("", &[vec!["a".to_string()]]).unwrap_err();
        assert!(matches!(err, OdsError::Invalid(_)), "got {err:?}");
    }

    #[test]
    fn too_many_rows_are_rejected_on_write() {
        let rows = vec![Vec::<String>::new(); MAX_ROWS + 1];
        let err = Ods::write_bytes("S", &rows).unwrap_err();
        assert!(matches!(err, OdsError::Invalid(_)), "got {err:?}");
    }

    #[test]
    fn file_size_limit_is_enforced() {
        let bytes = Ods::write_bytes("S", &sample_rows()).unwrap();
        let path = temp_path("size-limit.ods");
        std::fs::write(&path, &bytes).unwrap();
        let limits = ReadLimits::default().with_max_file_bytes(Some(10));
        let err = Ods::read_with_limits(&path, limits).unwrap_err();
        assert!(matches!(err, OdsError::Invalid(_)), "got {err:?}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn workbook_round_trip_and_sheet_selection() {
        let workbook = Workbook::new(vec![
            Sheet::new("One", vec![vec!["1".to_string()]]),
            Sheet::new("Two", vec![vec!["2".to_string()]]),
        ]);
        let bytes = Ods::write_workbook_bytes(&workbook).unwrap();
        let back = Ods::read_workbook_bytes(&bytes).unwrap();
        assert_eq!(back, workbook);
        assert_eq!(Ods::sheet_names_bytes(&bytes).unwrap(), vec!["One", "Two"]);
        // read() still returns the first sheet only.
        assert_eq!(Ods::read_bytes(&bytes).unwrap().name, "One");

        let path = temp_path("workbook.ods");
        Ods::write_workbook(&path, &workbook).unwrap();
        assert_eq!(
            Ods::read_sheet(&path, "Two").unwrap().rows,
            vec![vec!["2".to_string()]]
        );
        assert_eq!(Ods::read_sheet_at(&path, 1).unwrap().name, "Two");
        assert!(matches!(
            Ods::read_sheet(&path, "Nope").unwrap_err(),
            OdsError::Invalid(_)
        ));
        assert!(matches!(
            Ods::read_sheet_at(&path, 5).unwrap_err(),
            OdsError::Invalid(_)
        ));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn typed_cells_round_trip() {
        let rows = vec![vec![
            Cell::Text("name".to_string()),
            Cell::Number(36.5),
            Cell::Boolean(true),
            Cell::Date("2026-12-08".to_string()),
            Cell::Formula {
                formula: "of:=SUM([.A1:.A2])".to_string(),
                value: "3".to_string(),
            },
            Cell::Text("=2+2".to_string()),
        ]];
        let bytes = Ods::write_typed_bytes("T", &rows).unwrap();
        let back = Ods::read_typed_bytes(&bytes).unwrap();
        assert_eq!(back.rows, rows);
        // The string reader sees the cached values, and the
        // formula-looking text cell stays a literal string.
        let strings = Ods::read_bytes(&bytes).unwrap();
        assert_eq!(
            strings.rows[0],
            vec!["name", "36.5", "true", "2026-12-08", "3", "=2+2"]
        );
    }

    #[test]
    fn typed_reader_keeps_types_from_foreign_files() {
        let inner = r#"<table:table-row><table:table-cell office:value-type="boolean" office:boolean-value="false"><text:p>FALSE()</text:p></table:table-cell><table:table-cell office:value-type="date" office:date-value="2026-01-15"><text:p>2026-01-15</text:p></table:table-cell><table:table-cell table:formula="of:=1+2" office:value-type="float" office:value="3"><text:p>3</text:p></table:table-cell><table:table-cell office:value-type="percentage" office:value="0.5"><text:p>50%</text:p></table:table-cell></table:table-row>"#;
        let sheet = Ods::read_typed_bytes(&wrap_ods(inner)).unwrap();
        assert_eq!(
            sheet.rows[0],
            vec![
                Cell::Boolean(false),
                Cell::Date("2026-01-15".to_string()),
                Cell::Formula {
                    formula: "of:=1+2".to_string(),
                    value: "3".to_string(),
                },
                Cell::Number(0.5),
            ]
        );
    }

    #[test]
    fn formula_cached_value_keeps_its_spelling() {
        let rows = vec![vec![Cell::Formula {
            formula: "of:=1+2".to_string(),
            value: "1e2".to_string(),
        }]];
        let bytes = Ods::write_typed_bytes("S", &rows).unwrap();
        let back = Ods::read_typed_bytes(&bytes).unwrap();
        assert_eq!(back.rows, rows);
    }

    #[test]
    fn non_finite_typed_number_is_stored_as_text() {
        let rows = vec![vec![Cell::Number(f64::INFINITY)]];
        let bytes = Ods::write_typed_bytes("S", &rows).unwrap();
        let back = Ods::read_typed_bytes(&bytes).unwrap();
        assert_eq!(back.rows[0][0], Cell::Text("inf".to_string()));
    }
}
