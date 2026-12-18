//! The fluent writer: [`SpreadsheetWriter`].
//!
//! This is the former `simple` module's writer builder, rebuilt on
//! the unified typed model: rows are typed [`Cell`]s (strings stay
//! text, numbers are numbers), and the format dispatch covers CSV,
//! TSV, XLSX, and ODS. CSV streams row by row, XLSX streams through
//! rust_xlsxwriter's writer sink, and ODS is built by the internal
//! codec. There is no hand-rolled XLSX zip writer and no
//! number inference: a `"42"` string writes as text in every
//! format, and `42` / `42.0` writes as a number.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::ExcelError;
use crate::spreadsheet::{validate_csv_options, Cell, Format, Sheet, Spreadsheet};

/// One sheet inside a [`SpreadsheetWriter`]: an optional header plus
/// data rows of typed cells.
#[derive(Debug, Clone)]
struct WriterSheet {
    name: String,
    header: Option<Vec<String>>,
    rows: Vec<Vec<Cell>>,
}

impl WriterSheet {
    fn new(name: String) -> Self {
        Self {
            name,
            header: None,
            rows: Vec::new(),
        }
    }

    /// The sheet as written: the header first, when one is set, then
    /// the data rows. A bold header bolds row 0, whether the header
    /// came from `add_header`/`add_row_map` or was added as a plain
    /// first row.
    fn effective_sheet(&self, bold_header: bool) -> Sheet {
        let mut rows = Vec::with_capacity(self.rows.len() + 1);
        if let Some(header) = &self.header {
            rows.push(header.iter().cloned().map(Cell::Text).collect());
        }
        rows.extend(self.rows.iter().cloned());
        let mut sheet = Sheet::with_rows(
            self.name.clone(),
            rows,
            self.header.is_some() || bold_header,
        );
        sheet.bold_header = bold_header;
        sheet
    }
}

/// A fluent writer for one spreadsheet file.
///
/// Create it for a path, add rows, then call [`write`](Self::write)
/// to save the file or [`write_to`](Self::write_to) to stream it
/// into any writer, such as an HTTP response body. The format is
/// picked from the path's extension: `.csv`, `.tsv`, `.xlsx`, or
/// `.ods` (XLS is read-only).
///
/// ```rust
/// use rupirate_excel::SpreadsheetWriter;
///
/// let path = std::env::temp_dir().join("rupirate-excel-doctest-writer.csv");
/// SpreadsheetWriter::create(&path)
///     .add_row(["name", "age"])
///     .add_row(["Ada", "36"])
///     .write()
///     .unwrap();
/// let _ = std::fs::remove_file(&path);
/// ```
///
/// Rows added with [`add_row_map`](Self::add_row_map) set the header
/// automatically from the first row's keys, in the order given.
/// Pass the pairs as an array or a vector so the order is stable; a
/// `HashMap` iterates in an arbitrary order.
///
/// Values convert into [`Cell`] with `Into`: strings and `&str`
/// become text (never inferred as numbers), integers and floats
/// become numbers, `bool` becomes a boolean. Mix them in one row
/// with explicit cells: `add_row([Cell::Text("Ada".into()),
/// Cell::Number(36.0)])`.
#[derive(Debug, Clone)]
pub struct SpreadsheetWriter {
    path: PathBuf,
    sheets: Vec<WriterSheet>,
    has_header: bool,
    delimiter: Option<u8>,
    quote: u8,
    bom: bool,
    bold_header: bool,
}

impl SpreadsheetWriter {
    /// Create a writer for the file at `path`. The format is
    /// detected from the extension: `.csv`, `.tsv`, `.xlsx`, or
    /// `.ods`. CSV/TSV files get a UTF-8 byte order mark; use
    /// [`create_without_bom`](Self::create_without_bom) to skip it.
    pub fn create(path: impl AsRef<Path>) -> Self {
        Self::with_bom(path, true)
    }

