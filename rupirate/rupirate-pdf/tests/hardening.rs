//! Hostile-option tests: validation must fail before any engine
//! starts, so these need no browser. They run in every feature
//! combination; engine-specific cases are gated to their engine.

use rupirate_pdf::{Margins, Pdf, PdfConfig, PdfError, PdfRenderer, Unit};

#[tokio::test]
async fn paper_size_names_are_case_insensitive() {
    assert!(Pdf::is_valid_paper_size("a4"));
    assert!(Pdf::is_valid_paper_size("B5"));
    assert!(Pdf::is_valid_paper_size("us-letter"));
    assert!(!Pdf::is_valid_paper_size("quarto"));
}

#[tokio::test]
async fn oversized_html_is_rejected_before_rendering() {
    let pdf = Pdf::from_html("x".repeat(100)).max_html_bytes(10);
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidArgument(_))
    ));
}

#[tokio::test]
async fn absurd_dimensions_and_margins_are_rejected() {
    let pdf = Pdf::from_html("<p>x</p>").custom_paper_size(1.0e9, 100.0, Unit::Millimeter);
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidPaperSize(_))
    ));
    let pdf = Pdf::from_html("<p>x</p>").custom_paper_size(f32::NAN, 100.0, Unit::Millimeter);
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidPaperSize(_))
    ));
    let pdf = Pdf::from_html("<p>x</p>").paper_size("quarto");
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidPaperSize(_))
    ));
    let pdf = Pdf::from_html("<p>x</p>").margins(Margins::all(500.0));
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidMargins(_))
    ));
    let pdf = Pdf::from_html("<p>x</p>").timeout_secs(0);
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidArgument(_))
    ));
    let pdf = Pdf::from_html("<p>x</p>").name("..");
    assert!(matches!(pdf.bytes().await, Err(PdfError::InvalidName(_))));
    let pdf = Pdf::from_html("<p>x</p>").name("in\"voice\r\n.pdf");
    assert!(matches!(pdf.bytes().await, Err(PdfError::InvalidName(_))));
}

#[test]
fn debug_output_redacts_source_and_proxy() {
    let pdf = Pdf::from_html("<p>secret invoice</p>")
        .proxy_server("http://user:password@proxy.example:8080");
    let debug = format!("{pdf:?}");
    assert!(!debug.contains("secret invoice"), "{debug}");
    assert!(!debug.contains("password"), "{debug}");
}

#[tokio::test]
async fn unknown_config_engine_is_a_render_time_error() {
    let config = PdfConfig {
        engine: "wkhtmltopdf".to_string(),
        ..PdfConfig::default()
    };
    let pdf = PdfRenderer::new(&config).html("<p>x</p>");
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::EngineNotCompiled(_))
    ));
}

#[cfg(not(any(feature = "chrome", feature = "printpdf")))]
#[tokio::test]
async fn plain_install_has_no_engine() {
    // The framework-free core compiles and validates, but rendering
    // needs an engine feature.
    let pdf = Pdf::from_html("<p>x</p>");
    assert!(matches!(pdf.bytes().await, Err(PdfError::NoEngine)));
}

#[cfg(feature = "printpdf")]
#[tokio::test]
async fn chrome_options_are_errors_on_printpdf() {
    use rupirate_pdf::Engine;
    for pdf in [
        Pdf::from_url("https://example.com").engine(Engine::PrintPdf),
        Pdf::from_html("x")
            .header_html("<b>head</b>")
            .engine(Engine::PrintPdf),
        Pdf::from_html("x")
            .chrome_path("/usr/bin/chromium")
            .engine(Engine::PrintPdf),
        Pdf::from_html("x")
            .allow_private_network(true)
            .engine(Engine::PrintPdf),
        Pdf::from_html("x")
            .block_domain("example.com")
            .engine(Engine::PrintPdf),
    ] {
        assert!(
            matches!(
                pdf.bytes().await,
                Err(PdfError::UnsupportedForEngine {
                    engine: "printpdf",
                    ..
                })
            ),
            "expected unsupported-for-printpdf error"
        );
    }
}

#[cfg(feature = "chrome")]
#[tokio::test]
async fn printpdf_options_are_errors_on_chrome() {
    use rupirate_pdf::Engine;
    for pdf in [
        Pdf::from_html("x")
            .header_text("head")
            .engine(Engine::Chrome),
        Pdf::from_html("x")
            .page_numbers(true)
            .engine(Engine::Chrome),
        Pdf::from_html("x").pdf_a(true).engine(Engine::Chrome),
        Pdf::from_html("x")
            .add_font("Invoice", vec![1])
            .engine(Engine::Chrome),
        Pdf::from_url("https://example.com")
            .paper_size("Letter")
            .engine(Engine::Chrome),
    ] {
        assert!(
            matches!(
                pdf.bytes().await,
                Err(PdfError::UnsupportedForEngine {
                    engine: "chrome",
                    ..
                })
            ),
            "expected unsupported-for-chrome error"
        );
    }
}
