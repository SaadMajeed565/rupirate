//! End-to-end tests against a fake Chrome: a small shell script that
//! honors the same CLI contract the real binary does (`--screenshot`,
//! `--print-to-pdf`, `--dump-dom`, `--version`) and records the arguments
//! it received. This proves the whole run path — guard validation, arg
//! construction, spawning, waiting, output verification — without a real
//! Chrome install, which this VM does not have.

use rupirate_browsershot::{Browsershot, BrowsershotError, ScreenshotType};
use std::path::PathBuf;

/// A 1x1 red PNG (69 bytes), generated once and embedded here.
const STUB_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92, 0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

const STUB_PDF: &str = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";

const STUB_SCRIPT: &str = r#"#!/bin/sh
# Fake Chrome for rupirate-browsershot tests.
echo "$@" >> "$STUB_ARGS_FILE"
if [ -n "$STUB_MARKER" ]; then echo "marker=$STUB_MARKER" >> "$STUB_ARGS_FILE"; fi
if [ -n "$STUB_FAIL" ]; then echo "fake chrome failed" >&2; exit 3; fi
if [ -n "$STUB_VERBOSE" ]; then head -c 200000 /dev/zero | tr '\0' 'y' >&2; echo >&2; fi
for arg in "$@"; do
  case "$arg" in
    --screenshot=*)
      out="${arg#--screenshot=}"
      if [ -z "$STUB_NO_WRITE" ]; then cat "$STUB_PNG_FILE" > "$out"; fi
      ;;
    --print-to-pdf=*)
      out="${arg#--print-to-pdf=}"
      if [ -z "$STUB_NO_WRITE" ]; then cat "$STUB_PDF_FILE" > "$out"; fi
      ;;
    --dump-dom) printf '<html><head><title>t</title></head><body>stub dom</body></html>' ;;
    --version) printf 'FakeChrome 1.2.3\n' ;;
  esac
done
exit 0
"#;

struct Stub {
    dir: PathBuf,
    binary: String,
}

impl Stub {
    fn new(name: &str) -> Self {
        // Unique per call: parallel tests must never write a stub
        // script another test is executing (ETXTBSY), and a fork in
        // a sibling thread can briefly hold the write fd open, so
        // the write itself retries on ExecutableFileBusy.
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "browsershot-stub-{}-{name}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake-chrome.sh");
        for attempt in 0..50 {
            match std::fs::write(&script, STUB_SCRIPT) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < 49 => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("write stub script: {e}"),
            }
        }
        std::fs::write(dir.join("fake.png"), STUB_PNG).unwrap();
        std::fs::write(dir.join("fake.pdf"), STUB_PDF).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();
        }
        Self {
            binary: script.to_string_lossy().into_owned(),
            dir,
        }
    }

    /// A builder pointed at this stub, with the stub's sidecar files wired
    /// through the environment so the script can find them.
    fn shot(&self, url: &str) -> Browsershot {
        Browsershot::url(url)
            .chrome_binary(&self.binary)
            .env(
                "STUB_ARGS_FILE",
                self.dir.join("args.txt").to_string_lossy(),
            )
            .env("STUB_PNG_FILE", self.dir.join("fake.png").to_string_lossy())
            .env("STUB_PDF_FILE", self.dir.join("fake.pdf").to_string_lossy())
    }

    fn args_text(&self) -> String {
        std::fs::read_to_string(self.dir.join("args.txt")).unwrap_or_default()
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn png_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n"
}

#[test]
fn screenshot_writes_png_file() {
    let stub = Stub::new("shot");
    let out = stub.dir.join("shot.png");
    let returned = stub.shot("https://example.com").screenshot(&out).unwrap();
    assert_eq!(returned, out);
    let bytes = std::fs::read(&out).unwrap();
    assert!(png_magic(&bytes), "not a PNG: {bytes:?}");
}

#[test]
fn pdf_writes_pdf_file() {
    let stub = Stub::new("pdf");
    let out = stub.dir.join("doc.pdf");
    stub.shot("https://example.com").pdf(&out).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF"), "not a PDF: {bytes:?}");
}

#[test]
fn body_html_returns_dumped_dom() {
    let stub = Stub::new("dom");
    let dom = stub.shot("https://example.com").body_html().unwrap();
    assert!(dom.contains("stub dom"), "{dom}");
}

#[test]
fn jpeg_screenshot_converts_to_jpeg() {
    let stub = Stub::new("jpeg");
    let out = stub.dir.join("shot.jpg");
    stub.shot("https://example.com")
        .screenshot_type(ScreenshotType::Jpeg)
        .screenshot(&out)
        .unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(&bytes[..3], &[0xFF, 0xD8, 0xFF], "not a JPEG");
}

#[test]
fn base64_screenshot_round_trips() {
    use base64::Engine;
    let stub = Stub::new("b64shot");
    let encoded = stub
        .shot("https://example.com")
        .base64_screenshot()
        .unwrap();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&encoded)
        .unwrap();
    assert!(png_magic(&decoded));
    // No file was left behind in the stub directory.
    assert!(!stub.dir.join("shot.png").exists());
}

#[test]
fn base64_pdf_round_trips() {
    use base64::Engine;
    let stub = Stub::new("b64pdf");
    let encoded = stub.shot("https://example.com").base64_pdf().unwrap();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(&encoded)
        .unwrap();
    assert!(decoded.starts_with(b"%PDF"));
}

