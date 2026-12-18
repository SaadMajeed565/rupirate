//! Round trips through the public API: CSV, XLSX, and ODS files on
//! disk and in memory, typed cells, sheet selection, and hostile
//! ODS archives. (Merged from the former `simple` module's io tests
//! and `rupirate-spreadsheet-ods`' io tests.)

use rupirate_excel::{
    date_parts_to_excel_serial, Cell, Excel, ExcelError, Format, Sheet, Spreadsheet,
    SpreadsheetReader, SpreadsheetWriter,
};

fn rows() -> Vec<Vec<String>> {
    vec![
        vec!["name".to_string(), "age".to_string()],
        vec!["Ada".to_string(), "36".to_string()],
    ]
}

fn read_string_rows(path: &std::path::Path) -> Vec<Vec<String>> {
    SpreadsheetReader::create(path)
        .no_header_row()
        .read()
        .unwrap()
        .first_sheet()
        .unwrap()
        .string_rows()
}

#[test]
fn csv_round_trip_through_public_api() {
    let path = std::env::temp_dir().join("rupirate-excel-it.csv");
    SpreadsheetWriter::create_without_bom(&path)
        .name_current_sheet("People")
        .add_rows(rows())
        .write()
        .unwrap();
    assert_eq!(read_string_rows(&path), rows());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn xlsx_round_trip_through_public_api() {
    let path = std::env::temp_dir().join("rupirate-excel-it.xlsx");
    SpreadsheetWriter::create(&path)
        .name_current_sheet("People")
        .add_rows(rows())
        .write()
        .unwrap();
    assert_eq!(read_string_rows(&path), rows());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ods_round_trip_through_public_api() {
    let path = std::env::temp_dir().join("rupirate-excel-it.ods");
    let spreadsheet = Spreadsheet::from_string_rows("People", rows(), true);
    Excel::default().save_ods(&spreadsheet, &path).unwrap();
    let back = Excel::default().read_path(&path).unwrap();
    let sheet = back.first_sheet().unwrap();
    assert_eq!(sheet.name, "People");
    assert_eq!(sheet.string_rows(), rows());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn invalid_ods_bytes_are_rejected() {
    assert!(matches!(
        Spreadsheet::from_ods_bytes(b"not an ods file", true).unwrap_err(),
        ExcelError::InvalidFormat(_)
    ));
}

#[test]
fn ods_workbook_round_trip_through_public_api() {
    let spreadsheet = Spreadsheet::new()
        .add_sheet(Sheet::from_string_rows(
            "One",
            vec![vec!["1".to_string()]],
            false,
        ))
        .add_sheet(Sheet::from_string_rows(
            "Two",
            vec![vec!["2".to_string()]],
            false,
        ));
    let path = std::env::temp_dir().join("rupirate-excel-it-wb.ods");
    Excel::default().save_ods(&spreadsheet, &path).unwrap();
    assert_eq!(
        SpreadsheetReader::create(&path).sheet_names().unwrap(),
        vec!["One", "Two"]
    );
    let two = SpreadsheetReader::create(&path)
        .from_sheet_name("Two")
        .no_header_row()
        .read()
        .unwrap();
    assert_eq!(two.first_sheet().unwrap().name, "Two");
    let back = Spreadsheet::from_ods_bytes(&std::fs::read(&path).unwrap(), false).unwrap();
    assert_eq!(back.sheet_names(), vec!["One", "Two"]);
    assert_eq!(
        back.sheet("One").unwrap().string_rows(),
        vec![vec!["1".to_string()]]
    );
    assert_eq!(
        back.sheet("Two").unwrap().string_rows(),
        vec![vec!["2".to_string()]]
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn ods_typed_round_trip_through_public_api() {
    let serial = date_parts_to_excel_serial(2026, 12, 8, 0, 0, 0).unwrap();
    let typed = vec![vec![
        Cell::Text("Ada".to_string()),
        Cell::Number(36.0),
        Cell::Bool(true),
        Cell::DateTime(serial),
        Cell::Formula("of:=SUM([.A1:.A2])".to_string()),
    ]];
    let spreadsheet = Spreadsheet::new().add_sheet(Sheet::with_rows("Typed", typed.clone(), false));
    let path = std::env::temp_dir().join("rupirate-excel-it-typed.ods");
    Excel::default().save_ods(&spreadsheet, &path).unwrap();
    let back = Spreadsheet::from_ods_bytes(&std::fs::read(&path).unwrap(), false).unwrap();
    let sheet = back.first_sheet().unwrap();
    assert_eq!(sheet.rows, typed);
    // The string view stringifies typed cells; the formula cell
    // shows its formula text (the cached value is dropped on read).
    assert_eq!(
        sheet.string_rows()[0],
        vec![
            "Ada",
            "36",
            "true",
            &serial.to_string(),
            "of:=SUM([.A1:.A2])"
        ]
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_ods_sheet_is_an_error() {
    let bytes = Spreadsheet::from_string_rows("Only", rows(), true)
        .to_ods_bytes()
        .unwrap();
    let path = std::env::temp_dir().join("rupirate-excel-it-missing.ods");
    std::fs::write(&path, &bytes).unwrap();
    assert!(matches!(
        SpreadsheetReader::create(&path)
            .from_sheet_name("Nope")
            .read()
            .unwrap_err(),
        ExcelError::NoSuchSheet(_)
    ));
    assert!(matches!(
        SpreadsheetReader::create(&path)
            .from_sheet(3)
            .read()
            .unwrap_err(),
        ExcelError::NoSuchSheet(_)
    ));
    let _ = std::fs::remove_file(&path);
}

fn wrap_ods_tables(tables: &str) -> Vec<u8> {
    use std::io::Write;
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>"#
    );
    let mut buffer = std::io::Cursor::new(Vec::new());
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
fn many_ods_sheets_cannot_expand_past_workbook_caps() {
    // Each sheet is under the per-sheet caps; together they are not.
    let one = r#"<table:table table:name="S"><table:table-row table:number-rows-repeated="100000"><table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell></table:table-row></table:table>"#;
    let bytes = wrap_ods_tables(&one.repeat(200));
    assert!(Spreadsheet::from_ods_bytes(&bytes, false).is_err());
    // Sheet-count cap on its own.
    let empty = r#"<table:table table:name="S"></table:table>"#;
    let bytes = wrap_ods_tables(&empty.repeat(2000));
    assert!(SpreadsheetReader::from_bytes(bytes, Format::Ods)
        .sheet_names()
        .is_err());
}

#[test]
fn hostile_ods_repeat_counts_do_not_overflow_or_allocate() {
    let huge = "18446744073709551615";
    let tables = format!(
        r#"<table:table table:name="S"><table:table-row table:number-rows-repeated="{huge}"><table:table-cell table:number-columns-repeated="{huge}"><text:p>x</text:p></table:table-cell></table:table-row></table:table>"#
    );
    assert!(Spreadsheet::from_ods_bytes(&wrap_ods_tables(&tables), false).is_err());
    // text:s with an absurd count must not allocate that many spaces.
    let tables = format!(
        r#"<table:table table:name="S"><table:table-row><table:table-cell><text:p><text:s text:c="{huge}"/></text:p></table:table-cell></table:table-row></table:table>"#
    );
    assert!(Spreadsheet::from_ods_bytes(&wrap_ods_tables(&tables), false).is_err());
}

#[test]
fn ods_cdata_and_covered_cells_read() {
    let tables = r#"<table:table table:name="S"><table:table-row><table:table-cell><text:p><![CDATA[a < b & c]]></text:p></table:table-cell><table:covered-table-cell/><table:table-cell><text:p>z</text:p></table:table-cell></table:table-row></table:table>"#;
    let sheet = Spreadsheet::from_ods_bytes(&wrap_ods_tables(tables), false).unwrap();
    assert_eq!(
        sheet.first_sheet().unwrap().string_rows()[0],
        vec!["a < b & c", "", "z"]
    );
}

#[test]
fn ods_typed_text_that_looks_numeric_stays_text() {
    let typed = vec![vec![
        Cell::Text("42".to_string()),
        Cell::Text("007".to_string()),
    ]];
    let spreadsheet = Spreadsheet::new().add_sheet(Sheet::with_rows("T", typed.clone(), false));
    let bytes = spreadsheet.to_ods_bytes().unwrap();
    let back = Spreadsheet::from_ods_bytes(&bytes, false).unwrap();
    assert_eq!(back.first_sheet().unwrap().rows, typed);
}

#[test]
fn ods_significant_whitespace_round_trips() {
    let rows = vec![vec![
        "  padded  ".to_string(),
        "a\tb\nc".to_string(),
        "x  y".to_string(),
    ]];
    let bytes = Spreadsheet::from_string_rows("S", rows.clone(), false)
        .to_ods_bytes()
        .unwrap();
    let back = Spreadsheet::from_ods_bytes(&bytes, false).unwrap();
    assert_eq!(back.first_sheet().unwrap().string_rows(), rows);
}

#[test]
fn ods_writer_refuses_empty_and_duplicate_workbooks() {
    assert!(Spreadsheet::new().to_ods_bytes().is_err());
    let dup = Spreadsheet::new()
        .add_sheet(Sheet::new("Data"))
        .add_sheet(Sheet::new("data"));
    assert!(matches!(
        dup.to_ods_bytes().unwrap_err(),
        ExcelError::InvalidSheetName(_)
    ));
    assert!(Spreadsheet::from_string_rows("Bad[Name", vec![], false)
        .to_ods_bytes()
        .is_err());
}
