use lopdf::{Document, EncryptionState, EncryptionVersion, Permissions};
use rupirate_pdf_to_text::{extract_text, extract_text_with_password, Pdf, PdfToTextError};
use std::io::Write;

// ---------------------------------------------------------------------------
// Fixture builder: a small PDF with one shared Helvetica font, one content
// stream per page, an optional Info dictionary, and a trailer /ID (the /ID
// is needed to encrypt the file with lopdf in the password tests).
// ---------------------------------------------------------------------------

fn build_pdf(streams: &[&[u8]], info: Option<&str>) -> Vec<u8> {
    let n = streams.len() as u32;
    let mut pdf = Vec::new();
    let mut offsets: Vec<(u32, usize)> = Vec::new();
    let obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<(u32, usize)>, num: u32, body: &[u8]| {
        offsets.push((num, pdf.len()));
        pdf.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };

    pdf.extend_from_slice(b"%PDF-1.4\n");
    obj(
        &mut pdf,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i)).collect();
    obj(
        &mut pdf,
        &mut offsets,
        2,
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).as_bytes(),
    );
    let font_num = 3 + 2 * n;
    for (i, _) in streams.iter().enumerate() {
        let page_num = 3 + i as u32;
        let content_num = 3 + n + i as u32;
        obj(
            &mut pdf,
            &mut offsets,
            page_num,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content_num} 0 R /Resources << /Font << /F1 {font_num} 0 R >> >> >>"
            )
            .as_bytes(),
        );
    }
    for (i, stream) in streams.iter().enumerate() {
        let content_num = 3 + n + i as u32;
        let mut body = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
        body.extend_from_slice(stream);
        body.extend_from_slice(b"\nendstream");
        obj(&mut pdf, &mut offsets, content_num, &body);
    }
    obj(
        &mut pdf,
        &mut offsets,
        font_num,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    let info_num = font_num + 1;
    if let Some(info_body) = info {
        obj(&mut pdf, &mut offsets, info_num, info_body.as_bytes());
    }

    let max_num = offsets.iter().map(|(num, _)| *num).max().unwrap();
    let xref_pos = pdf.len();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", max_num + 1).into_bytes();
    let mut by_num = offsets.clone();
    by_num.sort();
    for num in 1..=max_num {
        match by_num.iter().find(|(n, _)| *n == num) {
            Some((_, off)) => xref.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes()),
            None => xref.extend_from_slice(b"0000000000 00000 f \n"),
        }
    }
    pdf.extend_from_slice(&xref);
    let info_entry = match info {
        Some(_) => format!(" /Info {info_num} 0 R"),
        None => String::new(),
    };
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R{info_entry} /ID [<0123456789ABCDEF0123456789ABCDEF><FEDCBA9876543210FEDCBA9876543210>] >>\nstartxref\n{xref_pos}\n%%EOF\n",
            max_num + 1
        )
        .as_bytes(),
    );
    pdf
}

fn one_page(stream: &[u8]) -> Vec<u8> {
    build_pdf(&[stream], None)
}