    /// Create a writer that writes CSV/TSV files without a byte
    /// order mark.
    pub fn create_without_bom(path: impl AsRef<Path>) -> Self {
        Self::with_bom(path, false)
    }

    fn with_bom(path: impl AsRef<Path>, bom: bool) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            sheets: vec![WriterSheet::new("Sheet1".to_string())],
            has_header: true,
            delimiter: None,
            quote: b'"',
            bom,
            bold_header: false,
        }
    }

    /// Add one row of values to the current sheet. Each value
    /// converts into a [`Cell`]: `add_row(["Ada", "36"])` writes
    /// two text cells, `add_row([36, 28])` two numbers.
    pub fn add_row<I, C>(mut self, row: I) -> Self
    where
        I: IntoIterator<Item = C>,
        C: Into<Cell>,
    {
        self.current_mut()
            .rows
            .push(row.into_iter().map(Into::into).collect());
        self
    }

    /// Add one row as ordered `("header", value)` pairs to the
    /// current sheet. When no header is set yet and headers are
    /// enabled, the first row's keys become the header, in the order
    /// given. Later rows are ordered by that header; values for
    /// missing keys are empty cells, and keys past the header are
    /// dropped.
    pub fn add_row_map<I, K, V>(mut self, row: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<Cell>,
    {
        let pairs: Vec<(String, Cell)> =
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
                        .unwrap_or(Cell::Empty)
                })
                .collect(),
            None => pairs.into_iter().map(|(_, v)| v).collect(),
        };
        current.rows.push(values);
        self
    }

    /// Add several rows of values to the current sheet.
    pub fn add_rows<I, R, C>(mut self, rows: I) -> Self
    where
        I: IntoIterator<Item = R>,
        R: IntoIterator<Item = C>,
        C: Into<Cell>,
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

    /// Render the header row bold in XLSX files. CSV, TSV, and ODS
    /// ignore this.
    pub fn set_header_bold(mut self, bold: bool) -> Self {
        self.bold_header = bold;
        self
    }

    /// Add a new sheet and make it current. XLSX and ODS files write
    /// every sheet; CSV/TSV files write the first sheet only.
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

    fn format(&self) -> Result<Format, ExcelError> {
        let extension = self.path.extension().and_then(|e| e.to_str()).unwrap_or("");
        match Format::from_extension(extension) {
            Some(Format::Xls) | None => Err(ExcelError::InvalidFormat(format!(
                "don't know how to write {}: use a .csv, .tsv, .xlsx, or .ods file (XLS is read-only)",
                self.path.display()
            ))),
            Some(format) => Ok(format),
        }
    }

    fn delimiter(&self, format: Format) -> u8 {
        self.delimiter.unwrap_or(match format {
            Format::Tsv => b'\t',
            _ => b',',
        })
    }

    fn spreadsheet(&self) -> Spreadsheet {
        Spreadsheet {
            sheets: self
                .sheets
                .iter()
                .map(|sheet| sheet.effective_sheet(self.bold_header))
                .collect(),
            properties: None,
        }
    }

    /// Write the file to disk, dispatching on the extension
    /// (`.csv`, `.tsv`, `.xlsx`, or `.ods`). Validation (CSV
    /// options, sheet names, XLSX/ODS dimensions) runs before the
    /// file is created or truncated, so a rejected write leaves an
    /// existing file untouched.
    pub fn write(&self) -> Result<(), ExcelError> {
        let format = self.format()?;
        let spreadsheet = self.spreadsheet();
        match format {
            Format::Csv | Format::Tsv => {
                // Validate before File::create truncates an existing file.
                validate_csv_options(self.delimiter(format), self.quote)?;
                let file =
                    std::fs::File::create(&self.path).map_err(|e| ExcelError::Unwritable {
                        path: self.path.display().to_string(),
                        source: e,
                    })?;
                Spreadsheet::write_sheet_csv_to(
                    file,
                    &spreadsheet.sheets[0],
                    self.delimiter(format),
                    self.quote,
                    self.bom,
                )
                .map_err(|e| self.unwritable(e))?;
                Ok(())
            }
            Format::Xlsx => {
                spreadsheet.validate_xlsx()?;
                let file =
                    std::fs::File::create(&self.path).map_err(|e| ExcelError::Unwritable {
                        path: self.path.display().to_string(),
                        source: e,
                    })?;
                spreadsheet
                    .write_xlsx_to(file)
                    .map_err(|e| self.unwritable(e))?;
                Ok(())
            }
            Format::Ods => {
                // Build the bytes first: validation failures must not
                // truncate an existing file.
                let bytes = spreadsheet.to_ods_bytes()?;
                std::fs::write(&self.path, bytes).map_err(|e| ExcelError::Unwritable {
                    path: self.path.display().to_string(),
                    source: e,
                })?;
                Ok(())
            }
            Format::Xls => unreachable!("format() rejects XLS"),
        }
    }

    /// Write the file into any writer, such as an HTTP response
    /// body. The format is still picked from the path's extension,
    /// so keep the filename right even though no file is created.
    /// The writer is not closed, and is returned. CSV/TSV rows
    /// stream one at a time; XLSX streams through the workbook
    /// writer's sink (which is why the sink must be `Send`); ODS is
    /// built in memory and written in one go.
    pub fn write_to<W: Write + Send>(&self, writer: W) -> Result<W, ExcelError> {
        let format = self.format()?;
        let spreadsheet = self.spreadsheet();
        match format {
            Format::Csv | Format::Tsv => Spreadsheet::write_sheet_csv_to(
                writer,
                &spreadsheet.sheets[0],
                self.delimiter(format),
                self.quote,
                self.bom,
            ),
            Format::Xlsx => spreadsheet.write_xlsx_to(writer),
            Format::Ods => {
                let bytes = spreadsheet.to_ods_bytes()?;
                let mut writer = writer;
                writer.write_all(&bytes)?;
                writer.flush()?;
                Ok(writer)
            }
            Format::Xls => unreachable!("format() rejects XLS"),
        }
    }

    fn unwritable(&self, error: ExcelError) -> ExcelError {
        match error {
            ExcelError::Io(source) => ExcelError::Unwritable {
                path: self.path.display().to_string(),
                source,
            },
            other => other,
        }
    }

    fn current_mut(&mut self) -> &mut WriterSheet {
        self.sheets.last_mut().expect("writer always has a sheet")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::SpreadsheetReader;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rupirate-excel-{name}"))
    }

    fn sample_rows() -> Vec<Vec<String>> {
        vec![
            vec!["name".to_string(), "age".to_string(), "city".to_string()],
            vec!["Ada".to_string(), "36".to_string(), "London".to_string()],
            vec![
                "Grace".to_string(),
                "28".to_string(),
                "New York".to_string(),
            ],
        ]
    }

    fn read_string_rows(path: &Path) -> Vec<Vec<String>> {
        SpreadsheetReader::create(path)
            .no_header_row()
            .read()
            .unwrap()
            .first_sheet()
            .unwrap()
            .string_rows()
    }

    #[test]
    fn csv_handles_commas_and_quotes() {
        let path = temp_path("quotes.csv");
        SpreadsheetWriter::create_without_bom(&path)
            .add_rows([
                vec!["a,b".to_string(), "say \"hi\"".to_string()],
                vec!["line\nbreak".to_string(), "plain".to_string()],
            ])
            .write()
            .unwrap();
        assert_eq!(
            read_string_rows(&path),
            vec![
                vec!["a,b".to_string(), "say \"hi\"".to_string()],
                vec!["line\nbreak".to_string(), "plain".to_string()],
            ]
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_negative_numbers_round_trip_unchanged() {
        let path = temp_path("negatives.csv");
        SpreadsheetWriter::create_without_bom(&path)
            .add_row(["-42", "+42", "-0.5"])
            .add_row(["-2+3", "safe"])
            .write()
            .unwrap();
        let rows = read_string_rows(&path);
        // Numbers come back as written; the formula-like "-2+3" is
        // escaped on write, so it reads back with the quote prefix.
        assert_eq!(rows[0], vec!["-42", "+42", "-0.5"]);
        assert_eq!(rows[1][0], "'-2+3");
        assert_eq!(rows[1][1], "safe");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_with_bom_reads_clean_headers() {
        let path = temp_path("bom.csv");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"name,age\nAda,36\n");
        std::fs::write(&path, bytes).unwrap();
        let rows = SpreadsheetReader::create(&path).get_rows().unwrap();
        assert_eq!(rows[0]["name"], "Ada");
        assert_eq!(rows[0]["age"], "36");
        // The lazy iterator strips the mark too.
        let lazy: Vec<_> = SpreadsheetReader::create(&path)
            .rows_lazy()
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(lazy[0]["name"], "Ada");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_round_trip_with_special_characters() {
        let path = temp_path("special.xlsx");
        SpreadsheetWriter::create(&path)
            .add_row(["a & b", "<tag>"])
            .add_row(["1.5", "42"])
            .write()
            .unwrap();
        let rows = read_string_rows(&path);
        assert_eq!(rows[0][0], "a & b");
        assert_eq!(rows[0][1], "<tag>");
        // String cells stay strings; they read back as written.
        assert_eq!(rows[1][0], "1.5");
        assert_eq!(rows[1][1], "42");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_number_like_strings_round_trip_unchanged() {
        // No number inference: every string below is a text cell and
        // reads back exactly, including "42" and "-42".
        let path = temp_path("numbers.xlsx");
        let row = vec![
            "007".to_string(),
            "1.50".to_string(),
            "1e5".to_string(),
            "+42".to_string(),
            "NaN".to_string(),
            "inf".to_string(),
            "42".to_string(),
            "-42".to_string(),
        ];
        SpreadsheetWriter::create(&path)
            .add_row(row.clone())
            .write()
            .unwrap();
        assert_eq!(read_string_rows(&path), vec![row]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_typed_numbers_write_as_numbers() {
        let path = temp_path("typed-numbers.xlsx");
        SpreadsheetWriter::create(&path)
            .add_row([Cell::Text("Ada".into()), Cell::Number(36.0)])
            .write()
            .unwrap();
        let sheet = SpreadsheetReader::create(&path)
            .no_header_row()
            .read()
            .unwrap();
        let sheet = sheet.first_sheet().unwrap();
        assert_eq!(sheet.get(0, 0), Some(&Cell::Text("Ada".to_string())));
        assert_eq!(sheet.get(0, 1), Some(&Cell::Number(36.0)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_control_characters_are_not_fatal() {
        let path = temp_path("control.xlsx");
        SpreadsheetWriter::create(&path)
            .add_row(["a\x00b\x01c", "ok"])
            .write()
            .unwrap();
        let rows = read_string_rows(&path);
        // The XLSX writer encodes control characters; they never
        // produce a corrupt file or an error.
        assert!(
            rows[0][0].contains('a') && rows[0][0].contains('c'),
            "{rows:?}"
        );
        assert_eq!(rows[0][1], "ok");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_invalid_sheet_name_is_an_error() {
        let path = temp_path("badname.xlsx");
        let err = SpreadsheetWriter::create(&path)
            .name_current_sheet("Bad[Name")
            .add_rows(sample_rows())
            .write()
            .unwrap_err();
        assert!(matches!(err, ExcelError::InvalidSheetName(_)));
        let err = SpreadsheetWriter::create(&path)
            .name_current_sheet("x".repeat(32))
            .add_rows(sample_rows())
            .write()
            .unwrap_err();
        assert!(matches!(err, ExcelError::InvalidSheetName(_)));
        assert!(!path.exists());
    }

    #[test]
    fn dispatch_reads_and_writes_by_extension() {
        for name in [
            "dispatch.csv",
            "dispatch.xlsx",
            "dispatch.ods",
            "dispatch.tsv",
        ] {
            let path = temp_path(name);
            SpreadsheetWriter::create_without_bom(&path)
                .add_rows(sample_rows())
                .write()
                .unwrap();
            assert_eq!(read_string_rows(&path), sample_rows(), "{name}");
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn unsupported_format_is_an_error() {
        assert!(matches!(
            SpreadsheetReader::create("/tmp/file.txt")
                .read()
                .unwrap_err(),
            ExcelError::InvalidFormat(_)
        ));
        assert!(matches!(
            SpreadsheetWriter::create("/tmp/file.xls")
                .add_rows(sample_rows())
                .write()
                .unwrap_err(),
            ExcelError::InvalidFormat(_)
        ));
        assert!(matches!(
            SpreadsheetWriter::create("/tmp/file.txt")
                .add_rows(sample_rows())
                .write()
                .unwrap_err(),
            ExcelError::InvalidFormat(_)
        ));
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(matches!(
            SpreadsheetReader::create("/tmp/definitely-not-here-xyz.csv")
                .read()
                .unwrap_err(),
            ExcelError::Unreadable { .. }
        ));
        assert!(matches!(
            SpreadsheetReader::create("/tmp/definitely-not-here-xyz.xlsx")
                .read()
                .unwrap_err(),
            ExcelError::Unreadable { .. }
        ));
    }

    #[test]
    fn sheet_names_are_validated() {
        let check = |name: &str| crate::spreadsheet::validate_xlsx_sheet_names(&[Sheet::new(name)]);
        assert!(check("People").is_ok());
        assert!(check("").is_err());
        assert!(check(&"x".repeat(32)).is_err());
        assert!(check(&"x".repeat(31)).is_ok());
        for bad in ['[', ']', ':', '*', '?', '/', '\\'] {
            assert!(
                check(&format!("a{bad}b")).is_err(),
                "char {bad} should be rejected"
            );
        }
        assert!(check("a\tb").is_err());
        assert!(check("History").is_err());
        assert!(check("'Data").is_err());
    }

    #[test]
    fn csv_escapes_formula_injection_but_not_numbers() {
        let bytes: Vec<u8> = SpreadsheetWriter::create_without_bom("formula.csv")
            .add_rows([
                vec!["=2+5+cmd|' /C calc'!A0"],
                vec!["@SUM(1+1)"],
                vec!["-2+3"],
                vec!["|calc"],
                vec!["%calc"],
                vec!["-42"],
                vec!["+42"],
                vec!["-0.5"],
                vec!["safe"],
            ])
            .write_to(Vec::new())
            .unwrap();
        let content = String::from_utf8(bytes).unwrap();
        assert!(content.contains("'=2+5+cmd"), "formula leaked: {content:?}");
        assert!(content.contains("'@SUM"), "formula leaked: {content:?}");
        assert!(content.contains("'-2+3"), "formula leaked: {content:?}");
        assert!(content.contains("'|calc"), "formula leaked: {content:?}");
        assert!(content.contains("'%calc"), "formula leaked: {content:?}");
        // Plain numbers are written as-is and round-trip unchanged.
        assert!(content.contains("\n-42\n"), "number escaped: {content:?}");
        assert!(content.contains("\n+42\n"), "number escaped: {content:?}");
        assert!(content.contains("\n-0.5\n"), "number escaped: {content:?}");
    }

    #[test]
    fn csv_write_streams_to_a_writer() {
        let bytes: Vec<u8> = SpreadsheetWriter::create_without_bom("people.csv")
            .add_row(["name", "age"])
            .write_to(Vec::new())
            .unwrap();
        assert_eq!(bytes, b"name,age\n");
        let bom: Vec<u8> = SpreadsheetWriter::create("people.csv")
            .add_row(["name", "age"])
            .write_to(Vec::new())
            .unwrap();
        assert_eq!(&bom[..3], b"\xEF\xBB\xBF");
    }
}
