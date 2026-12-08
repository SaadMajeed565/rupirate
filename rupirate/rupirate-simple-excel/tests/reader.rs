//! Reader builder tests: headers, sheets, delimiters, skip/take, and
//! lazy CSV rows.

use rupirate_simple_excel::{ReadLimits, SimpleExcelReader, SimpleExcelWriter};
use std::collections::HashMap;

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("rupirate-simple-excel-{name}"))
}

fn write_csv(path: &std::path::Path, content: &str) {
    std::fs::write(path, content).unwrap();
}

fn people_csv() -> String {
    "name,age,city\nAda,36,London\nGrace,28,New York\n".to_string()
}

#[test]
fn get_rows_maps_by_header() {
    let path = temp_path("reader-basic.csv");
    write_csv(&path, &people_csv());
    let rows = SimpleExcelReader::create(&path).get_rows().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "Ada");
    assert_eq!(rows[0]["age"], "36");
    assert_eq!(rows[1]["city"], "New York");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn get_headers_returns_the_header_row() {
    let path = temp_path("reader-headers.csv");
    write_csv(&path, &people_csv());
    let headers = SimpleExcelReader::create(&path).get_headers().unwrap();
    assert_eq!(
        headers,
        Some(vec![
            "name".to_string(),
            "age".to_string(),
            "city".to_string()
        ])
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn no_header_row_keys_by_column_index() {
    let path = temp_path("reader-noheader.csv");
    write_csv(&path, "Ada,36\nGrace,28\n");
    let rows = SimpleExcelReader::create(&path)
        .no_header_row()
        .get_rows()
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["0"], "Ada");
    assert_eq!(rows[0]["1"], "36");
    assert!(SimpleExcelReader::create(&path)
        .no_header_row()
        .get_headers()
        .unwrap()
        .is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn use_headers_overrides_the_file_headers() {
    let path = temp_path("reader-custom-headers.csv");
    write_csv(&path, &people_csv());
    let rows = SimpleExcelReader::create(&path)
        .use_headers(["person", "years", "town"])
        .get_rows()
        .unwrap();
    assert_eq!(rows[0]["person"], "Ada");
    assert_eq!(rows[0]["years"], "36");
    assert_eq!(rows[0]["town"], "London");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn header_on_row_skips_title_rows() {
    let path = temp_path("reader-header-on-row.csv");
    write_csv(&path, "People list\nExported today\nname,age\nAda,36\n");
    let rows = SimpleExcelReader::create(&path)
        .header_on_row(2)
        .get_rows()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "Ada");
    assert_eq!(rows[0]["age"], "36");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn trim_header_row_and_snake_case() {
    let path = temp_path("reader-trim-snake.csv");
    write_csv(&path, " First Name ,AGE\nAda,36\n");
    let rows = SimpleExcelReader::create(&path)
        .trim_header_row()
        .headers_to_snake_case()
        .get_rows()
        .unwrap();
    assert_eq!(rows[0]["first_name"], "Ada");
    assert_eq!(rows[0]["age"], "36");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn skip_and_take_slice_the_data_rows() {
    let path = temp_path("reader-skip-take.csv");
    write_csv(&path, &people_csv());
    let rows = SimpleExcelReader::create(&path)
        .skip(1)
        .take(1)
        .get_rows()
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "Grace");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn custom_delimiter_and_enclosure() {
    let path = temp_path("reader-delim.csv");
    write_csv(&path, "name;age\n'Ada';36\n");
    let rows = SimpleExcelReader::create(&path)
        .use_delimiter(b';')
        .use_field_enclosure(b'\'')
        .get_rows()
        .unwrap();
    assert_eq!(rows[0]["name"], "Ada");
    assert_eq!(rows[0]["age"], "36");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn rows_lazy_streams_csv_without_loading_it() {
    let path = temp_path("reader-lazy.csv");
    write_csv(&path, &people_csv());
    let mut rows = SimpleExcelReader::create(&path).rows_lazy().unwrap();
    assert_eq!(
        rows.headers(),
        Some(["name".to_string(), "age".to_string(), "city".to_string()].as_slice())
    );
    let first: HashMap<String, String> = rows.next().unwrap().unwrap();
    assert_eq!(first["name"], "Ada");
    let rest: Vec<_> = rows.map(|r| r.unwrap()).collect();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0]["name"], "Grace");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn rows_lazy_respects_skip_take_and_limits() {
    let path = temp_path("reader-lazy-limits.csv");
    write_csv(&path, &people_csv());
    let rows: Vec<_> = SimpleExcelReader::create(&path)
        .skip(1)
        .take(1)
        .rows_lazy()
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "Grace");
    let limited = SimpleExcelReader::create(&path)
        .with_limits(ReadLimits::new().with_max_rows(2))
        .rows_lazy()
        .unwrap()
        .collect::<Vec<_>>();
    // Header plus two data rows is three rows; the third trips the limit.
    assert_eq!(limited.len(), 2);
    assert!(limited[1].is_err());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn rows_lazy_rejects_workbooks() {
    let path = temp_path("reader-lazy-xlsx.xlsx");
    SimpleExcelWriter::create(&path)
        .add_row(["name"])
        .add_row(["Ada"])
        .write()
        .unwrap();
    let err = SimpleExcelReader::create(&path).rows_lazy().unwrap_err();
    assert!(matches!(
        err,
        rupirate_simple_excel::SimpleExcelError::UnsupportedFormat(_)
    ));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn sheet_names_and_selection_for_xlsx() {
    let path = temp_path("reader-sheets.xlsx");
    SimpleExcelWriter::create(&path)
        .add_row(["a"])
        .add_row(["1"])
        .add_new_sheet("Second")
        .add_row(["b"])
        .add_row(["2"])
        .write()
        .unwrap();
    assert_eq!(
        SimpleExcelReader::create(&path).sheet_names().unwrap(),
        vec!["Sheet1".to_string(), "Second".to_string()]
    );
    let second = SimpleExcelReader::create(&path)
        .from_sheet_name("Second")
        .get_rows()
        .unwrap();
    assert_eq!(second[0]["b"], "2");
    let by_index = SimpleExcelReader::create(&path)
        .from_sheet(1)
        .get_rows()
        .unwrap();
    assert_eq!(by_index[0]["b"], "2");
    let missing = SimpleExcelReader::create(&path)
        .from_sheet_name("Nope")
        .get_rows()
        .unwrap_err();
    assert!(matches!(
        missing,
        rupirate_simple_excel::SimpleExcelError::SheetNotFound(_)
    ));
    let out_of_range = SimpleExcelReader::create(&path)
        .from_sheet(9)
        .get_rows()
        .unwrap_err();
    assert!(matches!(
        out_of_range,
        rupirate_simple_excel::SimpleExcelError::SheetNotFound(_)
    ));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn xls_and_ods_fixtures_read_back() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let xls = SimpleExcelReader::create(dir.join("people.xls"))
        .get_rows()
        .unwrap();
    assert_eq!(xls.len(), 2);
    assert_eq!(xls[0]["name"], "Ada");
    assert_eq!(xls[1]["city"], "New York");
    let ods = SimpleExcelReader::create(dir.join("people.ods"))
        .get_rows()
        .unwrap();
    assert_eq!(ods.len(), 2);
    assert_eq!(ods[0]["name"], "Ada");
    assert_eq!(ods[1]["age"], "28");
}

#[test]
fn multi_sheet_xls_and_ods_select_by_name() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for file in ["multi.xls", "multi.ods"] {
        let path = dir.join(file);
        assert_eq!(
            SimpleExcelReader::create(&path).sheet_names().unwrap(),
            vec!["Sheet1".to_string(), "Second".to_string()],
            "{file} sheet names"
        );
        let second = SimpleExcelReader::create(&path)
            .from_sheet_name("Second")
            .get_rows()
            .unwrap();
        assert_eq!(second[0]["city"], "London", "{file} second sheet");
    }
}
