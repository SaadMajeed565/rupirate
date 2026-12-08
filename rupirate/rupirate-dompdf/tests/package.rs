use laravel::Application;
use rupirate_dompdf::{
    DocumentMetadata, Dompdf, DompdfConfig, DompdfServiceProvider, Orientation, PaperSize,
};
use serde::Serialize;

/// Minimal test application: testing env + the dompdf provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(DompdfServiceProvider);
        })
        .create()
}

fn document(body: &str) -> String {
    format!("<!DOCTYPE html><html><head><title>t</title></head><body>{body}</body></html>")
}

/// The first `/MediaBox[0 0 W H]` in the PDF, in points. printpdf writes
/// compact dictionaries (`/MediaBox[0 0 595 842]`) and rounds to points.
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

#[laravel::test(app = create)]
async fn renders_html_to_pdf(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut pdf = pdf.load_html(document("<h1>Hello</h1><p>This is a PDF.</p>"));
    let bytes = pdf.render().unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "PDF magic bytes");
    assert!(bytes.len() > 1_000);
    assert_eq!(page_count(&bytes), 1);
}

#[laravel::test(app = create)]
async fn long_document_renders_multiple_pages(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let body =
        "<p>One more line of the long report, with enough words to fill the page.</p>".repeat(200);
    let mut pdf = pdf.load_html(document(&body));
    let bytes = pdf.render().unwrap();
    assert!(
        page_count(&bytes) >= 2,
        "a 200-paragraph document spans pages, got {}",
        page_count(&bytes)
    );
}

#[laravel::test(app = create)]
async fn paper_sizes_change_page_dimensions(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut pdf = pdf.load_html(document("<p>Hi</p>"));

    pdf.set_paper(PaperSize::A4, Orientation::Portrait);
    let (w, h) = media_box(&pdf.render().unwrap());
    assert!((w - 595.28).abs() < 1.0, "A4 width in points, got {w}");
    assert!((h - 841.89).abs() < 1.0, "A4 height in points, got {h}");

    pdf.set_paper(PaperSize::Letter, Orientation::Portrait);
    let (w, h) = media_box(&pdf.render().unwrap());
    assert!((w - 612.0).abs() < 1.0, "Letter width in points, got {w}");
    assert!((h - 792.0).abs() < 1.0, "Letter height in points, got {h}");
}

#[laravel::test(app = create)]
async fn landscape_swaps_dimensions(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut pdf = pdf.load_html(document("<p>Hi</p>"));
    pdf.set_paper(PaperSize::A4, Orientation::Landscape);
    let (w, h) = media_box(&pdf.render().unwrap());
    assert!((w - 841.89).abs() < 1.0, "landscape width, got {w}");
    assert!((h - 595.28).abs() < 1.0, "landscape height, got {h}");
}

#[derive(Serialize)]
struct InvoiceData {
    name: String,
    total: String,
}

#[laravel::test(app = create)]
async fn renders_view_to_pdf(app: Application) {
    let data = InvoiceData {
        name: "Acme Corp".to_owned(),
        total: "$42.00".to_owned(),
    };
    let html = laravel::view("invoice", &data)
        .render()
        .unwrap()
        .into_string();
    assert!(html.contains("Acme Corp"), "the view renders its data");
    assert!(html.contains("$42.00"));

    let pdf = app.resolve::<Dompdf>().await;
    let mut pdf = pdf.load_view("invoice", &data).unwrap();
    let bytes = pdf.render().unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}

#[laravel::test(app = create)]
async fn download_and_stream_set_headers(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut pdf = pdf.load_html(document("<p>Hi</p>"));

    let download = pdf.download("invoice.pdf").unwrap();
    assert_eq!(
        download
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap(),
        "application/pdf"
    );
    assert_eq!(
        download
            .headers()
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap(),
        "attachment; filename=\"invoice.pdf\""
    );

    let stream = pdf.stream("invoice.pdf").unwrap();
    assert_eq!(
        stream
            .headers()
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap(),
        "inline; filename=\"invoice.pdf\""
    );
}