fn encrypt_pdf(bytes: &[u8], user_password: &str) -> Vec<u8> {
    let mut doc = Document::load_mem(bytes).unwrap();
    let state = EncryptionState::try_from(EncryptionVersion::V1 {
        document: &doc,
        owner_password: "owner",
        user_password,
        permissions: Permissions::all(),
    })
    .unwrap();
    doc.encrypt(&state).unwrap();
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn write_temp(bytes: &[u8], name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(name);
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(bytes).unwrap();
    path
}

// ---------------------------------------------------------------------------
// Plain extraction
// ---------------------------------------------------------------------------

#[test]
fn non_pdf_bytes_are_rejected() {
    assert!(matches!(
        Pdf::from_bytes(b"hello, not a pdf").unwrap_err(),
        PdfToTextError::InvalidPdf(_)
    ));
}

#[test]
fn missing_file_is_rejected() {
    assert!(matches!(
        extract_text("/tmp/no-such-pdf-xyz.pdf").unwrap_err(),
        PdfToTextError::Unreadable { .. }
    ));
}

#[test]
fn directory_is_unreadable_not_a_parse_error() {
    assert!(matches!(
        Pdf::from_path("/tmp").unwrap_err(),
        PdfToTextError::Unreadable { .. }
    ));
}

#[test]
fn multi_page_text_is_in_page_order() {
    let bytes = build_pdf(
        &[
            b"BT /F1 24 Tf 100 700 Td (Page one) Tj ET",
            b"BT /F1 24 Tf 100 700 Td (Page two) Tj ET",
        ],
        None,
    );
    let pdf = Pdf::from_bytes(&bytes).unwrap();
    assert_eq!(pdf.page_count(), 2);
    assert_eq!(pdf.text().unwrap(), "Page one\nPage two\n");
    assert_eq!(
        pdf.text_per_page().unwrap(),
        vec!["Page one\n".to_string(), "Page two\n".to_string()]
    );
}

#[test]
fn text_of_pages_keeps_the_given_order() {
    let bytes = build_pdf(
        &[
            b"BT /F1 24 Tf 100 700 Td (Page one) Tj ET",
            b"BT /F1 24 Tf 100 700 Td (Page two) Tj ET",
        ],
        None,
    );
    let pdf = Pdf::from_bytes(&bytes).unwrap();
    assert_eq!(pdf.text_of_pages(&[2, 1]).unwrap(), "Page two\nPage one\n");
    assert_eq!(pdf.text_of_pages(&[1, 1]).unwrap(), "Page one\nPage one\n");
    assert_eq!(pdf.text_of_pages(&[]).unwrap(), "");
    assert_eq!(pdf.text_of_page(0).unwrap(), "");
}

#[test]
fn page_ranges() {
    let bytes = build_pdf(
        &[
            b"BT /F1 24 Tf 100 700 Td (Page one) Tj ET",
            b"BT /F1 24 Tf 100 700 Td (Page two) Tj ET",
            b"BT /F1 24 Tf 100 700 Td (Page three) Tj ET",
        ],
        None,
    );
    let pdf = Pdf::from_bytes(&bytes).unwrap();
    assert_eq!(
        pdf.text_of_page_range(2, 3).unwrap(),
        "Page two\nPage three\n"
    );
    // Ranges clamp to the document: page 99 does not exist.
    assert_eq!(pdf.text_of_page_range(3, 99).unwrap(), "Page three\n");
    // Reversed and empty ranges are empty, not errors.
    assert_eq!(pdf.text_of_page_range(3, 2).unwrap(), "");
    assert_eq!(pdf.text_of_page_range(9, 9).unwrap(), "");
    // A hostile range must not allocate a huge page list.
    assert_eq!(
        pdf.text_of_page_range(1, u32::MAX).unwrap(),
        "Page one\nPage two\nPage three\n"
    );
    assert_eq!(
        pdf.text_layout_of_page_range(1, u32::MAX).unwrap(),
        "Page one\nPage two\nPage three"
    );
}

#[test]
fn empty_pages_contribute_nothing() {
    let bytes = build_pdf(&[b"", b"BT /F1 24 Tf 100 700 Td (Hello) Tj ET"], None);
    let pdf = Pdf::from_bytes(&bytes).unwrap();
    assert_eq!(pdf.page_count(), 2);
    assert_eq!(pdf.text().unwrap(), "Hello\n");
    assert_eq!(
        pdf.text_per_page().unwrap(),
        vec!["".to_string(), "Hello\n".to_string()]
    );
    assert_eq!(pdf.text_layout().unwrap(), "Hello");
}

// ---------------------------------------------------------------------------
// Layout extraction
// ---------------------------------------------------------------------------

#[test]
fn layout_keeps_columns_in_reading_order() {
    // Stream order is Name, Age, Alice, 30. Visually it is a two-column
    // table: the layout output must read row by row instead.
    let stream = b"BT /F1 12 Tf 1 0 0 1 100 700 Tm (Name) Tj 1 0 0 1 300 700 Tm (Age) Tj 1 0 0 1 100 680 Tm (Alice) Tj 1 0 0 1 300 680 Tm (30) Tj ET";
    let pdf = Pdf::from_bytes(&one_page(stream)).unwrap();
    assert_eq!(pdf.text().unwrap(), "NameAgeAlice30\n");
    let layout = pdf.text_layout().unwrap();
    let lines: Vec<&str> = layout.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("Name"), "line 0 was {:?}", lines[0]);
    assert!(lines[0].ends_with("Age"), "line 0 was {:?}", lines[0]);
    assert!(lines[1].starts_with("Alice"), "line 1 was {:?}", lines[1]);
    assert!(lines[1].ends_with("30"), "line 1 was {:?}", lines[1]);
    // Same page, same result through the single-page entry point.
    assert_eq!(pdf.text_layout_of_page(1).unwrap(), layout);
    assert_eq!(pdf.text_layout_of_page(99).unwrap(), "");
}

