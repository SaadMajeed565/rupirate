#![cfg(feature = "chrome")]

//! Metadata verification against `pdfinfo` (poppler): render through
//! the stub Chrome with metadata set on the builder, then confirm an
//! independent reader sees the fields the patcher wrote. Skips
//! gracefully when `pdfinfo` is not installed. (Patching twice is
//! covered by the unit tests; the patcher itself is private now.)

use std::io::Write;
use std::process::{Command, Stdio};

use rupirate_pdf::{Pdf, PdfMetadata};

fn stub() -> String {
    format!("{}/tests/stub-chrome.sh", env!("CARGO_MANIFEST_DIR"))
}

fn pdfinfo_available() -> bool {
    Command::new("pdfinfo")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

fn run_pdfinfo(path: &std::path::Path) -> String {
    let output = Command::new("pdfinfo")
        .arg(path)
        .output()
        .expect("pdfinfo failed to run");
    assert!(output.status.success(), "pdfinfo failed: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The value of a `Key: value` line in pdfinfo output, with spacing
/// normalized away.
fn field(info: &str, key: &str) -> Option<String> {
    info.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim() == key {
            Some(value.trim().to_string())
        } else {
            None
        }
    })
}

fn pdfinfo_of(bytes: &[u8], name: &str) -> String {
    let path = std::env::temp_dir().join(name);
    std::fs::File::create(&path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
    let info = run_pdfinfo(&path);
    let _ = std::fs::remove_file(&path);
    info
}

#[tokio::test]
async fn pdfinfo_sees_the_patched_metadata() {
    if !pdfinfo_available() {
        eprintln!("pdfinfo not installed; skipping metadata verification");
        return;
    }
    let rendered = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .metadata(
            PdfMetadata::new()
                .title("Invoice #42")
                .author("Acme Corp")
                .subject("April invoice")
                .keywords(["invoice", "acme"])
                .creator("rupirate-pdf"),
        )
        .bytes()
        .await
        .expect("stub render failed");
    let info = pdfinfo_of(&rendered, "rupirate-pdf-meta-test.pdf");
    assert_eq!(
        field(&info, "Title").as_deref(),
        Some("Invoice #42"),
        "pdfinfo output:\n{info}"
    );
    assert_eq!(
        field(&info, "Author").as_deref(),
        Some("Acme Corp"),
        "pdfinfo output:\n{info}"
    );
    assert_eq!(
        field(&info, "Subject").as_deref(),
        Some("April invoice"),
        "pdfinfo output:\n{info}"
    );
    assert_eq!(
        field(&info, "Keywords").as_deref(),
        Some("invoice, acme"),
        "pdfinfo output:\n{info}"
    );
    assert_eq!(
        field(&info, "Creator").as_deref(),
        Some("rupirate-pdf"),
        "pdfinfo output:\n{info}"
    );
    assert_eq!(
        field(&info, "Pages").as_deref(),
        Some("1"),
        "pdfinfo output:\n{info}"
    );
}

#[tokio::test]
async fn pdfinfo_sees_the_html_title_fallback() {
    if !pdfinfo_available() {
        eprintln!("pdfinfo not installed; skipping metadata verification");
        return;
    }
    let rendered =
        Pdf::from_html("<html><head><title>Fallback Title</title></head><body>Hi</body></html>")
            .chrome_path(stub())
            .bytes()
            .await
            .expect("stub render failed");
    let info = pdfinfo_of(&rendered, "rupirate-pdf-meta-test-2.pdf");
    assert_eq!(
        field(&info, "Title").as_deref(),
        Some("Fallback Title"),
        "pdfinfo output:\n{info}"
    );
}

#[tokio::test]
async fn pdfinfo_reads_non_ascii_metadata() {
    if !pdfinfo_available() {
        eprintln!("pdfinfo not installed; skipping metadata verification");
        return;
    }
    let rendered = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .metadata(PdfMetadata::new().title("Facture café"))
        .bytes()
        .await
        .expect("stub render failed");
    let info = pdfinfo_of(&rendered, "rupirate-pdf-meta-test-3.pdf");
    assert_eq!(
        field(&info, "Title").as_deref(),
        Some("Facture café"),
        "pdfinfo output:\n{info}"
    );
}
