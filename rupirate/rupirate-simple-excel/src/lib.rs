//! Simple spreadsheet read/write: CSV and basic XLSX.
//!
//! [`SimpleExcel`] reads a CSV, XLSX, XLS, or ODS file into rows of
//! strings and writes rows back out as CSV or XLSX. This mirrors Spatie's
//! Simple Excel package: deliberately basic, no formulas, no styling
//! beyond an optional bold header row. For typed cells, formulas, dates,
//! and chunked imports, use `rupirate-excel` instead.
//!
//! For more control, use the builders:
//!
//! * [`SimpleExcelReader`] reads with header options, sheet selection,
//!   skip/take, custom delimiters, and read limits for untrusted files,
//!   plus a lazy row iterator for CSV.
//! * [`SimpleExcelWriter`] writes row by row, sets headers from map
//!   keys, writes several sheets to one XLSX file, and streams into any
//!   writer instead of a file.
//!
//! ```rust
//! use rupirate_simple_excel::SimpleExcel;
//!
//! let rows = vec![
//!     vec!["name".to_string(), "age".to_string()],
//!     vec!["Ada".to_string(), "36".to_string()],
//! ];
//! SimpleExcel::write_csv("/tmp/people.csv", &rows).unwrap();
//! let back = SimpleExcel::read_csv("/tmp/people.csv").unwrap();
//! assert_eq!(back.rows, rows);
//! ```

mod error;
mod reader;
mod sheet;
mod writer;

pub use error::SimpleExcelError;
pub use reader::{CsvRows, ReadLimits, SimpleExcelReader};
pub use sheet::Sheet;
pub use writer::{escape_csv_formula, SimpleExcelWriter};

use std::io::Write;
use std::path::Path;

use reader::{read_csv_sheet, read_spreadsheet_sheet, spreadsheet_sheet_names, SheetSelection};
use writer::{write_csv_rows_to, write_csv_rows_to_path, write_xlsx_sheets_to_file};

pub(crate) fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Simple spreadsheet I/O.
pub struct SimpleExcel;

impl SimpleExcel {
    /// Read a spreadsheet, dispatching on the file extension (`.csv`,
    /// `.xlsx`, `.xls`, or `.ods`). For XLSX, XLS, and ODS files the
    /// first sheet is read; use [`SimpleExcelReader`] to pick another
    /// sheet. For untrusted files use
    /// [`SimpleExcelReader::with_limits`] instead.
    pub fn read(path: impl AsRef<Path>) -> Result<Sheet, SimpleExcelError> {
        let path = path.as_ref();
        match extension_of(path).as_str() {
            "csv" => Self::read_csv(path),
            "xlsx" | "xls" | "ods" => {
                read_spreadsheet_sheet(path, &SheetSelection::First, &ReadLimits::default())
            }
            _ => Err(SimpleExcelError::UnsupportedFormat(
                path.display().to_string(),
            )),
        }
    }

    /// Write a sheet, dispatching on the file extension (`.csv` or
    /// `.xlsx`).
    pub fn write(path: impl AsRef<Path>, sheet: &Sheet) -> Result<(), SimpleExcelError> {
        let path = path.as_ref();
        match extension_of(path).as_str() {
            "csv" => Self::write_csv(path, &sheet.rows),
            "xlsx" => Self::write_xlsx(path, sheet),
            _ => Err(SimpleExcelError::UnsupportedFormat(
                path.display().to_string(),
            )),
        }
    }

    /// Write several sheets, dispatching on the file extension. XLSX
    /// files get one sheet per entry; CSV files get the first sheet
    /// only, the rest are dropped.
    pub fn write_sheets(path: impl AsRef<Path>, sheets: &[Sheet]) -> Result<(), SimpleExcelError> {
        let path = path.as_ref();
        match extension_of(path).as_str() {
            "csv" => {
                let first = sheets
                    .first()
                    .map(|sheet| sheet.rows.clone())
                    .unwrap_or_default();
                Self::write_csv(path, &first)
            }
            "xlsx" => write_xlsx_sheets_to_file(path, sheets, false),
            _ => Err(SimpleExcelError::UnsupportedFormat(
                path.display().to_string(),
            )),
        }
    }

    /// The sheet names of a file, in workbook order. CSV files report
    /// `["Sheet1"]`.
    pub fn sheet_names(path: impl AsRef<Path>) -> Result<Vec<String>, SimpleExcelError> {
        spreadsheet_sheet_names(path.as_ref())
    }

