#![cfg(feature = "printpdf")]

//! The printpdf engine end to end, framework-free: the former
//! `rupirate-dompdf` package suite, re-pointed at the unified
//! builder. View/provider cases live in `tests/package.rs`.

use rupirate_pdf::{Engine, Margins, Orientation, PaperSize, Pdf, PdfError, PdfMetadata, Unit};

fn document(body: &str) -> String {
    format!("<!DOCTYPE html><html><head><title>t</title></head><body>{body}</body></html>")
}

fn printpdf(html: impl Into<String>) -> Pdf {
    Pdf::from_html(html).engine(Engine::PrintPdf)
}

/// The first `/MediaBox[0 0 W H]` in the PDF, in points. printpdf
/// writes compact dictionaries (`/MediaBox[0 0 595 842]`) and
/// rounds to points.
fn media_box(pdf: &[u8]) -> (f32, f32) {
    let text = String::from_utf8_lossy(pdf);
    let at = text.find("/MediaBox[").expect("the PDF has a MediaBox");
    let rest = &text[at + "/MediaBox[".len()..];
    let end = rest.find(']').expect("the MediaBox closes");
    let numbers: Vec<f32> = rest[..end]
        .split_whitespace()
        .map(|part| part.parse().expect("MediaBox numbers parse"))
        .collect();
    assert_eq!(numbers.len(), 4);
    (numbers[2], numbers[3])
}

/// The page count from the `/Type/Pages/Count N` node.
fn page_count(pdf: &[u8]) -> usize {
    let text = String::from_utf8_lossy(pdf);
    let at = text
        .find("/Type/Pages/Count ")
        .expect("the PDF has a page count");
    let rest = &text[at + "/Type/Pages/Count ".len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().expect("the page count parses")
}

#[tokio::test]
async fn renders_html_to_pdf() {
    let bytes = printpdf(document("<h1>Hello</h1><p>This is a PDF.</p>"))
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "PDF magic bytes");
    assert!(bytes.len() > 1_000);
    assert_eq!(page_count(&bytes), 1);
}

#[tokio::test]
async fn long_document_renders_multiple_pages() {
    let body =
        "<p>One more line of the long report, with enough words to fill the page.</p>".repeat(200);
    let bytes = printpdf(document(&body)).bytes().await.unwrap();
    assert!(
        page_count(&bytes) >= 2,
        "a 200-paragraph document spans pages, got {}",
        page_count(&bytes)
    );
}

#[tokio::test]
async fn paper_sizes_change_page_dimensions() {
    let bytes = printpdf(document("<p>Hi</p>"))
        .paper(PaperSize::A4)
        .orientation(Orientation::Portrait)
        .bytes()
        .await
        .unwrap();
    let (w, h) = media_box(&bytes);
    assert!((w - 595.28).abs() < 1.0, "A4 width in points, got {w}");
    assert!((h - 841.89).abs() < 1.0, "A4 height in points, got {h}");

    let bytes = printpdf(document("<p>Hi</p>"))
        .paper(PaperSize::Letter)
        .orientation(Orientation::Portrait)
        .bytes()
        .await
        .unwrap();
    let (w, h) = media_box(&bytes);
    assert!((w - 612.0).abs() < 1.0, "Letter width in points, got {w}");
    assert!((h - 792.0).abs() < 1.0, "Letter height in points, got {h}");
}

#[tokio::test]
async fn landscape_swaps_dimensions() {
    let bytes = printpdf(document("<p>Hi</p>"))
        .paper(PaperSize::A4)
        .orientation(Orientation::Landscape)
        .bytes()
        .await
        .unwrap();
    let (w, h) = media_box(&bytes);
    assert!((w - 841.89).abs() < 1.0, "landscape width, got {w}");
    assert!((h - 595.28).abs() < 1.0, "landscape height, got {h}");
}

