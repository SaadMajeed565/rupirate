//! Group E security-audit PoCs (2026-12-23): each test failed
//! before its fix and stays as the regression test.

use std::io::Write;

use rupirate_excel::{escape_csv_formula, ReadLimits, Spreadsheet, SpreadsheetReader};

fn ods_with_content_xml(xml: &str) -> Vec<u8> {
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
fn ods_repeated_text_cell_cannot_amplify_past_text_budget() {
    // One 8 KiB text cell repeated across all 16,384 columns would
    // clone ~128 MiB of cell text out of a ~9 KiB archive. The cell
    // count caps allow it (16,384 cells); the expanded-text budget
    // must not.
    let text = "A".repeat(8192);
    let xml = format!(
        r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell table:number-columns-repeated="16384" office:value-type="string"><text:p>{text}</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#
    );
    let bytes = ods_with_content_xml(&xml);
    assert!(bytes.len() < 32 * 1024, "archive grew: {}", bytes.len());
    let result = Spreadsheet::from_ods_bytes(&bytes, false);
    assert!(
        result.is_err(),
        "repeated-text ODS amplified past the text budget"
    );
}

#[test]
fn ods_space_expansion_cannot_amplify_past_text_budget() {
    // 100 cells each expanding <text:s> to 1 MiB of spaces: 100 MiB
    // of cell text from a few KiB of XML, well under every cell cap.
    let cell = r#"<table:table-cell office:value-type="string"><text:p><text:s text:c="1048576"/></text:p></table:table-cell>"#;
    let xml = format!(
        r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet><table:table table:name="S"><table:table-row>{}</table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#,
        cell.repeat(100)
    );
    let bytes = ods_with_content_xml(&xml);
    let result = Spreadsheet::from_ods_bytes(&bytes, false);
    assert!(
        result.is_err(),
        "text:s expansion amplified past the text budget"
    );
}

#[test]
fn csv_formula_escape_skips_control_and_unicode_prefixes() {
    // Spreadsheet apps strip/ignore assorted leading controls and
    // invisible characters before deciding a cell is a formula; the
    // escape must look past all of them, not just ASCII whitespace.
    for payload in [
        "\u{0}=2+5",
        "\u{1}=2+5",
        "\u{7f}=2+5",
        "\u{00a0}=2+5",
        "\u{2003}=2+5",
        "\u{200b}=2+5",
        "\u{200d}@SUM(1+1)",
        "\u{2060}+2+5",
        "\u{00ad}-2+5",
    ] {
        let escaped = escape_csv_formula(payload);
        assert!(
            escaped.starts_with('\''),
            "{payload:?} was not escaped: {escaped:?}"
        );
    }
    // Plain numbers behind the same prefixes stay numbers.
    assert_eq!(escape_csv_formula("\u{00a0}-42"), "\u{00a0}-42");
}

#[test]
fn lazy_csv_enforces_file_byte_limit_while_streaming() {
    // The file grows after the stat check at iterator creation
    // (TOCTOU / FIFO / appended upload): the byte limit must be
    // enforced on the stream itself, not only on the initial size.
    let dir = std::env::temp_dir().join(format!("rupirate-excel-audit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("growing.csv");
    std::fs::write(&path, "a\n1\n").unwrap();
    let mut rows = SpreadsheetReader::create(&path)
        .with_limits(ReadLimits::new().max_file_bytes(64))
        .rows_lazy()
        .unwrap();
    // Grow the file well past the limit after creation.
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    for i in 0..200 {
        writeln!(file, "{i}").unwrap();
    }
    drop(file);
    let results: Vec<_> = rows.by_ref().collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        results.iter().any(|r| r.is_err()),
        "lazy CSV streamed past max_file_bytes: {} rows ok",
        results.iter().filter(|r| r.is_ok()).count()
    );
}
