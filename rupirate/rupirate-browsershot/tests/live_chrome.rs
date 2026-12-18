//! Live Chrome proof: screenshot, PDF, and DOM dump against a real
//! headless Chrome binary, instead of the stub in `stub_chrome.rs`.
//!
//! Gated: set `BROWSERSHOT_TEST_CHROME_BINARY` to a real Chrome or
//! Chromium executable to run it. Without the variable the test
//! returns immediately, so the normal suite needs no Chrome.

use rupirate_browsershot::Browsershot;

#[test]
fn live_chrome_screenshot_pdf_and_dom() {
    let Ok(binary) = std::env::var("BROWSERSHOT_TEST_CHROME_BINARY") else {
        eprintln!("BROWSERSHOT_TEST_CHROME_BINARY unset: skipping live Chrome proof");
        return;
    };
    if binary.is_empty() {
        eprintln!("BROWSERSHOT_TEST_CHROME_BINARY empty: skipping live Chrome proof");
        return;
    }
    let dir = std::env::temp_dir().join(format!("browsershot-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let profile = dir.join("profile");
    std::fs::create_dir_all(&profile).unwrap();

    let shot = Browsershot::html("<h1>hello live chrome</h1>")
        .chrome_binary(binary)
        .no_sandbox()
        .disable_dev_shm_usage()
        .user_data_dir(&profile)
        .window_size(800, 600);

    let version = shot.chrome_version().unwrap();
    assert!(!version.is_empty(), "chrome --version returns a string");

    let png_path = shot.screenshot(dir.join("shot.png")).unwrap();
    let png = std::fs::read(&png_path).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "screenshot is a PNG");

    let pdf_path = shot.pdf(dir.join("page.pdf")).unwrap();
    let pdf = std::fs::read(&pdf_path).unwrap();
    assert_eq!(&pdf[..5], b"%PDF-", "pdf output is a PDF");

    let dom = shot.body_html().unwrap();
    assert!(dom.contains("hello live chrome"), "DOM dump has the page");

    let _ = std::fs::remove_dir_all(&dir);
}
