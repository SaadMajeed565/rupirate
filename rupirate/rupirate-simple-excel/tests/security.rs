//! Hostile-input tests: formula injection, zip-slip, zip bombs,
//! malformed files, and untrusted-sheet abuse. These run against local
//! code and local test data only.

use rupirate_simple_excel::{ReadLimits, Sheet, SimpleExcel, SimpleExcelError, SimpleExcelReader};

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("rupirate-simple-excel-{name}"))
}

#[test]
fn formula_injection_vectors_are_neutralized_in_csv() {
    let path = temp_path("sec-formula.csv");
    let vectors = vec![
        "=2+5+cmd|' /C calc'!A0",
        "+2+5+cmd|' /C calc'!A0",
        "-2+5+cmd|' /C calc'!A0",
        "@SUM(1+1)",
        "|2+5+cmd|' /C calc'!A0",
        "%2+5+cmd|' /C calc'!A0",
        "\t=2+5",
        "\r=2+5",
        "  =2+5",
        "=HYPERLINK(\"http://evil.example\",\"click\")",
    ];
    let rows: Vec<Vec<String>> = vectors.iter().map(|v| vec![v.to_string()]).collect();
    SimpleExcel::write_csv(&path, &rows).unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    // Every vector reads back with the quote prefix intact, as text.
    let back = SimpleExcel::read_csv(&path).unwrap();
    for (i, vector) in vectors.iter().enumerate() {
        assert_eq!(
            back.rows[i][0],
            format!("'{vector}"),
            "vector not neutralized: {vector:?}"
        );
    }
    // Nothing in the file starts a bare formula cell.
    for line in content.lines() {
        let first = line.chars().next().unwrap();
        assert!(
            !matches!(first, '=' | '+' | '-' | '@' | '|' | '%'),
            "bare formula start in line: {line:?}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn formula_like_values_in_xlsx_are_never_formulas() {
    let path = temp_path("sec-formula.xlsx");
    let sheet = Sheet::new("S", vec![vec!["=2+5".to_string(), "@SUM(1+1)".to_string()]]);
    SimpleExcel::write_xlsx(&path, &sheet).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut sheet_xml = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut sheet_xml,
    )
    .unwrap();
    assert!(
        !sheet_xml.contains("<f>"),
        "formula element in sheet XML: {sheet_xml}"
    );
    let back = SimpleExcel::read_xlsx(&path).unwrap();
    assert_eq!(back.rows[0][0], "=2+5");
    assert_eq!(back.rows[0][1], "@SUM(1+1)");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn zip_slip_entry_never_escapes_on_read() {
    // Build a valid workbook, then re-zip it with an entry whose name
    // traverses out of the archive. Reading must never create that file.
    let dir = temp_path("sec-zipslip");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    let good = dir.join("inner/good.xlsx");
    SimpleExcel::write_xlsx(
        &good,
        &Sheet::new("S", vec![vec!["name".to_string()], vec!["Ada".to_string()]]),
    )
    .unwrap();
    let good_bytes = std::fs::read(&good).unwrap();
    let mut source = zip::ZipArchive::new(std::io::Cursor::new(good_bytes)).unwrap();
    let crafted = dir.join("inner/crafted.xlsx");
    {
        let file = std::fs::File::create(&crafted).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for i in 0..source.len() {
            let mut entry = source.by_index(i).unwrap();
            let name = entry.name().unwrap().to_string();
            let mut contents = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut contents).unwrap();
            zip.start_file(name, options).unwrap();
            std::io::Write::write_all(&mut zip, &contents).unwrap();
        }
        zip.start_file("../evil.txt", options).unwrap();
        std::io::Write::write_all(&mut zip, b"pwned").unwrap();
        zip.finish().unwrap();
    }
    let back = SimpleExcel::read_xlsx(&crafted).unwrap();
    assert_eq!(back.rows[1], vec!["Ada"]);
    assert!(
        !dir.join("evil.txt").exists(),
        "zip-slip entry escaped the archive"
    );
    assert!(
        !dir.join("inner/evil.txt").exists(),
        "zip-slip entry landed beside the file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uncompressed_size_limit_stops_a_zip_bomb_before_parsing() {
    // 20,000 rows of repeated text: small compressed, megabytes of XML.
    let path = temp_path("sec-bomb.xlsx");
    let rows: Vec<Vec<String>> = (0..20_000)
        .map(|i| {
            vec![
                format!("row-{i}"),
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
            ]
        })
        .collect();
    SimpleExcel::write_xlsx(&path, &Sheet::new("S", rows)).unwrap();
    let compressed = std::fs::metadata(&path).unwrap().len();
    assert!(
        compressed < 300_000,
        "fixture not compressible: {compressed}"
    );
    // Without the limit the file reads fine.
    let back = SimpleExcel::read_xlsx(&path).unwrap();
    assert_eq!(back.rows.len(), 20_000);
    // With a 1 MB uncompressed limit it is refused before parsing.
    let err = SimpleExcelReader::create(&path)
        .with_limits(ReadLimits::new().with_max_uncompressed_bytes(1_000_000))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, SimpleExcelError::UncompressedTooLarge { .. }),
        "wrong error: {err:?}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn file_size_and_row_limits_are_enforced() {
    let csv = temp_path("sec-limits.csv");
    std::fs::write(&csv, "a,b\n1,2\n3,4\n5,6\n").unwrap();
    let err = SimpleExcelReader::create(&csv)
        .with_limits(ReadLimits::new().with_max_file_bytes(5))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, SimpleExcelError::FileTooLarge { .. }),
        "wrong error: {err:?}"
    );
    let err = SimpleExcelReader::create(&csv)
        .with_limits(ReadLimits::new().with_max_rows(2))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, SimpleExcelError::TooManyRows { .. }),
        "wrong error: {err:?}"
    );
    let xlsx = temp_path("sec-limits.xlsx");
    SimpleExcel::write_xlsx(
        &xlsx,
        &Sheet::new(
            "S",
            vec![
                vec!["a".to_string()],
                vec!["1".to_string()],
                vec!["2".to_string()],
            ],
        ),
    )
    .unwrap();
    let err = SimpleExcelReader::create(&xlsx)
        .with_limits(ReadLimits::new().with_max_rows(2))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, SimpleExcelError::TooManyRows { .. }),
        "wrong error: {err:?}"
    );
    let _ = std::fs::remove_file(&csv);
    let _ = std::fs::remove_file(&xlsx);
}

