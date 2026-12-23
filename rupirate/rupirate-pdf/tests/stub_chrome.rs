#![cfg(feature = "chrome")]

//! End-to-end tests against a fake Chrome (tests/stub-chrome.sh) that
//! honors the CLI contract: `--print-to-pdf=OUT` writes a minimal valid
//! PDF, `--version` prints a version string, and every invocation records
//! its argv next to the output file. No real Chrome is needed, and no real
//! Chrome exists on this VM.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use rupirate_pdf::{Margins, Pdf, PdfError, PdfMetadata};

fn stub() -> String {
    format!("{}/tests/stub-chrome.sh", env!("CARGO_MANIFEST_DIR"))
}

fn sleepy_stub() -> String {
    format!("{}/tests/stub-chrome-sleepy.sh", env!("CARGO_MANIFEST_DIR"))
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temp path for one test's save output.
fn temp_path(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rupirate-pdf-test-{n}-{name}"))
}

/// Percent-decode a data URL body (Browsershot's urlencode keeps only
/// unreserved characters bare and `%XX`-encodes the rest).
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Render through the stub to a known path and return the argv recorded.
///
/// The crate renders to bytes first (the stub sees Browsershot's temp
/// path, not this one), so the render goes through a per-test recorder
/// script that logs argv to a file next to the output. The script is
/// generated per test with its paths baked in, so parallel tests never
/// share state.
async fn render_to(pdf: Pdf, path: &PathBuf) -> Vec<String> {
    let args_path = format!("{}.args", path.display());
    let recorder_path = format!("{}.recorder.sh", path.display());
    std::fs::write(
        &recorder_path,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"{args_path}\"\nexec \"{}\" \"$@\"\n",
            stub()
        ),
    )
    .expect("write recorder script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&recorder_path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod recorder script");
    }
    pdf.chrome_path(&recorder_path)
        .save(path)
        .await
        .expect("stub render failed");
    let args = std::fs::read_to_string(&args_path).expect("stub recorded no args");
    let _ = std::fs::remove_file(&args_path);
    let _ = std::fs::remove_file(&recorder_path);
    args.lines().map(str::to_string).collect()
}

/// The data URL (last argv entry) decoded back to HTML.
fn data_url_html(args: &[String]) -> String {
    let url = args.last().expect("no argv recorded");
    let body = url
        .strip_prefix("data:text/html;charset=utf-8,")
        .expect("last arg is not an HTML data URL");
    percent_decode(body)
}

