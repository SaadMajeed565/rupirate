use laravel::http::IntoResponse;
use laravel::testing::MakesConsoleRequests;
use laravel::Application;
use rupirate_pdf::{Pdf, PdfConfig, PdfRenderer, PdfServiceProvider};
use serde_json::json;

/// Minimal test application: testing env + the pdf provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(PdfServiceProvider);
        })
        .create()
}

fn stub() -> String {
    format!("{}/tests/stub-chrome.sh", env!("CARGO_MANIFEST_DIR"))
}

#[laravel::test(app = create)]
async fn pdf_renderer_is_registered(app: Application) {
    let renderer = app.resolve::<PdfRenderer>().await;
    // No Chrome is configured: the path auto-resolves to a non-empty name.
    assert!(!renderer.chrome_path().is_empty());
    assert_eq!(renderer.paper_size(), "A4");
}

#[laravel::test(app = create)]
async fn config_defaults_come_from_the_section(app: Application) {
    let config = app.config().section::<PdfConfig>();
    assert_eq!(config.chrome_path, "");
    assert_eq!(config.paper_size, "A4");
    assert!(!config.landscape);
    assert_eq!(config.timeout_secs, 30);
    assert_eq!(config.virtual_time_budget_ms, 5000);
    assert!(config.no_sandbox);
}

#[laravel::test(app = create)]
async fn pdf_builder_keeps_renderer_defaults(app: Application) {
    let renderer = app.resolve::<PdfRenderer>().await;
    let pdf = renderer.html("<h1>Hi</h1>").paper_size("A4");
    assert!(pdf.unsupported_options().is_empty());
}

#[laravel::test(app = create)]
async fn make_command_fails_clearly_without_a_browser(app: Application) {
    // This environment has no usable headless browser (the only Chrome
    // present is a policy-locked managed build), so the command must fail
    // with a clear message rather than hanging or panicking.
    app.command("pdf:make https://example.com --output /tmp/rupirate-pdf-test.pdf")
        .await
        .assert_failed()
        .assert_error_output_contains("browser");
}

#[laravel::test(app = create)]
async fn view_source_renders_the_view(app: Application) {
    let _ = app;
    let bytes = Pdf::from_view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
        .chrome_path(stub())
        .bytes()
        .await
        .expect("view render failed");
    assert!(bytes.starts_with(b"%PDF-"));
}

#[laravel::test(app = create)]
async fn view_html_reaches_chrome(app: Application) {
    let _ = app;
    // The recorder script logs the argv Chrome received to a file named
    // by STUB_CHROME_ARGS_FILE, so the test can decode the data URL.
    let args_path = std::env::temp_dir().join("rupirate-pdf-view-test.args");
    let _ = std::fs::remove_file(&args_path);
    std::env::set_var("STUB_CHROME_ARGS_FILE", &args_path);
    let recorder = format!(
        "{}/tests/stub-chrome-recorder.sh",
        env!("CARGO_MANIFEST_DIR")
    );
    let rendered = Pdf::from_view("pdf.invoice", json!({"number": 42, "customer": "Acme"}))
        .chrome_path(recorder)
        .header_view("pdf.header", json!({}))
        .bytes()
        .await;
    std::env::remove_var("STUB_CHROME_ARGS_FILE");
    let bytes = rendered.expect("view render failed");
    assert!(bytes.starts_with(b"%PDF-"));
    let args = std::fs::read_to_string(&args_path).expect("recorder wrote no args");
    let url = args.lines().last().unwrap();
    let body = url
        .strip_prefix("data:text/html;charset=utf-8,")
        .expect("last arg is not an HTML data URL");
    let mut html = String::new();
    let raw = body.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(byte) = u8::from_str_radix(&body[i + 1..i + 3], 16) {
                html.push(byte as char);
                i += 3;
                continue;
            }
        }
        html.push(raw[i] as char);
        i += 1;
    }
    assert!(html.contains("Invoice 42"), "view data missing: {html}");
    assert!(html.contains("Acme"), "view data missing: {html}");
    assert!(html.contains("Acme Corp"), "header view missing: {html}");
    let _ = std::fs::remove_file(&args_path);
}

#[laravel::test(app = create)]
async fn download_and_inline_responses_carry_the_pdf(app: Application) {
    let _ = app;
    let download = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .name("invoice-42.pdf")
        .download()
        .await
        .expect("download render failed");
    let response = download.into_response();
    let headers = response.headers();
    assert_eq!(headers.get("content-type").unwrap(), "application/pdf");
    assert!(
        headers
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("attachment"),
        "download must be an attachment"
    );
    assert!(
        headers
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("invoice-42.pdf"),
        "download name missing"
    );

    let inline = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .name("invoice-42.pdf")
        .inline()
        .await
        .expect("inline render failed");
    let headers = inline.headers();
    assert_eq!(headers.get("content-type").unwrap(), "application/pdf");
    assert!(
        headers
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("inline;"),
        "inline response must use an inline disposition"
    );
}

#[laravel::test(app = create)]
async fn disk_save_writes_through_storage(app: Application) {
    let _ = app;
    let path = "rupirate-pdf-test/invoice-42.pdf";
    Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .disk("local")
        .save(path)
        .await
        .expect("disk save failed");
    let disk = laravel::storage::disk("local").expect("local disk missing");
    assert!(disk.exists(path).await.expect("exists check failed"));
    let bytes = disk.get(path).await.expect("readback failed");
    assert!(bytes.starts_with(b"%PDF-"));
    disk.delete(path).await.expect("cleanup failed");
    assert!(!disk.exists(path).await.expect("exists check failed"));
}
