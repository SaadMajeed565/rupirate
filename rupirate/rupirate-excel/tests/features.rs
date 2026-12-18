//! Feature tests: formats, import options, styling, properties,
//! formulas, and saving to disk. Fixtures under `tests/fixtures/`
//! are real files produced by LibreOffice from `users.csv`.

use std::io::{Cursor, Read};

use rupirate_excel::{
    Cell, DocumentProperties, Excel, ExcelConfig, ExcelError, FromExcelRow, ImportOptions, Row,
    Sheet, Spreadsheet,
};

fn excel() -> Excel {
    Excel::new(ExcelConfig {
        chunk_size: 100,
        delimiter: ",".into(),
        has_headers: true,
        xlsx_has_headers: true,
        max_file_bytes: 0,
        max_rows: 0,
        max_columns: 0,
        max_cells: 0,
        csv_use_bom: false,
    })
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("tests/fixtures/{name}")).unwrap()
}

/// Read one entry out of a generated XLSX zip.
fn xlsx_entry(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut entry = archive.by_name(name).unwrap();
    let mut text = String::new();
    entry.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn ods_fixture_reads() {
    let sheet = excel().read_ods(&fixture("users.ods")).unwrap();
    let sheet = sheet.first_sheet().unwrap();
    // LibreOffice names the sheet after the source file.
    assert_eq!(sheet.name, "users");
    assert_eq!(sheet.headings(), vec!["Name", "Age", "Active"]);
    assert_eq!(sheet.get(1, 0).unwrap().as_str(), Some("Taylor"));
    assert_eq!(sheet.get(1, 1).unwrap().as_f64(), Some(30.0));
    assert_eq!(sheet.get(1, 2).unwrap().as_bool(), Some(true));
    assert_eq!(sheet.get(2, 0).unwrap().as_str(), Some("Abigail"));
}

#[test]
fn xls_fixture_reads() {
    let sheet = excel().read_xls(&fixture("users.xls")).unwrap();
    let sheet = sheet.first_sheet().unwrap();
    assert_eq!(sheet.headings(), vec!["Name", "Age", "Active"]);
    assert_eq!(sheet.get(1, 0).unwrap().as_str(), Some("Taylor"));
    assert_eq!(sheet.get(1, 1).unwrap().as_f64(), Some(30.0));
    assert_eq!(sheet.get(2, 0).unwrap().as_str(), Some("Abigail"));
}

#[test]
fn read_guesses_format_from_extension() {
    let xlsx = fixture("users.xlsx");
    assert_eq!(
        excel()
            .read(&xlsx, ".xlsx")
            .unwrap()
            .first_sheet()
            .unwrap()
            .row_count(),
        3
    );
    assert_eq!(
        excel()
            .read(&xlsx, "XLSX")
            .unwrap()
            .first_sheet()
            .unwrap()
            .row_count(),
        3
    );
    let ods = fixture("users.ods");
    assert_eq!(
        excel()
            .read(&ods, "ods")
            .unwrap()
            .first_sheet()
            .unwrap()
            .row_count(),
        3
    );
    let tsv = b"Name\tAge\nTaylor\t30\n";
    assert_eq!(
        excel()
            .read(tsv, "tsv")
            .unwrap()
            .first_sheet()
            .unwrap()
            .row_count(),
        2
    );
}

#[test]
fn tsv_round_trip_through_the_service() {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
    );
    let bytes = excel().write_tsv(&sheet).unwrap();
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        "Name\tAge\nTaylor\t30\n"
    );
    let back = excel().read_tsv(&bytes).unwrap();
    assert_eq!(
        back.first_sheet().unwrap().get(1, 0).unwrap().as_str(),
        Some("Taylor")
    );
    // Download responses need the `laravel` feature; the TSV bytes
    // above are the framework-free part. The download itself is
    // covered in tests/package.rs.
    #[cfg(feature = "laravel")]
    {
        let download = excel().download_tsv(&sheet, "users.tsv").unwrap();
        let _ = download;
    }
}

