//! Hostile-input tests: files from untrusted sources must not escape
//! the reader, expand, or blow up memory. All fixtures live under
//! `tests/fixtures/` and are local only.

use rupirate_excel::{Cell, Excel, ExcelConfig, ImportOptions, Spreadsheet};

fn excel() -> Excel {
    Excel::new(ExcelConfig {
        chunk_size: 100,
        delimiter: ",".into(),
        has_headers: true,
        xlsx_has_headers: true,
        max_file_bytes: 0,
        max_rows: 0,
        csv_use_bom: false,
    })
}

fn limited(max_file_bytes: usize, max_rows: usize) -> Excel {
    Excel::new(ExcelConfig {
        chunk_size: 100,
        delimiter: ",".into(),
        has_headers: true,
        xlsx_has_headers: true,
        max_file_bytes,
        max_rows,
        csv_use_bom: false,
    })
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("tests/fixtures/{name}")).unwrap()
}

#[test]
fn zip_slip_entries_create_no_files() {
    // zip-slip.xlsx is a valid workbook plus entries named
    // `../evil.txt` and `xl/worksheets/../../evil2.txt`. The reader
    // parses zip entries in memory and never writes them to disk, so
    // no file may appear anywhere.
    for path in [
        "evil.txt",
        "../evil.txt",
        "tests/fixtures/evil.txt",
        "xl/evil2.txt",
    ] {
        let _ = std::fs::remove_file(path);
    }
    let bytes = fixture("zip-slip.xlsx");
    let sheet = Spreadsheet::from_xlsx_bytes(&bytes, true).unwrap();
    assert_eq!(sheet.first_sheet().unwrap().row_count(), 3);
    assert_eq!(
        sheet.first_sheet().unwrap().get(1, 0).unwrap().as_str(),
        Some("Taylor")
    );
    for path in [
        "evil.txt",
        "../evil.txt",
        "tests/fixtures/evil.txt",
        "xl/evil2.txt",
    ] {
        assert!(!std::path::Path::new(path).exists(), "{path} was created");
    }
}

#[test]
fn xxe_entity_is_never_expanded() {
    // xxe.xlsx defines `<!ENTITY xxe "EXPANDED_SECRET">` in
    // sharedStrings.xml and references `&xxe;`. The XML parser must
    // not expand it: the read fails closed, and the secret never
    // appears in any value or error.
    let bytes = fixture("xxe.xlsx");
    let result = Spreadsheet::from_xlsx_bytes(&bytes, true);
    assert!(result.is_err(), "XXE file read successfully: {result:?}");
    let error = result.unwrap_err().to_string();
    assert!(!error.contains("EXPANDED_SECRET"), "{error}");
}

#[test]
fn big_file_row_limit_stops_the_read() {
    // big.xlsx holds 2000 data rows in a 40 KB zip: a small input
    // that expands large. The row limit must refuse it before the
    // caller ever sees the rows.
    let bytes = fixture("big.xlsx");
    assert!(bytes.len() < 100_000, "fixture grew: {}", bytes.len());
    assert!(matches!(
        limited(0, 100).read_xlsx(&bytes),
        Err(rupirate_excel::ExcelError::TooManyRows {
            rows: 2001,
            max: 100
        })
    ));
    assert!(matches!(
        Spreadsheet::from_xlsx_bytes_with_limits(&bytes, true, 100),
        Err(rupirate_excel::ExcelError::TooManyRows { .. })
    ));
    let sheet = limited(0, 0).read_xlsx(&bytes).unwrap();
    assert_eq!(sheet.first_sheet().unwrap().data_rows().len(), 2000);
}

#[test]
fn file_size_limit_stops_oversized_input() {
    let bytes = fixture("big.xlsx");
    assert!(matches!(
        limited(1024, 0).read_xlsx(&bytes),
        Err(rupirate_excel::ExcelError::FileTooLarge { .. })
    ));
    let csv = fixture("users.csv");
    assert!(matches!(
        limited(10, 0).read_csv(&csv),
        Err(rupirate_excel::ExcelError::FileTooLarge { .. })
    ));
}

#[test]
fn non_utf8_csv_is_an_error_not_mojibake() {
    let bytes = b"Name,Age\nTaylor,\xFF\n";
    assert!(excel().read_csv(bytes).is_err());
    assert!(excel()
        .import_csv_in_chunks(bytes, None, |_| Ok(()))
        .is_err());
}

#[test]
fn csv_formula_injection_is_escaped_on_export() {
    let sheet = Spreadsheet::from_rows(
        "S",
        ["v"],
        [
            vec![Cell::Text("=cmd|' /C calc'!A0".into())],
            vec![Cell::Text("\n@SUM(1+1)".into())],
            vec![Cell::Text("|DDE".into())],
            vec![Cell::Text("ordinary".into())],
        ],
    );
    let csv = excel().write_csv(&sheet).unwrap();
    let text = String::from_utf8(csv).unwrap();
    assert!(text.contains("'=cmd"), "{text}");
    assert!(text.contains("'|DDE"), "{text}");
    assert!(text.contains("ordinary"), "{text}");
    // Read it back: every hostile value must come back quote-prefixed,
    // so no cell a spreadsheet app opens starts with a formula trigger.
    // (The `\n@SUM` value spans two physical lines in the raw CSV
    // because the writer quotes the embedded newline; parsing back is
    // the only correct check for it.)
    let back = Spreadsheet::from_csv_bytes(text.as_bytes(), b',', true).unwrap();
    let back = back.first_sheet().unwrap();
    for r in 1..=4 {
        let value = back.get(r, 0).unwrap().as_str().unwrap();
        let first = value
            .chars()
            .find(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'));
        match r {
            1..=3 => assert_eq!(value.chars().next(), Some('\''), "row {r}: {value:?}"),
            _ => assert_eq!(first, Some('o'), "row {r}: {value:?}"),
        }
    }
}

#[test]
fn long_sheet_name_fails_cleanly_on_write() {
    let name = "x".repeat(40);
    let sheet = Spreadsheet::from_rows(name, ["a"], [vec![Cell::Number(1.0)]]);
    assert!(sheet.to_xlsx_bytes().is_err());
}

#[test]
fn ragged_and_empty_csv_rows_do_not_panic() {
    let csv = "A,B,C\n1\n1,2,3,4,5\n,,\n";
    let sheet = excel().read_csv(csv.as_bytes()).unwrap();
    let sheet = sheet.first_sheet().unwrap();
    assert_eq!(sheet.row_count(), 4);
    assert_eq!(sheet.get(1, 2), None);
    assert_eq!(sheet.get(2, 4).unwrap().as_str(), Some("5"));
    // The `,,` row is empty, so skip_empty_rows drops it in a chunked import.
    let mut processed = 0;
    let total = excel()
        .import_csv_in_chunks_with_options(
            csv.as_bytes(),
            ImportOptions::new().skip_empty_rows(true),
            None,
            |rows| {
                processed += rows.len();
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(total, 2);
    assert_eq!(processed, 2);
}

#[test]
fn garbage_bytes_fail_every_reader() {
    let junk = b"this is not a spreadsheet at all, just junk bytes 12345";
    assert!(excel().read_xlsx(junk).is_err());
    assert!(excel().read_xls(junk).is_err());
    assert!(excel().read_ods(junk).is_err());
    // CSV is plain text, so junk parses as one column; it must not panic.
    let sheet = excel().read_csv(junk).unwrap();
    assert_eq!(sheet.first_sheet().unwrap().row_count(), 1);
}
