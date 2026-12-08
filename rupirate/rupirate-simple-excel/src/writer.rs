//! Writing spreadsheets: the [`SimpleExcelWriter`] builder and the
//! low-level write helpers used by [`SimpleExcel`](crate::SimpleExcel).

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::SimpleExcelError;
use crate::extension_of;
use crate::sheet::Sheet;

/// Escape one CSV field against formula injection (OWASP "CSV
/// Injection"): when the value's first character after any leading
/// spaces, tabs, carriage returns, or newlines is `=`, `+`, `-`, `@`,
/// `|`, or `%`, prefix it with a single quote so spreadsheet apps treat
/// it as text rather than executing it as a formula.
///
/// Plain numbers are never escaped: `-42` and `+42` are numbers, not
/// formulas, and escaping them would corrupt the data on round-trip.
/// Anything that is not a plain finite number but starts with a trigger
/// character (`-2+3`, `=2+5`, `@SUM(1+1)`) is escaped.
pub fn escape_csv_formula(value: &str) -> std::borrow::Cow<'_, str> {
    let first = value
        .chars()
        .find(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'));
    match first {
        Some('=') | Some('+') | Some('-') | Some('@') | Some('|') | Some('%') => {
            // A plain number is not a formula: leave `-42` alone.
            let trimmed = value.trim_start_matches([' ', '\t', '\r', '\n']);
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

/// One sheet inside a [`SimpleExcelWriter`]: an optional header plus
/// data rows.
#[derive(Debug, Clone)]
struct WriterSheet {
    name: String,
    header: Option<Vec<String>>,
    rows: Vec<Vec<String>>,
}

impl WriterSheet {
    fn new(name: String) -> Self {
        Self {
            name,
            header: None,
            rows: Vec::new(),
        }
    }

    /// The rows as written: the header first, when one is set, then the
    /// data rows.
    fn effective_rows(&self) -> Vec<Vec<String>> {
        let mut out = Vec::with_capacity(self.rows.len() + 1);
        if let Some(header) = &self.header {
            out.push(header.clone());
        }
        out.extend(self.rows.iter().cloned());
        out
    }
}

/// A fluent writer for one spreadsheet file.
///
/// This mirrors Spatie's `SimpleExcelWriter`: create it for a path, add
/// rows, then call [`write`](Self::write) to save the file or
/// [`write_to`](Self::write_to) to stream it into any writer, such as an
/// HTTP response body.
///
/// ```rust
/// use rupirate_simple_excel::SimpleExcelWriter;
///
/// let path = std::env::temp_dir().join("rupirate-simple-excel-doctest.csv");
/// SimpleExcelWriter::create(&path)
///     .add_row(["name", "age"])
///     .add_row(["Ada", "36"])
///     .write()
///     .unwrap();
/// let _ = std::fs::remove_file(&path);
/// ```
///
/// Rows added with [`add_row_map`](Self::add_row_map) set the header
/// automatically from the first row's keys, in the order given. Pass the
/// pairs as an array or a vector so the order is stable; a `HashMap`
/// iterates in an arbitrary order.
#[derive(Debug, Clone)]
pub struct SimpleExcelWriter {
    path: PathBuf,
    sheets: Vec<WriterSheet>,
    has_header: bool,
    delimiter: u8,
    quote: u8,
    bom: bool,
    bold_header: bool,
}

impl SimpleExcelWriter {
    /// Create a writer for the file at `path`. The format is detected
    /// from the extension: `.csv` or `.xlsx`. CSV files get a UTF-8 byte
    /// order mark; use [`create_without_bom`](Self::create_without_bom)
    /// to skip it.
    pub fn create(path: impl AsRef<Path>) -> Self {
        Self::with_bom(path, true)
    }

    /// Create a writer that writes CSV files without a byte order mark.
    pub fn create_without_bom(path: impl AsRef<Path>) -> Self {
        Self::with_bom(path, false)
    }

    fn with_bom(path: impl AsRef<Path>, bom: bool) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            sheets: vec![WriterSheet::new("Sheet1".to_string())],
            has_header: true,
            delimiter: b',',
            quote: b'"',
            bom,
            bold_header: false,
        }
    }

    /// Add one row of values to the current sheet.
    pub fn add_row<I, S>(mut self, row: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.current_mut()
            .rows
            .push(row.into_iter().map(Into::into).collect());
        self
    }

    /// Add one row as ordered `("header", "value")` pairs to the current
    /// sheet. When no header is set yet and headers are enabled, the
    /// first row's keys become the header, in the order given. Later rows
    /// are ordered by that header; values for missing keys are empty.
    pub fn add_row_map<I, K, V>(mut self, row: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let pairs: Vec<(String, String)> =
            row.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
        let has_header = self.has_header;
        let current = self.current_mut();
        if current.header.is_none() && has_header && current.rows.is_empty() {
            current.header = Some(pairs.iter().map(|(k, _)| k.clone()).collect());
        }
        let values = match &current.header {
            Some(header) => header
                .iter()
                .map(|name| {
                    pairs
                        .iter()
                        .find(|(k, _)| k == name)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default()
                })
                .collect(),
            None => pairs.into_iter().map(|(_, v)| v).collect(),
        };
        current.rows.push(values);
        self
    }

    /// Add several rows of values to the current sheet.
    pub fn add_rows<I, R, S>(mut self, rows: I) -> Self
    where
        I: IntoIterator<Item = R>,
        R: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for row in rows {
            self = self.add_row(row);
        }
        self
    }

    /// Set the header row of the current sheet explicitly.
    pub fn add_header<I, S>(mut self, header: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.current_mut().header = Some(header.into_iter().map(Into::into).collect());
        self
    }

    /// Write no header row. Clears any header set so far and stops
    /// [`add_row_map`](Self::add_row_map) from creating one.
    pub fn no_header_row(mut self) -> Self {
        self.has_header = false;
        for sheet in &mut self.sheets {
            sheet.header = None;
        }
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

    /// Render the header row bold in XLSX files. CSV files ignore this.
    pub fn set_header_bold(mut self, bold: bool) -> Self {
        self.bold_header = bold;
        self
    }

    /// Add a new sheet and make it current. XLSX files write every
    /// sheet; CSV files write the first sheet only.
    pub fn add_new_sheet(mut self, name: impl Into<String>) -> Self {
        self.sheets.push(WriterSheet::new(name.into()));
        self
    }

    /// Rename the current sheet.
    pub fn name_current_sheet(mut self, name: impl Into<String>) -> Self {
        self.current_mut().name = name.into();
        self
    }

    /// The path this writer writes to.
    pub fn get_path(&self) -> &Path {
        &self.path
    }

    /// Write the file to disk, dispatching on the extension (`.csv` or
    /// `.xlsx`).
    pub fn write(&self) -> Result<(), SimpleExcelError> {
        match extension_of(&self.path).as_str() {
            "csv" => write_csv_rows_to_path(
                &self.path,
                &self.sheets[0].effective_rows(),
                self.delimiter,
                self.quote,
                self.bom,
            ),
            "xlsx" => {
                write_xlsx_sheets_to_file(&self.path, &self.effective_sheets(), self.bold_header)
            }
            _ => Err(SimpleExcelError::UnsupportedFormat(
                self.path.display().to_string(),
            )),
        }
    }

    /// Write the file into any writer, such as an HTTP response body.
    /// The format is still picked from the path's extension, so keep the
    /// filename right even though no file is created. The writer is not
    /// closed.
    pub fn write_to<W: Write>(&self, writer: W) -> Result<W, SimpleExcelError> {
        match extension_of(&self.path).as_str() {
            "csv" => write_csv_rows_to(
                writer,
                &self.sheets[0].effective_rows(),
                self.delimiter,
                self.quote,
                self.bom,
            ),
            "xlsx" => {
                write_xlsx_sheets_to_writer(writer, &self.effective_sheets(), self.bold_header)
            }
            _ => Err(SimpleExcelError::UnsupportedFormat(
                self.path.display().to_string(),
            )),
        }
    }

    fn current_mut(&mut self) -> &mut WriterSheet {
        self.sheets.last_mut().expect("writer always has a sheet")
    }

    fn effective_sheets(&self) -> Vec<Sheet> {
        self.sheets
            .iter()
            .map(|sheet| Sheet::new(sheet.name.clone(), sheet.effective_rows()))
            .collect()
    }
}

/// Write rows to a CSV file.
pub(crate) fn write_csv_rows_to_path(
    path: &Path,
    rows: &[Vec<String>],
    delimiter: u8,
    quote: u8,
    bom: bool,
) -> Result<(), SimpleExcelError> {
    let file = std::fs::File::create(path).map_err(|e| SimpleExcelError::Unwritable {
        path: path.display().to_string(),
        source: e,
    })?;
    write_csv_rows_to(file, rows, delimiter, quote, bom).map_err(|e| match e {
        SimpleExcelError::Io(io_err) => SimpleExcelError::Unwritable {
            path: path.display().to_string(),
            source: io_err,
        },
        other => other,
    })?;
    Ok(())
}

/// Write rows as CSV into any writer, streaming one row at a time.
/// Cells starting with a formula trigger are quote-escaped; see
/// [`escape_csv_formula`].
pub(crate) fn write_csv_rows_to<W: Write>(
    mut writer: W,
    rows: &[Vec<String>],
    delimiter: u8,
    quote: u8,
    bom: bool,
) -> Result<W, SimpleExcelError> {
    if bom {
        writer.write_all(&[0xEF, 0xBB, 0xBF])?;
    }
    let mut csv_writer = csv::WriterBuilder::new()
        .delimiter(delimiter)
        .quote(quote)
        .flexible(true)
        .from_writer(writer);
    for row in rows {
        let escaped: Vec<String> = row
            .iter()
            .map(|cell| escape_csv_formula(cell).into_owned())
            .collect();
        csv_writer.write_record(&escaped)?;
    }
    let mut writer = csv_writer
        .into_inner()
        .map_err(|e| SimpleExcelError::Io(e.into_error()))?;
    writer.flush()?;
    Ok(writer)
}

/// Write sheets as a minimal XLSX workbook to a file: one sheet per
/// entry, inline strings, no styling or formulas except an optional bold
/// header. Rows are streamed into the zip entry one at a time instead of
/// building the whole sheet XML in memory.
pub(crate) fn write_xlsx_sheets_to_file(
    path: &Path,
    sheets: &[Sheet],
    bold_header: bool,
) -> Result<(), SimpleExcelError> {
    validate_sheet_names(sheets)?;
    let file = std::fs::File::create(path).map_err(|e| SimpleExcelError::Unwritable {
        path: path.display().to_string(),
        source: e,
    })?;
    let mut zip = zip::ZipWriter::new(file);
    write_xlsx_zip(&mut zip, sheets, bold_header).map_err(|e| match e {
        SimpleExcelError::Zip(zip_err) => match zip_err {
            zip::result::ZipError::Io(io_err) => SimpleExcelError::Unwritable {
                path: path.display().to_string(),
                source: io_err,
            },
            other => SimpleExcelError::Zip(other),
        },
        SimpleExcelError::Io(io_err) => SimpleExcelError::Unwritable {
            path: path.display().to_string(),
            source: io_err,
        },
        other => other,
    })?;
    zip.finish().map_err(|e| match e {
        zip::result::ZipError::Io(io_err) => SimpleExcelError::Unwritable {
            path: path.display().to_string(),
            source: io_err,
        },
        other => SimpleExcelError::Zip(other),
    })?;
    Ok(())
}

/// Write sheets as a minimal XLSX workbook into any writer. The zip
/// writer streams, so the sink needs no seeking; the finished writer is
/// returned.
pub(crate) fn write_xlsx_sheets_to_writer<W: Write>(
    writer: W,
    sheets: &[Sheet],
    bold_header: bool,
) -> Result<W, SimpleExcelError> {
    validate_sheet_names(sheets)?;
    let mut zip = zip::ZipWriter::new_stream(writer);
    write_xlsx_zip(&mut zip, sheets, bold_header)?;
    let stream = zip.finish()?;
    Ok(stream.into_inner())
}

fn write_xlsx_zip<W: Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    sheets: &[Sheet],
    bold_header: bool,
) -> Result<(), SimpleExcelError> {
    // A workbook needs at least one sheet; writing zero sheets gives
    // you one empty sheet instead of an invalid file.
    let default = [Sheet::new("Sheet1", vec![])];
    let sheets: &[Sheet] = if sheets.is_empty() { &default } else { sheets };
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let overrides: String = sheets
        .iter()
        .enumerate()
        .map(|(i, _)| {
            format!(
                "<Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>",
                i + 1
            )
        })
        .collect();
    let styles_override = if bold_header {
        "<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>"
    } else {
        ""
    };
    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>{styles_override}{overrides}</Types>"#
    );
    zip.start_file("[Content_Types].xml", options)?;
    zip.write_all(content_types.as_bytes())?;
    zip.start_file("_rels/.rels", options)?;
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
    )?;
    let sheet_entries: String = sheets
        .iter()
        .enumerate()
        .map(|(i, sheet)| {
            format!(
                "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>",
                xml_escape(&sheet.name),
                i + 1,
                i + 1
            )
        })
        .collect();
    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{sheet_entries}</sheets></workbook>"#
    );
    zip.start_file("xl/workbook.xml", options)?;
    zip.write_all(workbook.as_bytes())?;
    let rels: String = sheets
        .iter()
        .enumerate()
        .map(|(i, _)| {
            format!(
                "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{}.xml\"/>",
                i + 1,
                i + 1
            )
        })
        .collect();
    let workbook_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
    );
    zip.start_file("xl/_rels/workbook.xml.rels", options)?;
    zip.write_all(workbook_rels.as_bytes())?;
    if bold_header {
        zip.start_file("xl/styles.xml", options)?;
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/><family val="2"/></font><font><b/><sz val="11"/><color theme="1"/><name val="Calibri"/><family val="2"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#,
        )?;
    }
    for (i, sheet) in sheets.iter().enumerate() {
        zip.start_file(format!("xl/worksheets/sheet{}.xml", i + 1), options)?;
        write_sheet_xml(zip, &sheet.rows, bold_header)?;
    }
    Ok(())
}