#[tokio::test]
async fn bytes_renders_html_through_the_stub() {
    let path = temp_path("bytes.pdf");
    let args = render_to(Pdf::from_html("<h1>Invoice #42</h1>"), &path).await;
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "not a PDF: {bytes:?}");
    assert!(args.contains(&"--headless".to_string()));
    assert!(args.contains(&"--disable-gpu".to_string()));
    assert!(
        !args.contains(&"--no-sandbox".to_string()),
        "sandbox must stay on by default"
    );
    assert!(args.contains(&"--disable-dev-shm-usage".to_string()));
    assert!(args.contains(&"--no-pdf-header-footer".to_string()));
    assert!(args.contains(&"--virtual-time-budget=5000".to_string()));
    assert!(args.contains(&"--timeout=30000".to_string()));
    assert!(args.iter().any(|a| a.starts_with("--print-to-pdf=")));
    assert_eq!(args[args.len() - 2], "--");
    assert!(args
        .last()
        .unwrap()
        .starts_with("data:text/html;charset=utf-8,"));
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn print_css_and_header_reach_chrome() {
    let path = temp_path("css.pdf");
    let args = render_to(
        Pdf::from_html("<html><head></head><body><p>Hi</p></body></html>")
            .paper_size("Letter")
            .landscape(true)
            .margins(Margins::all(10.0))
            .header_html("<b>Acme Corp</b>")
            .footer_html("<i>Page</i>"),
        &path,
    )
    .await;
    let html = data_url_html(&args);
    assert!(
        html.contains("@page { size: Letter landscape; margin: 10mm 10mm 10mm 10mm; }"),
        "injected CSS missing: {html}"
    );
    assert!(
        html.contains("position: fixed; top: 0;"),
        "header div missing: {html}"
    );
    assert!(
        html.contains("<b>Acme Corp</b>"),
        "header HTML missing: {html}"
    );
    assert!(
        html.contains("position: fixed; bottom: 0;"),
        "footer div missing: {html}"
    );
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn url_source_passes_the_url_through() {
    let path = temp_path("url.pdf");
    let args = render_to(Pdf::from_url("https://example.com/report"), &path).await;
    assert_eq!(args.last().unwrap(), "https://example.com/report");
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn bytes_returns_the_pdf_without_a_file() {
    let bytes = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}

#[tokio::test]
async fn save_creates_parent_directories() {
    let dir = temp_path("nested");
    let path = dir.join("deep").join("out.pdf");
    Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .save(&path)
        .await
        .unwrap();
    assert!(std::fs::read(&path).unwrap().starts_with(b"%PDF-"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn base64_output_round_trips() {
    use base64::Engine;
    let encoded = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .base64()
        .await
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}

#[tokio::test]
async fn missing_browser_reports_a_clear_error() {
    let pdf = Pdf::from_html("<h1>Hi</h1>").chrome_path("/nonexistent/chromium-xyz");
    let err = pdf.bytes().await.unwrap_err();
    assert!(matches!(err, PdfError::BrowserNotFound(_)));
    assert!(err.to_string().contains("/nonexistent/chromium-xyz"));
}

#[tokio::test]
async fn timeout_kills_a_hung_chrome() {
    let start = std::time::Instant::now();
    let pdf = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(sleepy_stub())
        .timeout_secs(1);
    let err = pdf.bytes().await.unwrap_err();
    assert!(matches!(err, PdfError::Timeout(1)), "got {err:?}");
    assert!(start.elapsed().as_secs() < 4, "hung chrome was not killed");
}

#[tokio::test]
async fn invalid_options_fail_before_spawning() {
    // Even with a missing browser, bad margins fail with
    // InvalidMargins: validation runs before any process starts.
    let pdf = Pdf::from_html("x")
        .margins(Margins::all(-1.0))
        .chrome_path("/nonexistent/chromium-xyz");
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::InvalidMargins(_))
    ));
    // A printpdf-only option on the Chrome engine is an error, not
    // a silent no-op, and also fails before spawning.
    let pdf = Pdf::from_html("x")
        .page_numbers(true)
        .chrome_path("/nonexistent/chromium-xyz");
    assert!(matches!(
        pdf.bytes().await,
        Err(PdfError::UnsupportedForEngine { .. })
    ));
}

#[tokio::test]
async fn metadata_is_patched_into_the_rendered_pdf() {
    let bytes = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .metadata(PdfMetadata {
            title: Some("Invoice #42".to_string()),
            author: Some("Acme Corp".to_string()),
            ..Default::default()
        })
        .bytes()
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Title (Invoice #42)"));
    assert!(text.contains("/Author (Acme Corp)"));
    assert!(text.contains("/Info "));
}

// --- Red team: navigation guards (proven against local code) ---

#[tokio::test]
async fn metadata_service_url_is_blocked() {
    let pdf = Pdf::from_url("http://169.254.169.254/latest/meta-data/").chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::UnsafeTarget(_))));
}

#[tokio::test]
async fn nonstandard_ipv4_spellings_are_blocked() {
    for url in [
        "http://0x7f000001/",
        "http://2130706433/",
        "http://0177.0.0.1/",
        "http://127.1/",
        "http://[::ffff:127.0.0.1]/",
        "http://[::ffff:7f00:1]/",
    ] {
        let pdf = Pdf::from_url(url).chrome_path(stub());
        assert!(
            matches!(pdf.bytes().await, Err(PdfError::UnsafeTarget(_))),
            "{url} was not blocked"
        );
    }
}

#[tokio::test]
async fn file_url_needs_opt_in() {
    let pdf = Pdf::from_url("file:///etc/passwd").chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::UnsafeTarget(_))));
    let bytes = Pdf::from_url("file:///etc/passwd")
        .allow_file_urls(true)
        .chrome_path(stub())
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}