#[test]
fn screenshot_bytes_return_png() {
    let stub = Stub::new("bytes");
    let bytes = stub.shot("https://example.com").screenshot_bytes().unwrap();
    assert!(png_magic(&bytes));
}

#[test]
fn save_dispatches_on_extension() {
    let stub = Stub::new("save");
    let pdf_out = stub.dir.join("report.pdf");
    stub.shot("https://example.com").save(&pdf_out).unwrap();
    assert!(std::fs::read(&pdf_out).unwrap().starts_with(b"%PDF"));
    let png_out = stub.dir.join("report.png");
    stub.shot("https://example.com").save(&png_out).unwrap();
    assert!(png_magic(&std::fs::read(&png_out).unwrap()));
    // Uppercase extension dispatches the same way.
    let upper = stub.dir.join("REPORT.PDF");
    stub.shot("https://example.com").save(&upper).unwrap();
    assert!(std::fs::read(&upper).unwrap().starts_with(b"%PDF"));
}

#[test]
fn failing_stub_reports_command_failed() {
    let stub = Stub::new("fail");
    let err = stub
        .shot("https://example.com")
        .env("STUB_FAIL", "1")
        .screenshot(stub.dir.join("x.png"))
        .unwrap_err();
    match err {
        BrowsershotError::CommandFailed { status, stderr } => {
            assert_eq!(status.code(), Some(3));
            assert!(stderr.contains("fake chrome failed"), "{stderr}");
        }
        other => panic!("expected CommandFailed, got {other:?}"),
    }
}

#[test]
fn verbose_stderr_does_not_deadlock() {
    // The stub writes ~200KB to stderr. The old implementation only read
    // the pipes after the child exited, so a child filling the 64KB pipe
    // buffer blocked until the wall-clock timeout killed it. This must
    // complete promptly.
    let stub = Stub::new("verbose");
    let started = std::time::Instant::now();
    stub.shot("https://example.com")
        .env("STUB_VERBOSE", "1")
        .screenshot(stub.dir.join("x.png"))
        .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn chrome_version_reports_stub_version() {
    let stub = Stub::new("version");
    let version = stub.shot("https://example.com").chrome_version().unwrap();
    assert_eq!(version, "FakeChrome 1.2.3");
}

#[test]
fn successful_exit_without_file_is_an_error() {
    let stub = Stub::new("nowrite");
    let err = stub
        .shot("https://example.com")
        .env("STUB_NO_WRITE", "1")
        .screenshot(stub.dir.join("x.png"))
        .unwrap_err();
    assert!(
        matches!(err, BrowsershotError::Io(_)),
        "expected Io for missing output file, got {err:?}"
    );
}

#[test]
fn new_options_and_env_reach_chrome() {
    let stub = Stub::new("opts");
    stub.shot("https://example.com")
        .user_agent("StubAgent/2.0")
        .proxy_server("http://127.0.0.1:8080")
        .user_data_dir("/tmp/stub-profile")
        .no_sandbox()
        .disable_dev_shm_usage()
        .ignore_https_errors()
        .disable_javascript()
        .disable_images()
        .reduced_motion()
        .incognito()
        .delay_ms(1500)
        .block_domains(["ads.example.com"])
        .env("STUB_MARKER", "hello-marker")
        .screenshot(stub.dir.join("x.png"))
        .unwrap();
    let args = stub.args_text();
    for expected in [
        "--user-agent=StubAgent/2.0",
        "--proxy-server=http://127.0.0.1:8080",
        "--user-data-dir=/tmp/stub-profile",
        "--no-sandbox",
        "--disable-dev-shm-usage",
        "--ignore-certificate-errors",
        "--disable-javascript",
        "--blink-settings=imagesEnabled=false",
        "--force-prefers-reduced-motion",
        "--incognito",
        "--virtual-time-budget=1500",
        "MAP ads.example.com ~NOTFOUND",
        "marker=hello-marker",
    ] {
        assert!(args.contains(expected), "missing {expected} in {args}");
    }
}

#[test]
fn bytes_methods_work_under_confinement() {
    // screenshot_bytes/base64 write a temp file; with confinement on, that
    // temp file must live under the confined base or the call fails.
    let stub = Stub::new("confined");
    let base = stub.dir.join("confined");
    std::fs::create_dir_all(&base).unwrap();
    let shot = stub.shot("https://example.com").confine_output_to(&base);
    let bytes = shot.screenshot_bytes().unwrap();
    assert!(png_magic(&bytes));
    let encoded = shot.base64_screenshot().unwrap();
    assert!(!encoded.is_empty());
}

#[test]
fn html_capture_reaches_chrome_as_data_url() {
    let stub = Stub::new("html");
    let shot = Browsershot::html("<h1>Monthly report</h1>")
        .chrome_binary(&stub.binary)
        .env(
            "STUB_ARGS_FILE",
            stub.dir.join("args.txt").to_string_lossy(),
        )
        .env("STUB_PNG_FILE", stub.dir.join("fake.png").to_string_lossy())
        .env("STUB_PDF_FILE", stub.dir.join("fake.pdf").to_string_lossy());
    shot.screenshot(stub.dir.join("x.png")).unwrap();
    let args = stub.args_text();
    assert!(args.contains("data:text/html"), "{args}");
    assert!(args.contains("%3Ch1%3E"), "{args}");
}
