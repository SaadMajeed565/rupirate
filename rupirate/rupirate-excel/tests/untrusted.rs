//! Hostile-input tests for the reader/writer builders: formula
//! injection, zip-slip, zip bombs, malformed files, and
//! untrusted-sheet abuse. These run against local code and local
//! test data only.

use rupirate_excel::{ExcelError, ReadLimits, SpreadsheetReader, SpreadsheetWriter};

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("rupirate-excel-{name}"))
}

/// Write rows of strings to a CSV file (no BOM, no header inference).
fn write_csv_rows(path: &std::path::Path, rows: &[Vec<String>]) {
    SpreadsheetWriter::create_without_bom(path)
        .add_rows(rows.iter().cloned())
        .write()
        .unwrap();
}

/// Write rows of strings as one named XLSX sheet.
fn write_xlsx_rows(path: &std::path::Path, name: &str, rows: Vec<Vec<String>>) {
    SpreadsheetWriter::create(path)
        .name_current_sheet(name)
        .add_rows(rows)
        .write()
        .unwrap();
}

/// Read a file back as rows of strings, header row included.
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
    write_csv_rows(&path, &rows);
    let content = std::fs::read_to_string(&path).unwrap();
    // Every vector reads back with the quote prefix intact, as text.
    let back_rows = read_string_rows(&path);
    for (i, vector) in vectors.iter().enumerate() {
        assert_eq!(
            back_rows[i][0],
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
    write_xlsx_rows(
        &path,
        "S",
        vec![vec!["=2+5".to_string(), "@SUM(1+1)".to_string()]],
    );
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
    let back = read_string_rows(&path);
    assert_eq!(back[0][0], "=2+5");
    assert_eq!(back[0][1], "@SUM(1+1)");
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
    write_xlsx_rows(
        &good,
        "S",
        vec![vec!["name".to_string()], vec!["Ada".to_string()]],
    );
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
    let back = read_string_rows(&crafted);
    assert_eq!(back[1], vec!["Ada"]);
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
    write_xlsx_rows(&path, "S", rows);
    let compressed = std::fs::metadata(&path).unwrap().len();
    assert!(
        compressed < 300_000,
        "fixture not compressible: {compressed}"
    );
    // Without the limit the file reads fine.
    let back = read_string_rows(&path);
    assert_eq!(back.len(), 20_000);
    // With a 1 MB uncompressed limit it is refused before parsing.
    let err = SpreadsheetReader::create(&path)
        .with_limits(ReadLimits::new().max_uncompressed_bytes(1_000_000))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, ExcelError::UncompressedTooLarge { .. }),
        "wrong error: {err:?}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn file_size_and_row_limits_are_enforced() {
    let csv = temp_path("sec-limits.csv");
    std::fs::write(&csv, "a,b\n1,2\n3,4\n5,6\n").unwrap();
    let err = SpreadsheetReader::create(&csv)
        .with_limits(ReadLimits::new().max_file_bytes(5))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, ExcelError::FileTooLarge { .. }),
        "wrong error: {err:?}"
    );
    let err = SpreadsheetReader::create(&csv)
        .with_limits(ReadLimits::new().max_rows(2))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, ExcelError::TooManyRows { .. }),
        "wrong error: {err:?}"
    );
    let xlsx = temp_path("sec-limits.xlsx");
    write_xlsx_rows(
        &xlsx,
        "S",
        vec![
            vec!["a".to_string()],
            vec!["1".to_string()],
            vec!["2".to_string()],
        ],
    );
    let err = SpreadsheetReader::create(&xlsx)
        .with_limits(ReadLimits::new().max_rows(2))
        .get_rows()
        .unwrap_err();
    assert!(
        matches!(err, ExcelError::TooManyRows { .. }),
        "wrong error: {err:?}"
    );
    let _ = std::fs::remove_file(&csv);
    let _ = std::fs::remove_file(&xlsx);
}

#[test]
fn malformed_files_error_instead_of_panicking() {
    let not_zip = temp_path("sec-notzip.xlsx");
    std::fs::write(&not_zip, b"this is not a zip file at all").unwrap();
    assert!(SpreadsheetReader::create(&not_zip).read().is_err());
    let truncated = temp_path("sec-truncated.xlsx");
    let good = temp_path("sec-good.xlsx");
    write_xlsx_rows(&good, "S", vec![vec!["a".to_string()]]);
    let bytes = std::fs::read(&good).unwrap();
    std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    assert!(SpreadsheetReader::create(&truncated).read().is_err());
    let empty = temp_path("sec-empty.xlsx");
    std::fs::write(&empty, b"").unwrap();
    assert!(SpreadsheetReader::create(&empty).read().is_err());
    let empty_csv = temp_path("sec-empty.csv");
    std::fs::write(&empty_csv, b"").unwrap();
    assert_eq!(read_string_rows(&empty_csv).len(), 0);
    let empty_ods = temp_path("sec-empty.ods");
    std::fs::write(&empty_ods, b"").unwrap();
    assert!(SpreadsheetReader::create(&empty_ods).read().is_err());
    let _ = std::fs::remove_file(&not_zip);
    let _ = std::fs::remove_file(&truncated);
    let _ = std::fs::remove_file(&good);
    let _ = std::fs::remove_file(&empty);
    let _ = std::fs::remove_file(&empty_csv);
    let _ = std::fs::remove_file(&empty_ods);
}