#[tokio::test]
async fn embedded_private_url_in_html_is_blocked() {
    let pdf = Pdf::from_html("<img src=\"http://169.254.169.254/x\">").chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::UnsafeTarget(_))));
}

#[tokio::test]
async fn entity_encoded_file_url_in_html_is_blocked() {
    let pdf = Pdf::from_html("&#102;ile:///etc/passwd").chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::UnsafeTarget(_))));
}

#[tokio::test]
async fn private_network_opt_in_renders() {
    let bytes = Pdf::from_url("http://127.0.0.1:9/blog")
        .allow_private_network(true)
        .chrome_path(stub())
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}

#[tokio::test]
async fn leading_dash_url_is_rejected_as_unsafe() {
    let pdf = Pdf::from_url("--evil-flag").chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::UnsafeTarget(_))));
}

#[cfg(feature = "laravel")]
#[tokio::test]
async fn view_outside_the_application_fails_cleanly() {
    // No #[laravel::test] here, so no application context exists. The
    // framework's view() helper panics there; this crate must return a
    // clean error instead.
    let pdf = Pdf::from_view("pdf.invoice", serde_json::json!({"number": 42})).chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::ViewRender(_))));
}

#[cfg(feature = "laravel")]
#[tokio::test]
async fn header_view_outside_the_application_fails_cleanly() {
    let pdf = Pdf::from_html("<h1>Hi</h1>")
        .header_view("pdf.header", serde_json::json!({}))
        .chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::ViewRender(_))));
}

#[tokio::test]
async fn empty_chrome_path_auto_resolves_and_fails_clearly() {
    // Empty means auto-resolve; this VM has no Chrome on PATH, so the
    // resolved name is the platform default and the error names it.
    let pdf = Pdf::from_html("<h1>Hi</h1>").chrome_path("");
    let err = pdf.bytes().await.unwrap_err();
    assert!(matches!(err, PdfError::BrowserNotFound(_)));
    assert!(err.to_string().contains("google-chrome"));
}

#[tokio::test]
async fn literal_file_in_prose_is_rejected_without_opt_in() {
    // Browsershot's HTML scan is intentionally strict: any literal
    // `file:` is rejected, including in prose, unless allow_file_urls.
    let pdf = Pdf::from_html("<p>See the file: menu for options.</p>").chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::UnsafeTarget(_))));
    let bytes = Pdf::from_html("<p>See the file: menu for options.</p>")
        .allow_file_urls(true)
        .chrome_path(stub())
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
}

#[tokio::test]
async fn download_name_with_separator_fails_before_spawning() {
    let pdf = Pdf::from_html("<h1>Hi</h1>")
        .name("../escape.pdf")
        .chrome_path("/nonexistent/chromium-xyz");
    assert!(matches!(pdf.bytes().await, Err(PdfError::InvalidName(_))));
}

#[tokio::test]
async fn concurrent_renders_do_not_share_temp_files() {
    let one = Pdf::from_html("<h1>One</h1>").chrome_path(stub());
    let two = Pdf::from_html("<h1>Two</h1>").chrome_path(stub());
    let (first, second) = tokio::join!(one.bytes(), two.bytes());
    let first = first.unwrap();
    let second = second.unwrap();
    assert!(first.starts_with(b"%PDF-"));
    assert!(second.starts_with(b"%PDF-"));
}

#[tokio::test]
async fn html_title_becomes_document_title_on_chrome() {
    let bytes = Pdf::from_html(
        "<html><head><title>Invoice 42</title></head><body><h1>Hi</h1></body></html>",
    )
    .chrome_path(stub())
    .bytes()
    .await
    .unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("/Title (Invoice 42)"),
        "title fallback: {text}"
    );
}

#[tokio::test]
async fn file_source_renders_through_the_stub() {
    let path = temp_path("source.html");
    std::fs::write(&path, "<h1>From file</h1>").unwrap();
    let bytes = Pdf::from_file(&path)
        .chrome_path(stub())
        .bytes()
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let _ = std::fs::remove_file(&path);
    // A missing file is a clean io error.
    let pdf = Pdf::from_file("/nonexistent/rupirate-pdf-missing.html").chrome_path(stub());
    assert!(matches!(pdf.bytes().await, Err(PdfError::Io(_))));
}