    /// Read a CSV file. A leading UTF-8 byte order mark is ignored.
    /// Blank lines are skipped by the CSV parser.
    pub fn read_csv(path: impl AsRef<Path>) -> Result<Sheet, SimpleExcelError> {
        read_csv_sheet(path.as_ref(), b',', b'"', &ReadLimits::default())
    }

    /// Write rows to a CSV file, without a byte order mark.
    ///
    /// Cells starting with `=`, `+`, `-`, `@`, `|`, or `%` (after
    /// leading whitespace) are prefixed with a single quote so
    /// spreadsheet apps treat them as text, not formulas (CSV
    /// injection). Plain numbers such as `-42` are left alone.
    pub fn write_csv(path: impl AsRef<Path>, rows: &[Vec<String>]) -> Result<(), SimpleExcelError> {
        write_csv_rows_to_path(path.as_ref(), rows, b',', b'"', false)
    }

    /// Write rows as CSV into any writer, streaming one row at a time,
    /// without a byte order mark. The writer is returned.
    pub fn write_csv_to<W: Write>(writer: W, rows: &[Vec<String>]) -> Result<W, SimpleExcelError> {
        write_csv_rows_to(writer, rows, b',', b'"', false)
    }

    /// Read the first sheet of an XLSX file.
    pub fn read_xlsx(path: impl AsRef<Path>) -> Result<Sheet, SimpleExcelError> {
        read_spreadsheet_sheet(
            path.as_ref(),
            &SheetSelection::First,
            &ReadLimits::default(),
        )
    }

    /// Read the first sheet of an XLS (Excel 97-2003) file.
    pub fn read_xls(path: impl AsRef<Path>) -> Result<Sheet, SimpleExcelError> {
        read_spreadsheet_sheet(
            path.as_ref(),
            &SheetSelection::First,
            &ReadLimits::default(),
        )
    }

    /// Read the first sheet of an ODS file.
    pub fn read_ods(path: impl AsRef<Path>) -> Result<Sheet, SimpleExcelError> {
        read_spreadsheet_sheet(
            path.as_ref(),
            &SheetSelection::First,
            &ReadLimits::default(),
        )
    }

    /// Write a sheet as a minimal XLSX workbook (one sheet, inline
    /// strings, no styling or formulas).
    pub fn write_xlsx(path: impl AsRef<Path>, sheet: &Sheet) -> Result<(), SimpleExcelError> {
        write_xlsx_sheets_to_file(path.as_ref(), std::slice::from_ref(sheet), false)
    }