#[test]
fn named_sheet_import_reads_only_that_sheet() {
    let first = Spreadsheet::from_rows("First", ["n"], [vec![Cell::Number(1.0)]]);
    let second = Spreadsheet::from_rows("Second", ["n"], [vec![Cell::Number(2.0)]]);
    let spreadsheet = Spreadsheet::new().add_sheet(first.first_sheet().unwrap().clone());
    let spreadsheet = spreadsheet.add_sheet(second.first_sheet().unwrap().clone());
    let bytes = spreadsheet.to_xlsx_bytes().unwrap();
    let mut seen = Vec::new();
    let total = excel()
        .import_xlsx_in_chunks_with_options(
            &bytes,
            ImportOptions::new().sheet("Second"),
            None,
            |rows| {
                for row in rows {
                    seen.push(row.cell(0).and_then(Cell::as_i64));
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(seen, vec![Some(2)]);
    assert!(matches!(
        excel().read_xlsx_sheet(&bytes, "Missing"),
        Err(ExcelError::NoSuchSheet(_))
    ));
    assert_eq!(
        excel().read_xlsx_sheet(&bytes, "First").unwrap().name,
        "First"
    );
}

#[test]
fn all_sheets_import_visits_every_sheet() {
    let first = Spreadsheet::from_rows("First", ["n"], [vec![Cell::Number(1.0)]]);
    let second = Spreadsheet::from_rows(
        "Second",
        ["n"],
        [vec![Cell::Number(2.0)], vec![Cell::Number(3.0)]],
    );
    let spreadsheet = Spreadsheet::new()
        .add_sheet(first.first_sheet().unwrap().clone())
        .add_sheet(second.first_sheet().unwrap().clone());
    let bytes = spreadsheet.to_xlsx_bytes().unwrap();
    let mut per_sheet: Vec<(String, usize)> = Vec::new();
    let total = excel()
        .import_xlsx_all_sheets_in_chunks(&bytes, None, |name, rows| {
            per_sheet.push((name.to_owned(), rows.len()));
            Ok(())
        })
        .unwrap();
    assert_eq!(total, 3);
    assert_eq!(
        per_sheet,
        vec![("First".to_string(), 1), ("Second".to_string(), 2)]
    );
}

#[test]
fn save_to_path_round_trip() {
    let dir = std::env::temp_dir().join("rupirate-excel-features");
    std::fs::create_dir_all(&dir).unwrap();
    let sheet = Spreadsheet::from_rows("Users", ["Name"], [vec![Cell::Text("Taylor".into())]]);
    let xlsx_path = dir.join("users.xlsx");
    let csv_path = dir.join("users.csv");
    excel().save_xlsx(&sheet, &xlsx_path).unwrap();
    excel().save_csv(&sheet, &csv_path).unwrap();
    let back = excel()
        .read_xlsx(&std::fs::read(&xlsx_path).unwrap())
        .unwrap();
    assert_eq!(
        back.first_sheet().unwrap().get(1, 0).unwrap().as_str(),
        Some("Taylor")
    );
    let text = std::fs::read_to_string(&csv_path).unwrap();
    assert!(text.contains("Taylor"));
    std::fs::remove_file(&xlsx_path).unwrap();
    std::fs::remove_file(&csv_path).unwrap();
}

#[test]
fn formula_cell_is_written_as_a_formula() {
    let sheet = Spreadsheet::from_rows(
        "Totals",
        ["a", "b", "sum"],
        [vec![
            Cell::Number(1.0),
            Cell::Number(2.0),
            Cell::Formula("=SUM(A2:B2)".into()),
        ]],
    );
    let bytes = sheet.to_xlsx_bytes().unwrap();
    let xml = xlsx_entry(&bytes, "xl/worksheets/sheet1.xml");
    assert!(xml.contains("<f>SUM(A2:B2)</f>"), "{xml}");
}

#[test]
fn styling_writes_widths_freeze_and_bold_header() {
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
    )
    .first_sheet()
    .unwrap()
    .clone()
    .set_column_width(0, 20.0)
    .set_bold_header(true)
    .freeze_header_row();
    let spreadsheet = Spreadsheet::new().add_sheet(sheet);
    let bytes = spreadsheet.to_xlsx_bytes().unwrap();
    let sheet_xml = xlsx_entry(&bytes, "xl/worksheets/sheet1.xml");
    assert!(sheet_xml.contains("<cols>"), "{sheet_xml}");
    // rust_xlsxwriter converts a 20-character width to 20.71 units.
    assert!(sheet_xml.contains("width=\"20.7"), "{sheet_xml}");
    assert!(sheet_xml.contains("ySplit=\"1\""), "{sheet_xml}");
    assert!(sheet_xml.contains("state=\"frozen\""), "{sheet_xml}");
    let styles_xml = xlsx_entry(&bytes, "xl/styles.xml");
    assert!(styles_xml.contains("<b/>"), "{styles_xml}");
}

#[test]
fn document_properties_land_in_core_xml() {
    let sheet = Spreadsheet::from_rows("Users", ["Name"], [vec![Cell::Text("Taylor".into())]]);
    let spreadsheet = sheet.set_properties(
        DocumentProperties::new()
            .title("User export")
            .author("Panda")
            .company("Rupirate"),
    );
    let bytes = spreadsheet.to_xlsx_bytes().unwrap();
    let core_xml = xlsx_entry(&bytes, "docProps/core.xml");
    assert!(core_xml.contains("User export"), "{core_xml}");
    assert!(core_xml.contains("Panda"), "{core_xml}");
}

#[test]
fn csv_bom_option_prepends_the_mark() {
    let sheet = Spreadsheet::from_rows("Users", ["Name"], [vec![Cell::Text("Taylor".into())]]);
    let mut config = ExcelConfig {
        chunk_size: 100,
        delimiter: ",".into(),
        has_headers: true,
        xlsx_has_headers: true,
        max_file_bytes: 0,
        max_rows: 0,
        max_columns: 0,
        max_cells: 0,
        csv_use_bom: true,
    };
    let excel = Excel::new(config.clone());
    let csv = excel.write_csv(&sheet).unwrap();
    assert!(csv.starts_with(b"\xEF\xBB\xBF"));
    let tsv = excel.write_tsv(&sheet).unwrap();
    assert!(tsv.starts_with(b"\xEF\xBB\xBF"));
    // And the marked CSV still reads back cleanly.
    config.csv_use_bom = false;
    let plain = Excel::new(config);
    let back = plain.read_csv(&csv).unwrap();
    assert_eq!(back.first_sheet().unwrap().headings(), vec!["Name"]);
}

#[test]
fn duplicate_headings_read_the_first_match() {
    let sheet = Spreadsheet::from_rows(
        "S",
        ["Name", "Name"],
        [vec![
            Cell::Text("first".into()),
            Cell::Text("second".into()),
        ]],
    );
    let row = sheet
        .first_sheet()
        .unwrap()
        .data()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(row.by_heading("Name").and_then(Cell::as_str), Some("first"));
}

#[test]
fn multi_sheet_spreadsheet_round_trips() {
    let spreadsheet = Spreadsheet::new()
        .add_sheet(
            Spreadsheet::from_rows("One", ["a"], [vec![Cell::Number(1.0)]])
                .first_sheet()
                .unwrap()
                .clone(),
        )
        .add_sheet(
            Spreadsheet::from_rows("Two", ["b"], [vec![Cell::Number(2.0)]])
                .first_sheet()
                .unwrap()
                .clone(),
        );
    let bytes = spreadsheet.to_xlsx_bytes().unwrap();
    let back = Spreadsheet::from_xlsx_bytes(&bytes, true).unwrap();
    assert_eq!(back.sheets.len(), 2);
    assert_eq!(
        back.sheet("Two").unwrap().get(1, 0).unwrap().as_f64(),
        Some(2.0)
    );
}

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
        Ok(Self {
            name: name.to_owned(),
        })
    }
}

