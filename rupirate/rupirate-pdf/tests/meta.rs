//! Metadata verification against `pdfinfo` (poppler): patch a rendered
//! PDF with `apply_metadata`, then confirm an independent reader sees the
//! fields. Skips gracefully when `pdfinfo` is not installed.

use std::io::Write;
use std::process::{Command, Stdio};

use rupirate_pdf::meta::{apply_metadata, PdfMetadata};
use rupirate_pdf::Pdf;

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

#[tokio::test]
async fn pdfinfo_sees_the_patched_metadata() {
    if !pdfinfo_available() {
        eprintln!("pdfinfo not installed; skipping metadata verification");
        return;
    }
    let rendered = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .bytes()
        .await
        .expect("stub render failed");
    let patched = apply_metadata(
        &rendered,
        &PdfMetadata {
            title: Some("Invoice #42".to_string()),
            author: Some("Acme Corp".to_string()),
            subject: Some("April invoice".to_string()),
            keywords: Some("invoice, acme".to_string()),
            creator: Some("rupirate-pdf".to_string()),
            ..Default::default()
        },
    )
    .expect("metadata patch failed");

    let path = std::env::temp_dir().join("rupirate-pdf-meta-test.pdf");
    std::fs::File::create(&path)
        .unwrap()
        .write_all(&patched)
        .unwrap();
    let info = run_pdfinfo(&path);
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
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn pdfinfo_sees_the_latest_patch_after_two_patches() {
    if !pdfinfo_available() {
        eprintln!("pdfinfo not installed; skipping metadata verification");
        return;
    }
    let rendered = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .bytes()
        .await
        .expect("stub render failed");
    let first = apply_metadata(
        &rendered,
        &PdfMetadata {
            title: Some("First".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let second = apply_metadata(
        &first,
        &PdfMetadata {
            title: Some("Second".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let path = std::env::temp_dir().join("rupirate-pdf-meta-test-2.pdf");
    std::fs::File::create(&path)
        .unwrap()
        .write_all(&second)
        .unwrap();
    let info = run_pdfinfo(&path);
    assert_eq!(
        field(&info, "Title").as_deref(),
        Some("Second"),
        "pdfinfo output:\n{info}"
    );
    assert_eq!(
        field(&info, "Pages").as_deref(),
        Some("1"),
        "pdfinfo output:\n{info}"
    );
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn pdfinfo_reads_non_ascii_metadata() {
    if !pdfinfo_available() {
        eprintln!("pdfinfo not installed; skipping metadata verification");
        return;
    }
    let rendered = Pdf::from_html("<h1>Hi</h1>")
        .chrome_path(stub())
        .bytes()
        .await
        .expect("stub render failed");
    let patched = apply_metadata(
        &rendered,
        &PdfMetadata {
            title: Some("Facture café".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let path = std::env::temp_dir().join("rupirate-pdf-meta-test-3.pdf");
    std::fs::File::create(&path)
        .unwrap()
        .write_all(&patched)
        .unwrap();
    let info = run_pdfinfo(&path);
    assert_eq!(
        field(&info, "Title").as_deref(),
        Some("Facture café"),
        "pdfinfo output:\n{info}"
    );
    let _ = std::fs::remove_file(&path);
}