#[test]
fn invalid_utf8_csv_is_an_error_not_garbage() {
    let path = temp_path("sec-utf8.csv");
    std::fs::write(&path, [0x61, 0x2c, 0xFF, 0xFE, 0x0a]).unwrap();
    assert!(SpreadsheetReader::create(&path).read().is_err());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unterminated_quote_does_not_panic() {
    let path = temp_path("sec-quote.csv");
    std::fs::write(&path, "a,b\n\"unterminated,2\n").unwrap();
    // The csv parser either errors or returns the partial record; the
    // crate must not panic and must not silently invent rows.
    let result = SpreadsheetReader::create(&path).no_header_row().read();
    if let Ok(sheet) = result {
        assert!(sheet.first_sheet().unwrap().row_count() <= 2);
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn wide_rows_and_empty_sheets_round_trip() {
    let path = temp_path("sec-wide.xlsx");
    // 16,384 columns (XFD) is the XLSX maximum and round-trips.
    let wide: Vec<String> = (0..16_384).map(|i| format!("c{i}")).collect();
    write_xlsx_rows(&path, "S", vec![wide.clone()]);
    let back = read_string_rows(&path);
    assert_eq!(back[0], wide);
    // Past the limit the writer must refuse instead of emitting an
    // invalid workbook (calamine 0.40 rejects it on read), and must
    // not truncate the existing file.
    let before = std::fs::read(&path).unwrap();
    let too_wide: Vec<String> = (0..20_000).map(|i| format!("c{i}")).collect();
    assert!(SpreadsheetWriter::create(&path)
        .name_current_sheet("S")
        .add_row(too_wide)
        .write()
        .is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let empty = temp_path("sec-empty-sheet.xlsx");
    write_xlsx_rows(&empty, "S", vec![]);
    assert!(read_string_rows(&empty).is_empty());
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&empty);
}

#[test]
fn hostile_csv_options_are_errors_not_panics() {
    let path = temp_path("sec-delimiter.csv");
    std::fs::write(&path, "name,age\nAda,36\n").unwrap();
    // Delimiter == enclosure panics inside the csv crate.
    assert!(matches!(
        SpreadsheetReader::create(&path)
            .use_delimiter(b'"')
            .get_rows(),
        Err(ExcelError::InvalidCsvOptions(_))
    ));
    assert!(SpreadsheetReader::create(&path)
        .use_delimiter(0xC3)
        .rows_lazy()
        .is_err());
    // A failed write must not truncate the existing file.
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(SpreadsheetWriter::create(&path)
        .use_delimiter(b'\n')
        .add_row(["x"])
        .write()
        .is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn column_and_cell_limits_bound_wide_sheets() {
    let path = temp_path("sec-wide.csv");
    let wide = vec!["x".to_string(); 500].join(",");
    std::fs::write(&path, format!("a\n{wide}\n")).unwrap();
    let limits = ReadLimits::new().max_columns(10);
    assert!(matches!(
        SpreadsheetReader::create(&path)
            .with_limits(limits)
            .get_rows(),
        Err(ExcelError::TooManyColumns { .. })
    ));
    let limits = ReadLimits::new().max_cells(100);
    assert!(matches!(
        SpreadsheetReader::create(&path)
            .with_limits(limits)
            .get_rows(),
        Err(ExcelError::TooManyCells { .. })
    ));
    // The lazy iterator enforces them too, and take(0) reads nothing.
    let mut rows = SpreadsheetReader::create(&path)
        .with_limits(ReadLimits::new().max_columns(10))
        .rows_lazy()
        .unwrap();
    assert!(rows.next().unwrap().is_err());
    let mut none = SpreadsheetReader::create(&path)
        .skip(1_000_000)
        .take(0)
        .rows_lazy()
        .unwrap();
    assert!(none.next().is_none());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn sheet_names_limits_are_enforced() {
    let path = temp_path("sec-names.xlsx");
    write_xlsx_rows(&path, "S", vec![vec!["a".to_string()]]);
    assert!(matches!(
        SpreadsheetReader::create(&path)
            .with_limits(ReadLimits::new().max_file_bytes(1))
            .sheet_names(),
        Err(ExcelError::FileTooLarge { .. })
    ));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn xlsx_sheet_name_rules_match_excel() {
    let path = temp_path("sec-sheetnames.xlsx");
    for bad in ["History", "history", "'Data", "Data'"] {
        assert!(
            SpreadsheetWriter::create(&path)
                .name_current_sheet(bad)
                .write()
                .is_err(),
            "{bad:?} accepted"
        );
    }
    // Case-insensitive duplicates.
    assert!(SpreadsheetWriter::create(&path)
        .name_current_sheet("Data")
        .add_new_sheet("data")
        .write()
        .is_err());
    // Over-long cell.
    assert!(SpreadsheetWriter::create(&path)
        .name_current_sheet("S")
        .add_row(["x".repeat(32_768)])
        .write()
        .is_err());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn xlsx_preserves_significant_spaces_and_cr() {
    let path = temp_path("sec-spaces.xlsx");
    let rows = vec![vec!["  padded  ".to_string(), "a\r\nb".to_string()]];
    write_xlsx_rows(&path, "S", rows.clone());
    let back = read_string_rows(&path);
    assert_eq!(back, rows);
    let _ = std::fs::remove_file(&path);
}