#[test]
fn sheet_by_name_is_used_by_rows_as() {
    let spreadsheet = Spreadsheet::from_rows(
        "Users",
        ["Name"],
        [
            vec![Cell::Text("Taylor".into())],
            vec![Cell::Text("Abigail".into())],
        ],
    );
    let sheet = spreadsheet.sheet("Users").unwrap();
    let users = excel().rows_as::<StrictUser>(sheet).unwrap();
    assert_eq!(users.len(), 2);
    assert_eq!(users[1].name, "Abigail");
    assert!(spreadsheet.sheet("Nobody").is_none());
    let _ = Sheet::new("Empty");
}

#[test]
fn ods_write_and_read_round_trip_through_the_service() {
    let sheet = Spreadsheet::from_rows(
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
    let bytes = excel().write_ods(&sheet).unwrap();
    assert!(bytes.starts_with(b"PK"));
    let back = excel().read_ods(&bytes).unwrap();
    let sheet = back.first_sheet().unwrap();
    assert_eq!(sheet.name, "Users");
    assert_eq!(sheet.headings(), vec!["Name", "Age", "Active"]);
    assert_eq!(sheet.get(1, 0).unwrap().as_str(), Some("Taylor"));
    assert_eq!(sheet.get(1, 1).unwrap().as_f64(), Some(30.0));
    assert_eq!(sheet.get(1, 2).unwrap().as_bool(), Some(true));
    assert_eq!(sheet.get(2, 0).unwrap().as_str(), Some("Abigail"));
    // Download responses need the `laravel` feature; the ODS bytes
    // above are the framework-free part. The download itself is
    // covered in tests/package.rs.
    #[cfg(feature = "laravel")]
    {
        let download = excel()
            .download_ods(&sheet_spreadsheet(), "users.ods")
            .unwrap();
        let _ = download;
    }
}

#[cfg(feature = "laravel")]
fn sheet_spreadsheet() -> Spreadsheet {
    Spreadsheet::from_rows("Users", ["Name"], [vec![Cell::Text("Taylor".into())]])
}

#[test]
fn read_path_and_save_ods_round_trip() {
    let dir = std::env::temp_dir().join("rupirate-excel-features");
    std::fs::create_dir_all(&dir).unwrap();
    let sheet = Spreadsheet::from_rows("Users", ["Name"], [vec![Cell::Text("Taylor".into())]]);
    let ods_path = dir.join("users.ods");
    excel().save_ods(&sheet, &ods_path).unwrap();
    let back = excel().read_path(&ods_path).unwrap();
    assert_eq!(
        back.first_sheet().unwrap().get(1, 0).unwrap().as_str(),
        Some("Taylor")
    );
    assert!(matches!(
        excel().read_path(dir.join("missing.xlsx")),
        Err(ExcelError::Unreadable { .. })
    ));
    assert!(matches!(
        excel().read_path(dir.join("users.txt")),
        Err(ExcelError::InvalidFormat(_))
    ));
    std::fs::remove_file(&ods_path).unwrap();
}