#[test]
fn malformed_files_error_instead_of_panicking() {
    let not_zip = temp_path("sec-notzip.xlsx");
    std::fs::write(&not_zip, b"this is not a zip file at all").unwrap();
    assert!(SimpleExcel::read_xlsx(&not_zip).is_err());
    let truncated = temp_path("sec-truncated.xlsx");
    let good = temp_path("sec-good.xlsx");
    SimpleExcel::write_xlsx(&good, &Sheet::new("S", vec![vec!["a".to_string()]])).unwrap();
    let bytes = std::fs::read(&good).unwrap();
    std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    assert!(SimpleExcel::read_xlsx(&truncated).is_err());
    let empty = temp_path("sec-empty.xlsx");
    std::fs::write(&empty, b"").unwrap();
    assert!(SimpleExcel::read_xlsx(&empty).is_err());
    let empty_csv = temp_path("sec-empty.csv");
    std::fs::write(&empty_csv, b"").unwrap();
    assert_eq!(SimpleExcel::read_csv(&empty_csv).unwrap().rows.len(), 0);
    let _ = std::fs::remove_file(&not_zip);
    let _ = std::fs::remove_file(&truncated);
    let _ = std::fs::remove_file(&good);
    let _ = std::fs::remove_file(&empty);
    let _ = std::fs::remove_file(&empty_csv);
}

#[test]
fn invalid_utf8_csv_is_an_error_not_garbage() {
    let path = temp_path("sec-utf8.csv");
    std::fs::write(&path, [0x61, 0x2c, 0xFF, 0xFE, 0x0a]).unwrap();
    assert!(SimpleExcel::read_csv(&path).is_err());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unterminated_quote_does_not_panic() {
    let path = temp_path("sec-quote.csv");
    std::fs::write(&path, "a,b\n\"unterminated,2\n").unwrap();
    // The csv parser either errors or returns the partial record; the
    // crate must not panic and must not silently invent rows.
    let result = SimpleExcel::read_csv(&path);
    if let Ok(sheet) = result {
        assert!(sheet.rows.len() <= 2);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn wide_rows_and_empty_sheets_round_trip() {
    let path = temp_path("sec-wide.xlsx");
    let wide: Vec<String> = (0..20_000).map(|i| format!("c{i}")).collect();
    SimpleExcel::write_xlsx(&path, &Sheet::new("S", vec![wide.clone()])).unwrap();
    let back = SimpleExcel::read_xlsx(&path).unwrap();
    assert_eq!(back.rows[0], wide);
    let empty = temp_path("sec-empty-sheet.xlsx");
    SimpleExcel::write_xlsx(&empty, &Sheet::new("S", vec![])).unwrap();
    let back = SimpleExcel::read_xlsx(&empty).unwrap();
    assert!(back.rows.is_empty());
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&empty);
}

#[test]
fn writing_zero_sheets_gives_one_empty_sheet() {
    let path = temp_path("sec-zero-sheets.xlsx");
    SimpleExcel::write_sheets(&path, &[]).unwrap();
    assert_eq!(SimpleExcel::sheet_names(&path).unwrap(), vec!["Sheet1"]);
    let back = SimpleExcel::read_xlsx(&path).unwrap();
    assert_eq!(back.name, "Sheet1");
    assert!(back.rows.is_empty());
    let _ = std::fs::remove_file(&path);
}
