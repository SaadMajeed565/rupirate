//! Group E security-audit PoCs (2026-12-23): each test failed
//! before its fix and stays as the regression test.

#![allow(deprecated)] // add_media is the surface under attack

use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use image::ImageFormat;
use laravel::Application;
use rupirate_medialibrary::{MediaLibrary, MediaLibraryServiceProvider};

static COUNTER: AtomicU64 = AtomicU64::new(7000);

fn create() -> Application {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root =
        std::env::temp_dir().join(format!("rupirate-media-audit-{}-{n}", std::process::id()));
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("MEDIA_DISK_ROOT", root.to_string_lossy())
        .refresh_database()
        .with_providers(|providers| {
            providers.add(MediaLibraryServiceProvider);
        })
        .create()
}

fn png_bytes() -> Vec<u8> {
    let img = image::RgbImage::new(4, 4);
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[laravel::test(app = create)]
async fn executable_and_active_extensions_cannot_hide_behind_image_mime(app: Application) {
    // PNG bytes claimed as image/png but stored under a server-
    // executable or active-content name: a static server serving
    // the disk root by extension would execute/serve it as such,
    // whatever the stored MIME row says.
    let library = app.resolve::<MediaLibrary>().await;
    for evil in [
        "shell.php",
        "shell.php5",
        "shell.phtml",
        "shell.asp",
        "shell.aspx",
        "shell.jsp",
        "shell.php.xxx",
        "shell.php.",
        "shell.php::$DATA",
        ".htaccess",
        "page.html",
        "page.htm",
        "page.xhtml",
        "icon.svg",
        "script.js",
    ] {
        let result = library
            .add_media(
                "post",
                1,
                "images",
                "x",
                evil,
                &png_bytes(),
                Some("image/png"),
            )
            .await;
        assert!(
            result.is_err(),
            "{evil} was stored under its dangerous name: {:?}",
            result.map(|m| m.file_name)
        );
    }
    // Real active content under its own name still stores: an HTML
    // file detected as HTML, an SVG detected as SVG.
    let html = library
        .add_media(
            "post",
            1,
            "docs",
            "page",
            "page.html",
            b"<html><body>hi</body></html>",
            Some("text/html"),
        )
        .await;
    assert!(html.is_ok(), "real HTML rejected: {html:?}");
    let svg = library
        .add_media(
            "post",
            1,
            "docs",
            "icon",
            "icon.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="1" height="1"/></svg>"#,
            Some("image/svg+xml"),
        )
        .await;
    assert!(svg.is_ok(), "real SVG rejected: {svg:?}");
}

#[laravel::test(app = create)]
async fn utf16_active_content_cannot_hide_behind_image_mime(app: Application) {
    // UTF-16 HTML/SVG contains NULs, so the ASCII sniff missed it
    // and the image claim was kept; browsers sniff UTF-16 markup
    // back to active content when serving.
    let library = app.resolve::<MediaLibrary>().await;
    for (name, text) in [
        ("a.png", "<html><script>alert(1)</script></html>"),
        (
            "b.png",
            r#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#,
        ),
    ] {
        for bom_le in [true, false] {
            let mut bytes = if bom_le {
                vec![0xFF, 0xFE]
            } else {
                vec![0xFE, 0xFF]
            };
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&if bom_le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            let result = library
                .add_media("post", 1, "images", "x", name, &bytes, Some("image/png"))
                .await;
            assert!(
                result.is_err(),
                "UTF-16 active content ({name}, le={bom_le}) stored as image: {:?}",
                result.map(|m| m.mime_type)
            );
        }
    }
}