#[tokio::test]
async fn save_writes_pdf_file() {
    let path = std::env::temp_dir().join(format!(
        "rupirate-pdf-printpdf-{}.pdf",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let written = printpdf(document("<p>Hi</p>")).save(&path).await.unwrap();
    assert_eq!(written, path);
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let _ = std::fs::remove_file(&path);
}

const PNG_1X1_B64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn png_bytes() -> Vec<u8> {
    include_bytes!("fixtures/logo.png").to_vec()
}

fn has_embedded_image(pdf: &[u8]) -> bool {
    let text = String::from_utf8_lossy(pdf);
    text.contains("/Subtype/Image") || text.contains("/Subtype /Image")
}

/// printpdf 0.13 writes Info-dictionary strings as UTF-16BE hex
/// strings (BOM included), so search for that encoding of `needle`.
fn info_dict_contains(pdf: &[u8], needle: &str) -> bool {
    let mut hex = String::from("FEFF");
    for unit in needle.encode_utf16() {
        hex.push_str(&format!("{unit:04X}"));
    }
    String::from_utf8_lossy(pdf)
        .to_ascii_uppercase()
        .contains(&hex)
}

#[tokio::test]
async fn file_source_renders_html_file() {
    let path = std::env::temp_dir().join(format!(
        "rupirate-pdf-printpdf-{}.html",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, document("<h1>From file</h1>")).unwrap();
    let bytes = Pdf::from_file(&path)
        .engine(Engine::PrintPdf)
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let _ = std::fs::remove_file(&path);

    let missing = Pdf::from_file("/nonexistent/rupirate-pdf-missing.html")
        .engine(Engine::PrintPdf)
        .bytes()
        .await;
    assert!(matches!(missing, Err(PdfError::Io(_))));
}

#[tokio::test]
async fn data_uri_image_is_embedded() {
    let html =
        format!("<html><body><img src=\"data:image/png;base64,{PNG_1X1_B64}\"></body></html>");
    let bytes = printpdf(html).bytes().await.unwrap();
    assert!(
        has_embedded_image(&bytes),
        "data-URI PNG embedded in the PDF"
    );
}

#[tokio::test]
async fn registered_image_is_embedded() {
    let bytes = printpdf(document("<img src=\"logo.png\">"))
        .add_image("logo.png", png_bytes())
        .bytes()
        .await
        .unwrap();
    assert!(
        has_embedded_image(&bytes),
        "registered PNG embedded in the PDF"
    );
}

#[tokio::test]
async fn remote_image_is_never_fetched() {
    let bytes = printpdf(document(
        "<img src=\"http://127.0.0.1:9/x.png\"><img src=\"https://example.invalid/x.png\"><p>Hi</p>",
    ))
    .bytes()
    .await
    .unwrap();
    assert!(
        bytes.starts_with(b"%PDF-"),
        "remote images are skipped, not fetched"
    );
    assert!(!has_embedded_image(&bytes), "no remote image embedded");
}

#[tokio::test]
async fn custom_font_is_registered() {
    let ttf = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").unwrap();
    let bytes = printpdf(document(
        "<p style=\"font-family: ProbeFont\">Hello probe</p>",
    ))
    .add_font("ProbeFont", ttf)
    .bytes()
    .await
    .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("ProbeFont") || text.contains("DejaVu"),
        "registered font is used in the PDF"
    );
}

#[tokio::test]
async fn metadata_is_written_to_info_dict() {
    let bytes = printpdf(document("<p>Hi</p>"))
        .metadata(
            PdfMetadata::new()
                .title("Acme Report")
                .author("Acme Author")
                .subject("Acme Subject")
                .keywords(["one", "two"])
                .creator("Acme App")
                .creation_date("D:20261218092311Z"),
        )
        .bytes()
        .await
        .unwrap();
    for needle in [
        "Acme Report",
        "Acme Author",
        "Acme Subject",
        "one,two",
        "Acme App",
    ] {
        assert!(
            info_dict_contains(&bytes, needle),
            "info dict contains {needle}"
        );
    }
}

#[tokio::test]
async fn html_title_becomes_document_title() {
    let bytes = printpdf(document("<p>Hi</p>")).bytes().await.unwrap();
    assert!(info_dict_contains(&bytes, "t"), "title from <title>");
}

#[tokio::test]
async fn pdf_a_marks_icc_and_xmp() {
    let bytes = printpdf(document("<p>Hi</p>"))
        .pdf_a(true)
        .bytes()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("OutputIntent"),
        "PDF/A carries an ICC output intent"
    );
    assert!(text.contains("/Metadata"), "PDF/A carries XMP metadata");
    assert!(
        text.contains("<pdfaid:part>3</pdfaid:part>"),
        "PDF/A-3 identification present"
    );
}

#[tokio::test]
async fn warnings_come_back_with_the_bytes() {
    // A valid data-URI image decodes cleanly (printpdf 0.13), so
    // force a warning with a payload that is not a PNG at all.
    let html = "<html><body><img src=\"data:image/png;base64,aGVsbG8=\"></body></html>";
    let (bytes, warnings) = printpdf(html).bytes_with_warnings().await.unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(!warnings.is_empty(), "image decode is reported");
}

#[tokio::test]
async fn oversized_html_is_rejected() {
    let pdf = printpdf(document("<p>Hi</p>")).max_html_bytes(10);
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidArgument(_))
    ));
    let bytes = printpdf(document("<p>Hi</p>"))
        .max_html_bytes(0)
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "a 0 limit disables the check");
}