#[laravel::test(app = create)]
async fn save_writes_pdf_file(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut pdf = pdf.load_html(document("<p>Hi</p>"));
    let path = std::env::temp_dir().join(format!(
        "rupirate-dompdf-{}.pdf",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    pdf.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let _ = std::fs::remove_file(&path);
}

#[laravel::test(app = create)]
async fn config_defaults(app: Application) {
    let config = app.config().section::<DompdfConfig>();
    assert_eq!(config.paper, "a4");
    assert_eq!(config.orientation, "portrait");
    assert!(config.font_embedding);
    assert_eq!(config.max_html_bytes, 10_000_000);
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

#[laravel::test(app = create)]
async fn load_file_renders_html_file(app: Application) {
    let path = std::env::temp_dir().join(format!(
        "rupirate-dompdf-{}.html",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, document("<h1>From file</h1>")).unwrap();
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_file(&path).unwrap();
    let bytes = doc.render().unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let _ = std::fs::remove_file(&path);

    assert!(pdf
        .load_file("/nonexistent/rupirate-dompdf-missing.html")
        .is_err());
}

#[laravel::test(app = create)]
async fn document_load_file_replaces_html(app: Application) {
    let path = std::env::temp_dir().join(format!(
        "rupirate-dompdf-{}.html",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, document("<h1>Replaced</h1>")).unwrap();
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Before</p>"));
    doc.load_file(&path).unwrap();
    assert!(doc.render().unwrap().starts_with(b"%PDF-"));
    let _ = std::fs::remove_file(&path);
}

#[laravel::test(app = create)]
async fn output_is_render_alias(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Hi</p>"));
    let bytes = doc.output().unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.len() > 1_000);
}

#[laravel::test(app = create)]
async fn data_uri_image_is_embedded(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let html =
        format!("<html><body><img src=\"data:image/png;base64,{PNG_1X1_B64}\"></body></html>");
    let mut doc = pdf.load_html(html);
    let bytes = doc.render().unwrap();
    assert!(
        has_embedded_image(&bytes),
        "data-URI PNG embedded in the PDF"
    );
}

#[laravel::test(app = create)]
async fn registered_image_is_embedded(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<img src=\"logo.png\">"));
    doc.add_image("logo.png", png_bytes());
    let bytes = doc.render().unwrap();
    assert!(
        has_embedded_image(&bytes),
        "registered PNG embedded in the PDF"
    );
}

#[laravel::test(app = create)]
async fn remote_image_is_never_fetched(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document(
        "<img src=\"http://127.0.0.1:9/x.png\"><img src=\"https://example.invalid/x.png\"><p>Hi</p>",
    ));
    let bytes = doc.render().unwrap();
    assert!(
        bytes.starts_with(b"%PDF-"),
        "remote images are skipped, not fetched"
    );
    assert!(!has_embedded_image(&bytes), "no remote image embedded");
}

#[laravel::test(app = create)]
async fn custom_font_is_registered(app: Application) {
    let ttf = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").unwrap();
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document(
        "<p style=\"font-family: ProbeFont\">Hello probe</p>",
    ));
    doc.add_font("ProbeFont", ttf);
    let bytes = doc.render().unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("ProbeFont") || text.contains("DejaVu"),
        "registered font is used in the PDF"
    );
}

#[laravel::test(app = create)]
async fn metadata_is_written_to_info_dict(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Hi</p>"));
    doc.set_metadata(
        DocumentMetadata::new()
            .title("Acme Report")
            .author("Acme Author")
            .subject("Acme Subject")
            .keywords(["one", "two"])
            .creator("Acme App"),
    );
    let bytes = doc.render().unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for needle in [
        "Acme Report",
        "Acme Author",
        "Acme Subject",
        "one,two",
        "Acme App",
    ] {
        assert!(text.contains(needle), "info dict contains {needle}");
    }
}

#[laravel::test(app = create)]
async fn html_title_becomes_document_title(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Hi</p>"));
    let bytes = doc.render().unwrap();
    assert!(
        String::from_utf8_lossy(&bytes).contains("/Title(t)"),
        "title from <title>"
    );
}

#[laravel::test(app = create)]
async fn pdf_a_marks_icc_and_xmp(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Hi</p>"));
    doc.set_pdf_a(true);
    let bytes = doc.render().unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("OutputIntent"),
        "PDF/A carries an ICC output intent"
    );
    assert!(text.contains("/Metadata"), "PDF/A carries XMP metadata");
    assert!(text.contains("PDF/A-3"), "PDF/A identifier present");
}

#[laravel::test(app = create)]
async fn warnings_can_be_disabled(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let html =
        format!("<html><body><img src=\"data:image/png;base64,{PNG_1X1_B64}\"></body></html>");
    let mut doc = pdf.load_html(&html);
    doc.render().unwrap();
    assert!(!doc.warnings().is_empty(), "image decode is reported");

    let mut doc = pdf.load_html(html);
    doc.set_warnings(false);
    doc.render().unwrap();
    assert!(doc.warnings().is_empty(), "warnings disabled, none stored");
}

#[laravel::test(app = create)]
async fn oversized_html_is_rejected(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Hi</p>"));
    doc.set_max_html_bytes(10);
    assert!(
        doc.render().is_err(),
        "11+ byte HTML over a 10 byte limit errors"
    );
    doc.set_max_html_bytes(0);
    assert!(doc.render().is_ok(), "a 0 limit disables the check");
}

#[laravel::test(app = create)]
async fn hostile_filename_cannot_break_disposition(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Hi</p>"));
    let download = doc.download("in\"voice\r\n.pdf").unwrap();
    let value = download
        .headers()
        .get("content-disposition")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(value, "attachment; filename=\"invoice.pdf\"");
    assert!(
        !value.contains('\r') && !value.contains('\n'),
        "no CR/LF in the header"
    );
    assert_eq!(
        value.matches('"').count(),
        2,
        "only the wrapping quotes remain"
    );
}

#[laravel::test(app = create)]
async fn hostile_html_entities_do_not_leak_files(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let html = "<!DOCTYPE foo [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]><html><body><p>&xxe;</p></body></html>";
    let mut doc = pdf.load_html(html);
    let bytes = doc.render().unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "entity HTML still renders");
    assert!(
        !bytes.windows(11).any(|w| w == b"/etc/passwd"),
        "no local file path in the PDF"
    );
}

#[laravel::test(app = create)]
async fn new_paper_sizes_change_page_dimensions(app: Application) {
    let pdf = app.resolve::<Dompdf>().await;
    let mut doc = pdf.load_html(document("<p>Hi</p>"));
    doc.set_paper(PaperSize::A6, Orientation::Portrait);
    let (w, h) = media_box(&doc.render().unwrap());
    assert!((w - 297.64).abs() < 1.0, "A6 width in points, got {w}");
    assert!((h - 419.53).abs() < 1.0, "A6 height in points, got {h}");

    doc.set_paper_by_name("tabloid", "landscape");
    let (w, h) = media_box(&doc.render().unwrap());
    assert!((w - 1224.0).abs() < 1.0, "tabloid landscape width, got {w}");
    assert!((h - 792.0).abs() < 1.0, "tabloid landscape height, got {h}");
}
