//! Writer builder tests: map rows, headers, multi-sheet XLSX, BOM,
//! delimiters, bold headers, and streaming to a writer.

use rupirate_excel::{ExcelError, SpreadsheetReader, SpreadsheetWriter};

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("rupirate-excel-{name}"))
}

#[test]
fn add_row_map_builds_the_header_from_keys() {
    let path = temp_path("writer-map.csv");
    SpreadsheetWriter::create_without_bom(&path)
        .add_row_map([("name", "Ada"), ("age", "36")])
        .add_row_map([("age", "28"), ("name", "Grace")])
        .write()
        .unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    assert_eq!(content, "name,age\nAda,36\nGrace,28\n");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn add_header_wins_over_map_keys() {
    let path = temp_path("writer-header.csv");
    SpreadsheetWriter::create_without_bom(&path)
        .add_header(["person", "years"])
        .add_row_map([("years", "36"), ("person", "Ada"), ("extra", "drop")])
        .write()
        .unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    assert_eq!(content, "person,years\nAda,36\n");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn no_header_row_writes_data_only() {
    let path = temp_path("writer-noheader.csv");
    SpreadsheetWriter::create_without_bom(&path)
        .no_header_row()
        .add_row_map([("name", "Ada"), ("age", "36")])
        .write()
        .unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    assert_eq!(content, "Ada,36\n");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn create_writes_a_bom_and_create_without_bom_does_not() {
    let path = temp_path("writer-bom.csv");
    SpreadsheetWriter::create(&path)
        .add_row(["name"])
        .write()
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..3], b"\xEF\xBB\xBF");
    SpreadsheetWriter::create_without_bom(&path)
        .add_row(["name"])
        .write()
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_ne!(&bytes[..3], b"\xEF\xBB\xBF");
    assert!(bytes.starts_with(b"name"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn custom_delimiter_round_trips() {
    let path = temp_path("writer-delim.csv");
    SpreadsheetWriter::create_without_bom(&path)
        .use_delimiter(b';')
        .add_row(["name", "age"])
        .add_row(["Ada", "36"])
        .write()
        .unwrap();
    let rows = SpreadsheetReader::create(&path)
        .use_delimiter(b';')
        .get_rows()
        .unwrap();
    assert_eq!(rows[0]["name"], "Ada");
    assert_eq!(rows[0]["age"], "36");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn get_path_reports_the_target() {
    let path = temp_path("writer-path.csv");
    let writer = SpreadsheetWriter::create(&path);
    assert_eq!(writer.get_path(), path.as_path());
}

#[test]
fn multi_sheet_xlsx_round_trips_through_the_reader() {
    let path = temp_path("writer-multi.xlsx");
    SpreadsheetWriter::create(&path)
        .add_row(["a"])
        .add_row(["1"])
        .add_new_sheet("Temp")
        .name_current_sheet("Second")
        .add_row(["b"])
        .add_row(["2"])
        .add_new_sheet("Third")
        .add_row(["c"])
        .add_row(["3"])
        .write()
        .unwrap();
    assert_eq!(
        SpreadsheetReader::create(&path).sheet_names().unwrap(),
        vec![
            "Sheet1".to_string(),
            "Second".to_string(),
            "Third".to_string()
        ]
    );
    let second = SpreadsheetReader::create(&path)
        .from_sheet_name("Second")
        .get_rows()
        .unwrap();
    assert_eq!(second[0]["b"], "2");
    let third = SpreadsheetReader::create(&path)
        .from_sheet(2)
        .get_rows()
        .unwrap();
    assert_eq!(third[0]["c"], "3");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn multi_sheet_csv_keeps_only_the_first_sheet() {
    let path = temp_path("writer-sheets.csv");
    SpreadsheetWriter::create_without_bom(&path)
        .add_row(["a"])
        .add_new_sheet("Two")
        .add_row(["b"])
        .write()
        .unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    assert_eq!(content, "a\n");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn write_to_streams_csv_into_a_vec() {
    let bytes: Vec<u8> = SpreadsheetWriter::create_without_bom("people.csv")
        .add_row(["name", "age"])
        .add_row(["Ada", "36"])
        .write_to(Vec::new())
        .unwrap();
    assert_eq!(bytes, b"name,age\nAda,36\n");
}

#[test]
fn write_to_streams_xlsx_into_a_vec() {
    let bytes: Vec<u8> = SpreadsheetWriter::create("people.xlsx")
        .add_row(["name", "age"])
        .add_row(["Ada", "36"])
        .write_to(Vec::new())
        .unwrap();
    assert!(bytes.starts_with(b"PK\x03\x04"));
    let path = temp_path("writer-stream.xlsx");
    std::fs::write(&path, &bytes).unwrap();
    let back = SpreadsheetReader::create(&path)
        .no_header_row()
        .read()
        .unwrap();
    assert_eq!(
        back.first_sheet().unwrap().string_rows()[1],
        vec!["Ada", "36"]
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn bold_header_adds_a_styles_part() {
    let path = temp_path("writer-bold.xlsx");
    SpreadsheetWriter::create(&path)
        .set_header_bold(true)
        .add_row(["name", "age"])
        .add_row(["Ada", "36"])
        .write()
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = archive
        .file_names()
        .map(|n| n.unwrap().to_string())
        .collect();
    assert!(names.contains(&"xl/styles.xml".to_string()));
    let mut styles = String::new();
    std::io::Read::read_to_string(&mut archive.by_name("xl/styles.xml").unwrap(), &mut styles)
        .unwrap();
    assert!(styles.contains("<b/>"), "styles lack bold font: {styles}");
    // The header cells reference the bold style.
    let mut sheet_xml = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut sheet_xml,
    )
    .unwrap();
    assert!(
        sheet_xml.contains("s=\"1\""),
        "header lacks style ref: {sheet_xml}"
    );
    // Data still reads back the same.
    let back = SpreadsheetReader::create(&path)
        .no_header_row()
        .read()
        .unwrap();
    assert_eq!(
        back.first_sheet().unwrap().string_rows()[1],
        vec!["Ada", "36"]
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn bold_header_styles_numeric_header_cells_too() {
    let path = temp_path("writer-bold-numbers.xlsx");
    SpreadsheetWriter::create(&path)
        .set_header_bold(true)
        .add_row([2024, 2025])
        .add_row([1, 2])
        .write()
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut sheet_xml = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut sheet_xml,
    )
    .unwrap();
    assert!(
        sheet_xml.contains("<v>2024</v>") && sheet_xml.contains(" s=\""),
        "numeric header lacks style ref: {sheet_xml}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn duplicate_sheet_names_are_rejected() {
    let path = temp_path("writer-dup.xlsx");
    let err = SpreadsheetWriter::create(&path)
        .add_row(["a"])
        .add_new_sheet("Sheet1")
        .add_row(["b"])
        .write()
        .unwrap_err();
    assert!(matches!(err, ExcelError::InvalidSheetName(_)));
    assert!(!path.exists());
    let _ = std::fs::remove_file(&path);
}