/// Stream one sheet's XML into the current zip entry, one row at a time.
fn write_sheet_xml<W: Write>(
    zip: &mut W,
    rows: &[Vec<String>],
    bold_header: bool,
) -> Result<(), SimpleExcelError> {
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
    )?;
    for (r, row) in rows.iter().enumerate() {
        write!(zip, "<row r=\"{}\">", r + 1)?;
        for (c, cell) in row.iter().enumerate() {
            let cell_ref = format!("{}{}", column_letter(c), r + 1);
            // Numbers are written as numbers only when the string is
            // exactly the canonical decimal form ("42", "1.5", "-42").
            // Anything else ("007", "1.50", "1e5", "NaN", "inf") stays
            // an inline string, so it reads back unchanged.
            let style = if bold_header && r == 0 {
                " s=\"1\""
            } else {
                ""
            };
            if is_canonical_number(cell) {
                write!(zip, "<c r=\"{cell_ref}\"{style}><v>{cell}</v></c>")?;
            } else {
                write!(
                    zip,
                    "<c r=\"{cell_ref}\" t=\"inlineStr\"{style}><is><t>{}</t></is></c>",
                    xml_escape(cell)
                )?;
            }
        }
        zip.write_all(b"</row>")?;
    }
    zip.write_all(b"</sheetData></worksheet>")?;
    Ok(())
}