#[test]
fn layout_follows_cm_positioning() {
    // Run B sits at x 100 but a `cm` shifts it to 150; run A sits at 300
    // with no shift. Reading order must be B then A.
    let stream = b"BT /F1 12 Tf 1 0 0 1 300 700 Tm (AAA) Tj ET q 1 0 0 1 50 0 cm BT /F1 12 Tf 1 0 0 1 100 700 Tm (BBB) Tj ET Q";
    let pdf = Pdf::from_bytes(&one_page(stream)).unwrap();
    let layout = pdf.text_layout().unwrap();
    assert!(layout.starts_with("BBB"), "layout was {layout:?}");
    assert!(layout.ends_with("AAA"), "layout was {layout:?}");
}

#[test]
fn layout_follows_td_and_tstar_lines() {
    let stream = b"BT /F1 12 Tf 100 700 Td (First) Tj T* (Second) Tj ET";
    let pdf = Pdf::from_bytes(&one_page(stream)).unwrap();
    assert_eq!(pdf.text_layout().unwrap(), "First\nSecond");
}

#[test]
fn layout_joins_tj_array_runs_with_kerning() {
    // TJ with a -120 kern between "Hel" and "lo": one word, no space.
    // Note the plain extractor disagrees: lopdf inserts a space for the
    // kern and another after the TJ array, so text() reads "Hel lo ".
    // The layout walk tracks the kern as a small advance instead, which
    // is the better answer for a kerned word.
    let stream = b"BT /F1 12 Tf 100 700 Td [(Hel) -120 (lo)] TJ ET";
    let pdf = Pdf::from_bytes(&one_page(stream)).unwrap();
    assert_eq!(pdf.text_layout().unwrap(), "Hello");
    assert_eq!(pdf.text().unwrap(), "Hel lo \n");
}

#[test]
fn layout_handles_quote_operators() {
    // `'` moves to the next line and shows; `"` sets spacing first.
    // Operands come before the operator: `aw ac (string) "`.
    let stream = b"BT /F1 12 Tf 12 TL 100 700 Td (One) Tj ' (Two) Tj 0 0 (Three) \" ET";
    let pdf = Pdf::from_bytes(&one_page(stream)).unwrap();
    let layout = pdf.text_layout().unwrap();
    assert_eq!(layout, "One\nTwo\nThree");
}

// ---------------------------------------------------------------------------
// Words with boxes
// ---------------------------------------------------------------------------

#[test]
fn words_carry_positions() {
    let stream = b"BT /F1 12 Tf 1 0 0 1 100 700 Tm (Hello world) Tj ET";
    let pdf = Pdf::from_bytes(&one_page(stream)).unwrap();
    let words = pdf.words().unwrap();
    assert_eq!(words.len(), 2);
    assert_eq!(words[0].text, "Hello");
    assert_eq!(words[0].page, 1);
    assert!((words[0].x0 - 100.0).abs() < 0.01, "x0 was {}", words[0].x0);
    assert!(words[0].x1 > words[0].x0);
    assert!(words[0].y0 < 700.0 && words[0].y1 > 700.0);
    assert_eq!(words[1].text, "world");
    assert!(words[1].x0 > words[0].x1);
    assert_eq!(pdf.words_of_page(99).unwrap().len(), 0);
}

// ---------------------------------------------------------------------------
// Metadata
// ---------------------------------------------------------------------------

