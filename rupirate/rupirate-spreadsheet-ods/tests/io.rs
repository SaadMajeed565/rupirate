use rupirate_spreadsheet_ods::{Cell, Ods, OdsError, Sheet, TypedSheet, Workbook};

fn rows() -> Vec<Vec<String>> {
    vec![
        vec!["name".to_string(), "age".to_string()],
        vec!["Ada".to_string(), "36".to_string()],
    ]
}

#[test]
fn ods_round_trip_through_public_api() {
    let path = std::env::temp_dir().join("rupirate-ods-it.ods");
    Ods::write(&path, "People", &rows()).unwrap();
    let sheet = Ods::read(&path).unwrap();
    assert_eq!(sheet.name, "People");
    assert_eq!(sheet.rows, rows());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn invalid_bytes_are_rejected() {
    assert!(matches!(
        Ods::read_bytes(b"not an ods file").unwrap_err(),
        OdsError::Invalid(_)
    ));
}

#[test]
fn workbook_round_trip_through_public_api() {
    let workbook = Workbook::new(vec![
        Sheet::new("One", vec![vec!["1".to_string()]]),
        Sheet::new("Two", vec![vec!["2".to_string()]]),
    ]);
    let path = std::env::temp_dir().join("rupirate-ods-it-wb.ods");
    Ods::write_workbook(&path, &workbook).unwrap();
    assert_eq!(Ods::sheet_names(&path).unwrap(), vec!["One", "Two"]);
    assert_eq!(Ods::read_sheet(&path, "Two").unwrap().name, "Two");
    assert_eq!(Ods::read_workbook(&path).unwrap(), workbook);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn typed_round_trip_through_public_api() {
    let rows = vec![vec![
        Cell::Text("Ada".to_string()),
        Cell::Number(36.0),
        Cell::Boolean(true),
        Cell::Date("2026-12-08".to_string()),
        Cell::Formula {
            formula: "of:=SUM([.A1:.A2])".to_string(),
            value: "3".to_string(),
        },
    ]];
    let path = std::env::temp_dir().join("rupirate-ods-it-typed.ods");
    Ods::write_typed(&path, "Typed", &rows).unwrap();
    let back = Ods::read_typed(&path).unwrap();
    assert_eq!(back.rows, rows);
    assert_eq!(
        back.as_strings().rows[0],
        vec!["Ada", "36", "true", "2026-12-08", "3"]
    );
    assert_eq!(TypedSheet::new("T", rows).as_strings().name, "T");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_sheet_is_an_error() {
    let bytes = Ods::write_bytes("Only", &rows()).unwrap();
    let path = std::env::temp_dir().join("rupirate-ods-it-missing.ods");
    std::fs::write(&path, &bytes).unwrap();
    assert!(matches!(
        Ods::read_sheet(&path, "Nope").unwrap_err(),
        OdsError::Invalid(_)
    ));
    assert!(matches!(
        Ods::read_sheet_at(&path, 3).unwrap_err(),
        OdsError::Invalid(_)
    ));
    let _ = std::fs::remove_file(&path);
}