fn validate_sheet_names(sheets: &[Sheet]) -> Result<(), SimpleExcelError> {
    let mut seen = std::collections::HashSet::new();
    for sheet in sheets {
        validate_sheet_name(&sheet.name)?;
        if !seen.insert(sheet.name.clone()) {
            return Err(SimpleExcelError::InvalidSheetName(sheet.name.clone()));
        }
    }
    Ok(())
}

fn validate_sheet_name(name: &str) -> Result<(), SimpleExcelError> {
    let bad = name.is_empty()
        || name.chars().count() > 31
        || name
            .chars()
            .any(|c| matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\') || c < ' ');
    if bad {
        return Err(SimpleExcelError::InvalidSheetName(name.to_string()));
    }
    Ok(())
}

/// Escape text for XML element content or a double-quoted attribute,
/// and drop characters XML 1.0 forbids (control characters other than
/// tab, newline, and carriage return).
fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c if (c as u32) == 0xFFFE || (c as u32) == 0xFFFF => {}
            c => out.push(c),
        }
    }
    out
}

/// True when the string parses as a finite number whose canonical
/// decimal form is the string itself, so writing it as an XLSX number
/// reads back unchanged.
fn is_canonical_number(cell: &str) -> bool {
    if cell.is_empty() {
        return false;
    }
    match cell.parse::<f64>() {
        Ok(n) if n.is_finite() => n.to_string() == cell,
        _ => false,
    }
}