#[test]
fn metadata_from_path_and_from_loaded_document() {
    let bytes = build_pdf(
        &[b"BT /F1 24 Tf 100 700 Td (Hi) Tj ET"],
        Some("<< /Title (Test Doc) /Author (Panda) /Creator (lopdf test) >>"),
    );
    let path = write_temp(&bytes, "rupirate-pdf-meta.pdf");
    let fast = Pdf::metadata_from_path(&path).unwrap();
    assert_eq!(fast.title.as_deref(), Some("Test Doc"));
    assert_eq!(fast.author.as_deref(), Some("Panda"));
    assert_eq!(fast.creator.as_deref(), Some("lopdf test"));
    assert_eq!(fast.page_count, 1);
    assert_eq!(fast.version, "1.4");

    let pdf = Pdf::from_bytes(&bytes).unwrap();
    assert_eq!(pdf.metadata(), fast);
    assert_eq!(Pdf::metadata_from_bytes(&bytes).unwrap(), fast);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn metadata_without_an_info_dictionary_is_empty() {
    let bytes = one_page(b"BT /F1 24 Tf 100 700 Td (Hi) Tj ET");
    let meta = Pdf::metadata_from_bytes(&bytes).unwrap();
    assert_eq!(meta.title, None);
    assert_eq!(meta.author, None);
    assert_eq!(meta.page_count, 1);
    assert_eq!(meta.version, "1.4");
}

#[test]
fn metadata_decodes_a_utf16_title() {
    // Title "Hi" as a UTF-16BE hex string with a BOM.
    let bytes = build_pdf(
        &[b"BT /F1 24 Tf 100 700 Td (Hi) Tj ET"],
        Some("<< /Title <FEFF00480069> >>"),
    );
    let meta = Pdf::metadata_from_bytes(&bytes).unwrap();
    assert_eq!(meta.title.as_deref(), Some("Hi"));
}

// ---------------------------------------------------------------------------
// Encrypted PDFs
// ---------------------------------------------------------------------------

#[test]
fn encrypted_pdf_without_a_password_is_an_error_not_empty_text() {
    let enc = encrypt_pdf(
        &one_page(b"BT /F1 24 Tf 100 700 Td (Secret text) Tj ET"),
        "secret",
    );
    // This is the hostile case: lopdf loads the file fine and reports
    // zero pages, which used to come back as Ok("") here.
    assert!(matches!(
        Pdf::from_bytes(&enc).unwrap_err(),
        PdfToTextError::Encrypted
    ));
    assert!(matches!(
        Pdf::metadata_from_bytes(&enc).unwrap_err(),
        PdfToTextError::Encrypted
    ));
}

#[test]
fn encrypted_pdf_with_passwords() {
    let enc = encrypt_pdf(
        &one_page(b"BT /F1 24 Tf 100 700 Td (Secret text) Tj ET"),
        "secret",
    );
    assert!(matches!(
        Pdf::from_bytes_with_password(&enc, "wrong").unwrap_err(),
        PdfToTextError::WrongPassword
    ));
    assert!(matches!(
        Pdf::from_bytes_with_password(&enc, "").unwrap_err(),
        PdfToTextError::WrongPassword
    ));
    let pdf = Pdf::from_bytes_with_password(&enc, "secret").unwrap();
    assert_eq!(pdf.page_count(), 1);
    assert!(pdf.text().unwrap().contains("Secret text"));
    // The owner password opens the document too.
    assert!(Pdf::from_bytes_with_password(&enc, "owner").is_ok());
    // Metadata works with the password and fails without it.
    let meta = Pdf::metadata_from_bytes_with_password(&enc, "secret").unwrap();
    assert_eq!(meta.page_count, 1);
    assert!(matches!(
        Pdf::metadata_from_bytes_with_password(&enc, "wrong").unwrap_err(),
        PdfToTextError::WrongPassword
    ));
    // The one-call helpers work with a password too.
    let path = write_temp(&enc, "rupirate-pdf-enc.pdf");
    assert!(extract_text(&path).is_err());
    assert!(extract_text_with_password(&path, "secret")
        .unwrap()
        .contains("Secret text"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn empty_user_password_loads_without_one() {
    // Encrypted with an empty user password: lopdf authenticates "".
    let enc = encrypt_pdf(&one_page(b"BT /F1 24 Tf 100 700 Td (Open) Tj ET"), "");
    let pdf = Pdf::from_bytes(&enc).unwrap();
    assert!(pdf.text().unwrap().contains("Open"));
}

// ---------------------------------------------------------------------------
// Size limits
// ---------------------------------------------------------------------------

#[test]
fn size_limits_refuse_oversized_input() {
    let bytes = one_page(b"BT /F1 24 Tf 100 700 Td (Hello) Tj ET");
    let err = Pdf::from_bytes_limited(&bytes, 10).unwrap_err();
    assert!(
        matches!(err, PdfToTextError::TooLarge { size, limit: 10 } if size as usize == bytes.len()),
        "error was {err:?}"
    );
    assert!(Pdf::from_bytes_limited(&bytes, bytes.len() as u64).is_ok());

    let path = write_temp(&bytes, "rupirate-pdf-limited.pdf");
    assert!(matches!(
        Pdf::from_path_limited(&path, 10).unwrap_err(),
        PdfToTextError::TooLarge { .. }
    ));
    assert!(Pdf::from_path_limited(&path, 1_000_000).is_ok());
    // A missing file still reports Unreadable, not TooLarge.
    assert!(matches!(
        Pdf::from_path_limited("/tmp/no-such-pdf-xyz.pdf", 10).unwrap_err(),
        PdfToTextError::Unreadable { .. }
    ));
    let _ = std::fs::remove_file(&path);
}

// ---------------------------------------------------------------------------
// Malformed input: no panics, clean errors
// ---------------------------------------------------------------------------

#[test]
fn malformed_inputs_are_errors_not_panics() {
    let good = one_page(b"BT /F1 24 Tf 100 700 Td (Hello) Tj ET");
    assert!(Pdf::from_bytes(b"").is_err());
    assert!(Pdf::from_bytes(&good[..100]).is_err());
    assert!(Pdf::from_bytes(b"%PDF-1.4\nthis is junk, not a pdf\n").is_err());
    // startxref points past the end of the file.
    let mut broken = good.clone();
    if let Some(pos) = broken.windows(9).position(|w| w == b"startxref") {
        let rest = &mut broken[pos + 10..];
        for byte in rest.iter_mut().take_while(|b| b.is_ascii_digit()) {
            *byte = b'9';
        }
    }
    assert!(Pdf::from_bytes(&broken).is_err());
    // A PDF that claims a million pages but has none loads as empty.
    let empty = build_pdf(&[], None);
    let pdf = Pdf::from_bytes(&empty).unwrap();
    assert_eq!(pdf.page_count(), 0);
    assert_eq!(pdf.text().unwrap(), "");
}

#[test]
fn bare_pages_and_unknown_fonts_return_empty_not_errors() {
    // A page with no Resources and no Contents at all.
    let bare = build_raw(&[
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
    ]);
    let pdf = Pdf::from_bytes(&bare).unwrap();
    assert_eq!(pdf.page_count(), 1);
    assert_eq!(pdf.text().unwrap(), "");
    assert_eq!(pdf.text_layout().unwrap(), "");
    assert_eq!(pdf.words().unwrap().len(), 0);

    // A page whose content names a font the Resources do not define: the
    // run is skipped, like lopdf does, instead of erroring.
    let unknown_font = build_raw(&[
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << >> >>",
        b"<< /Length 26 >>\nstream\nBT /F1 12 Tf 100 700 Td (Hi) Tj ET\nendstream",
    ]);
    let pdf = Pdf::from_bytes(&unknown_font).unwrap();
    assert_eq!(pdf.text().unwrap(), "");
    assert_eq!(pdf.text_layout().unwrap(), "");
    assert_eq!(pdf.words().unwrap().len(), 0);
}

/// Build a PDF from raw object bodies, numbered from 1. Used for pages
/// the regular builder cannot express, such as a page with no Resources.
fn build_raw(objects: &[&[u8]]) -> Vec<u8> {
    let mut pdf = Vec::new();
    let mut offsets: Vec<usize> = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    for (i, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let max_num = offsets.len() as u32;
    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", max_num + 1).as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            max_num + 1
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn lying_page_count_does_not_break_extraction() {
    // /Count says 9, but the page tree holds one page. The tree wins.
    let mut bytes = build_pdf(&[b"BT /F1 24 Tf 100 700 Td (Hello) Tj ET"], None);
    let marker = b"/Count 1";
    let pos = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap();
    bytes[pos + 7] = b'9';
    let pdf = Pdf::from_bytes(&bytes).unwrap();
    assert_eq!(pdf.page_count(), 1);
    assert_eq!(pdf.text().unwrap(), "Hello\n");
}

#[test]
fn read_limits_bound_pages_text_and_words() {
    use rupirate_pdf_to_text::ReadLimits;
    let bytes = build_pdf(
        &[b"BT /F1 24 Tf 100 700 Td (Hello limits world) Tj ET"],
        None,
    );
    // Page limit.
    assert!(matches!(
        Pdf::from_bytes_with_limits(&bytes, ReadLimits::new().with_max_pages(0), None),
        Err(PdfToTextError::LimitExceeded { kind: "pages", .. })
    ));
    // Text limit applies to every extraction shape.
    let pdf = Pdf::from_bytes_with_limits(&bytes, ReadLimits::new().with_max_text_bytes(4), None)
        .unwrap();
    assert!(pdf.text().is_err());
    assert!(pdf.text_layout().is_err());
    // Word limit.
    let pdf =
        Pdf::from_bytes_with_limits(&bytes, ReadLimits::new().with_max_words(1), None).unwrap();
    assert!(matches!(
        pdf.words(),
        Err(PdfToTextError::LimitExceeded { kind: "words", .. })
    ));
    // Byte limit checked before parsing, with password support combined.
    assert!(matches!(
        Pdf::from_bytes_with_limits(&bytes, ReadLimits::new().with_max_bytes(10), Some("pw")),
        Err(PdfToTextError::TooLarge { .. })
    ));
    // Untrusted preset loads a normal document fine.
    let pdf = Pdf::from_bytes_with_limits(&bytes, ReadLimits::untrusted(), None).unwrap();
    assert!(pdf.text().unwrap().contains("Hello limits"));
    // Debug never dumps document content.
    assert!(!format!("{pdf:?}").contains("Hello"));
}