    /// Write a sheet as a minimal XLSX workbook into any writer,
    /// streaming the zip. The writer is returned.
    pub fn write_xlsx_to<W: Write>(writer: W, sheet: &Sheet) -> Result<W, SimpleExcelError> {
        writer::write_xlsx_sheets_to_writer(writer, std::slice::from_ref(sheet), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rupirate-simple-excel-{name}"))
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

    #[test]
    fn csv_round_trip() {
        let path = temp_path("test.csv");
        SimpleExcel::write_csv(&path, &sample_rows()).unwrap();
        let sheet = SimpleExcel::read_csv(&path).unwrap();
        assert_eq!(sheet.rows, sample_rows());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_handles_commas_and_quotes() {
        let path = temp_path("quotes.csv");
        let rows = vec![
            vec!["a,b".to_string(), "say \"hi\"".to_string()],
            vec!["line\nbreak".to_string(), "plain".to_string()],
        ];
        SimpleExcel::write_csv(&path, &rows).unwrap();
        let sheet = SimpleExcel::read_csv(&path).unwrap();
        assert_eq!(sheet.rows, rows);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_negative_numbers_round_trip_unchanged() {
        let path = temp_path("negatives.csv");
        let rows = vec![
            vec!["-42".to_string(), "+42".to_string(), "-0.5".to_string()],
            vec!["-2+3".to_string(), "safe".to_string()],
        ];
        SimpleExcel::write_csv(&path, &rows).unwrap();
        let sheet = SimpleExcel::read_csv(&path).unwrap();
        // Numbers come back as written; the formula-like "-2+3" is
        // escaped on write, so it reads back with the quote prefix.
        assert_eq!(sheet.rows[0], rows[0]);
        assert_eq!(sheet.rows[1][0], "'-2+3");
        assert_eq!(sheet.rows[1][1], "safe");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn csv_with_bom_reads_clean_headers() {
        let path = temp_path("bom.csv");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"name,age\nAda,36\n");
        std::fs::write(&path, bytes).unwrap();
        let sheet = SimpleExcel::read_csv(&path).unwrap();
        assert_eq!(sheet.rows[0], vec!["name", "age"]);
        assert_eq!(sheet.rows[1], vec!["Ada", "36"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_round_trip() {
        let path = temp_path("test.xlsx");
        let sheet = Sheet::new("People", sample_rows());
        SimpleExcel::write_xlsx(&path, &sheet).unwrap();
        let back = SimpleExcel::read_xlsx(&path).unwrap();
        assert_eq!(back.name, "People");
        assert_eq!(back.rows, sample_rows());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_round_trip_with_special_characters() {
        let path = temp_path("special.xlsx");
        let rows = vec![
            vec!["a & b".to_string(), "<tag>".to_string()],
            vec!["1.5".to_string(), "42".to_string()],
        ];
        SimpleExcel::write_xlsx(&path, &Sheet::new("S", rows.clone())).unwrap();
        let back = SimpleExcel::read_xlsx(&path).unwrap();
        assert_eq!(back.rows[0][0], "a & b");
        assert_eq!(back.rows[0][1], "<tag>");
        // Numbers come back as their string form.
        assert_eq!(back.rows[1][0], "1.5");
        assert_eq!(back.rows[1][1], "42");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_number_like_strings_round_trip_unchanged() {
        let path = temp_path("numbers.xlsx");
        let rows = vec![vec![
            "007".to_string(),
            "1.50".to_string(),
            "1e5".to_string(),
            "+42".to_string(),
            "NaN".to_string(),
            "inf".to_string(),
            "42".to_string(),
            "-42".to_string(),
        ]];
        SimpleExcel::write_xlsx(&path, &Sheet::new("S", rows.clone())).unwrap();
        let back = SimpleExcel::read_xlsx(&path).unwrap();
        assert_eq!(back.rows, rows);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_control_characters_are_stripped_not_fatal() {
        let path = temp_path("control.xlsx");
        let rows = vec![vec!["a\x00b\x01c".to_string(), "ok".to_string()]];
        SimpleExcel::write_xlsx(&path, &Sheet::new("S", rows)).unwrap();
        let back = SimpleExcel::read_xlsx(&path).unwrap();
        assert_eq!(back.rows[0][0], "abc");
        assert_eq!(back.rows[0][1], "ok");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn xlsx_invalid_sheet_name_is_an_error() {
        let path = temp_path("badname.xlsx");
        let sheet = Sheet::new("Bad[Name", sample_rows());
        assert!(matches!(
            SimpleExcel::write_xlsx(&path, &sheet).unwrap_err(),
            SimpleExcelError::InvalidSheetName(_)
        ));
        let long = Sheet::new("x".repeat(32), sample_rows());
        assert!(matches!(
            SimpleExcel::write_xlsx(&path, &long).unwrap_err(),
            SimpleExcelError::InvalidSheetName(_)
        ));
        assert!(!path.exists());
    }

    #[test]
    fn dispatch_reads_and_writes_by_extension() {
        let csv = temp_path("dispatch.csv");
        let xlsx = temp_path("dispatch.xlsx");
        SimpleExcel::write(&csv, &Sheet::new("S", sample_rows())).unwrap();
        SimpleExcel::write(&xlsx, &Sheet::new("S", sample_rows())).unwrap();
        assert_eq!(SimpleExcel::read(&csv).unwrap().rows, sample_rows());
        assert_eq!(SimpleExcel::read(&xlsx).unwrap().rows, sample_rows());
        let _ = std::fs::remove_file(&csv);
        let _ = std::fs::remove_file(&xlsx);
    }

    #[test]
    fn unsupported_format_is_an_error() {
        assert!(matches!(
            SimpleExcel::read("/tmp/file.txt").unwrap_err(),
            SimpleExcelError::UnsupportedFormat(_)
        ));
        assert!(matches!(
            SimpleExcel::write("/tmp/file.xls", &Sheet::new("S", sample_rows())).unwrap_err(),
            SimpleExcelError::UnsupportedFormat(_)
        ));
        assert!(matches!(
            SimpleExcel::write("/tmp/file.ods", &Sheet::new("S", sample_rows())).unwrap_err(),
            SimpleExcelError::UnsupportedFormat(_)
        ));
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(matches!(
            SimpleExcel::read_csv("/tmp/definitely-not-here-xyz.csv").unwrap_err(),
            SimpleExcelError::Unreadable { .. }
        ));
        assert!(matches!(
            SimpleExcel::read_xlsx("/tmp/definitely-not-here-xyz.xlsx").unwrap_err(),
            SimpleExcelError::Unreadable { .. }
        ));
    }
}