fn column_letter(mut index: usize) -> String {
    // 0 -> A, 25 -> Z, 26 -> AA
    let mut letters = String::new();
    loop {
        letters.insert(0, (b'A' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    letters
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rupirate-simple-excel-{name}"))
    }

    #[test]
    fn column_letters_are_correct() {
        assert_eq!(column_letter(0), "A");
        assert_eq!(column_letter(25), "Z");
        assert_eq!(column_letter(26), "AA");
        assert_eq!(column_letter(27), "AB");
        assert_eq!(column_letter(701), "ZZ");
        assert_eq!(column_letter(702), "AAA");
    }

    #[test]
    fn canonical_numbers_only() {
        assert!(is_canonical_number("42"));
        assert!(is_canonical_number("1.5"));
        assert!(is_canonical_number("-42"));
        assert!(is_canonical_number("0"));
        assert!(!is_canonical_number("007"));
        assert!(!is_canonical_number("1.50"));
        assert!(!is_canonical_number("1e5"));
        assert!(!is_canonical_number("+42"));
        assert!(!is_canonical_number("NaN"));
        assert!(!is_canonical_number("inf"));
        assert!(!is_canonical_number("-inf"));
        assert!(!is_canonical_number("1e400"));
        assert!(!is_canonical_number(""));
        assert!(!is_canonical_number("12a"));
    }

    #[test]
    fn xml_escape_drops_control_characters() {
        assert_eq!(xml_escape("a\x00b\x01c\x07d"), "abcd");
        assert_eq!(xml_escape("a\tb\nc\rd"), "a\tb\nc\rd");
        assert_eq!(
            xml_escape("a & b <tag> \"q\""),
            "a &amp; b &lt;tag&gt; &quot;q&quot;"
        );
    }

    #[test]
    fn sheet_names_are_validated() {
        assert!(validate_sheet_name("People").is_ok());
        assert!(validate_sheet_name("").is_err());
        assert!(validate_sheet_name(&"x".repeat(32)).is_err());
        assert!(validate_sheet_name(&"x".repeat(31)).is_ok());
        for bad in ['[', ']', ':', '*', '?', '/', '\\'] {
            assert!(
                validate_sheet_name(&format!("a{bad}b")).is_err(),
                "char {bad} should be rejected"
            );
        }
        assert!(validate_sheet_name("a\tb").is_err());
    }

    #[test]
    fn csv_escapes_formula_injection_but_not_numbers() {
        let path = temp_path("formula.csv");
        let rows = vec![
            vec!["=2+5+cmd|' /C calc'!A0".to_string()],
            vec!["@SUM(1+1)".to_string()],
            vec!["-2+3".to_string()],
            vec!["|calc".to_string()],
            vec!["%calc".to_string()],
            vec!["-42".to_string()],
            vec!["+42".to_string()],
            vec!["-0.5".to_string()],
            vec!["safe".to_string()],
        ];
        write_csv_rows_to_path(&path, &rows, b',', b'"', false).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("'=2+5+cmd"), "formula leaked: {content:?}");
        assert!(content.contains("'@SUM"), "formula leaked: {content:?}");
        assert!(content.contains("'-2+3"), "formula leaked: {content:?}");
        assert!(content.contains("'|calc"), "formula leaked: {content:?}");
        assert!(content.contains("'%calc"), "formula leaked: {content:?}");
        // Plain numbers are written as-is and round-trip unchanged.
        assert!(content.contains("\n-42\n"), "number escaped: {content:?}");
        assert!(content.contains("\n+42\n"), "number escaped: {content:?}");
        assert!(content.contains("\n-0.5\n"), "number escaped: {content:?}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_write_streams_to_a_writer() {
        let rows = vec![vec!["a".to_string(), "b".to_string()]];
        let mut out = Vec::new();
        write_csv_rows_to(&mut out, &rows, b',', b'"', false).unwrap();
        assert_eq!(out, b"a,b\n");
        let mut bom = Vec::new();
        write_csv_rows_to(&mut bom, &rows, b',', b'"', true).unwrap();
        assert_eq!(&bom[..3], b"\xEF\xBB\xBF");
    }
}