#[tokio::test]
async fn hostile_html_entities_do_not_leak_files() {
    let html = "<!DOCTYPE foo [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]><html><body><p>&xxe;</p></body></html>";
    let bytes = printpdf(html).bytes().await.unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "entity HTML still renders");
    assert!(
        !bytes.windows(11).any(|w| w == b"/etc/passwd"),
        "no local file path in the PDF"
    );
}

#[tokio::test]
async fn new_paper_sizes_change_page_dimensions() {
    let bytes = printpdf(document("<p>Hi</p>"))
        .paper(PaperSize::A6)
        .orientation(Orientation::Portrait)
        .bytes()
        .await
        .unwrap();
    let (w, h) = media_box(&bytes);
    assert!((w - 297.64).abs() < 1.0, "A6 width in points, got {w}");
    assert!((h - 419.53).abs() < 1.0, "A6 height in points, got {h}");

    let bytes = printpdf(document("<p>Hi</p>"))
        .paper_size("tabloid")
        .orientation(Orientation::Landscape)
        .bytes()
        .await
        .unwrap();
    let (w, h) = media_box(&bytes);
    assert!((w - 1224.0).abs() < 1.0, "tabloid landscape width, got {w}");
    assert!((h - 792.0).abs() < 1.0, "tabloid landscape height, got {h}");

    // Ledger is Tabloid rotated, not an alias of it.
    let bytes = printpdf(document("<p>Hi</p>"))
        .paper_size("ledger")
        .bytes()
        .await
        .unwrap();
    let (w, h) = media_box(&bytes);
    assert!((w - 1224.0).abs() < 1.0, "ledger width, got {w}");
    assert!((h - 792.0).abs() < 1.0, "ledger height, got {h}");
}

#[tokio::test]
async fn custom_paper_margins_and_page_numbers_render() {
    let bytes = printpdf(document("<p>Invoice</p>"))
        .custom_paper_size(100.0, 150.0, Unit::Millimeter)
        .margins(Margins::new(10.0, 10.0, 10.0, 10.0))
        .header_text("Acme")
        .footer_text("Thank you")
        .page_numbers(true)
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    let (w, h) = media_box(&bytes);
    assert!((w - 100.0 * 72.0 / 25.4).abs() < 2.0, "width {w}");
    assert!((h - 150.0 * 72.0 / 25.4).abs() < 2.0, "height {h}");
}

#[tokio::test]
async fn invalid_custom_paper_and_margins_are_rejected() {
    let pdf = printpdf(document("<p>x</p>")).custom_paper_size(f32::NAN, 100.0, Unit::Millimeter);
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidPaperSize(_))
    ));
    let pdf = printpdf(document("<p>x</p>")).margins(Margins::new(0.0, 500.0, 0.0, 500.0));
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidMargins(_))
    ));
}

#[tokio::test]
async fn deeply_nested_html_is_rejected_not_a_crash() {
    let html = format!("{}x{}", "<div>".repeat(5_000), "</div>".repeat(5_000));
    let result = printpdf(html).bytes().await;
    assert!(matches!(result, Err(PdfError::PrintPdf(_))));
}

#[tokio::test]
async fn unknown_paper_name_is_an_error_not_a_silent_keep() {
    // The former dompdf `set_paper_by_name` kept the current size
    // for unknown names; the unified builder errors instead.
    let pdf = printpdf(document("<p>x</p>")).paper_size("quarto");
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidPaperSize(_))
    ));
}

#[tokio::test]
async fn oversized_html_file_is_refused_while_reading() {
    let path = std::env::temp_dir().join("rupirate-pdf-oversized.html");
    std::fs::write(&path, "x".repeat(20_000_000)).unwrap();
    let result = Pdf::from_file(&path).engine(Engine::PrintPdf).bytes().await;
    let _ = std::fs::remove_file(&path);
    assert!(matches!(result, Err(PdfError::InvalidArgument(_))));
}

#[tokio::test]
async fn base64_output_round_trips() {
    use base64::Engine as _;
    let encoded = printpdf(document("<p>Hi</p>")).base64().await.unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}
