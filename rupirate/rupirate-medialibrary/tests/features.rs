//! Feature tests for the parity build: conversion chains, queued
//! conversions, responsive images, PDF/video previews, per-collection
//! disks, collection rules, custom properties, UUID, ordering,
//! add-from variants, events, clear-by-collection, generators,
//! per-model conversions, the optimizer hook, and the five new-issue
//! fixes.
#![allow(deprecated)] // the deprecated flat shims stay covered by these tests

use std::io::Cursor;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use image::ImageFormat;
use laravel::db;
use laravel::event;
use laravel::queue;
use laravel::Application;
use rupirate_medialibrary::{
    Collection, Conversion, FileNameGenerator, GenerateMediaConversions, Media, MediaAdded,
    MediaConversionsRegenerated, MediaDeleted, MediaLibrary, MediaLibraryConfig,
    MediaLibraryServiceProvider, PathGenerator, UrlGenerator,
};

static COUNTER: AtomicU64 = AtomicU64::new(2000);

fn create_app() -> Application {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!("rupirate-media-ft-{}-{n}", std::process::id()));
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

fn create() -> Application {
    create_app()
}

fn config_for(root: &std::path::Path) -> MediaLibraryConfig {
    MediaLibraryConfig {
        disk_root: root.to_string_lossy().into_owned(),
        url_prefix: "/storage/media".to_string(),
        disk: "local".to_string(),
        max_file_bytes: 20_971_520,
        list_limit: 1000,
    }
}

fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbImage::new(width, height);
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn jpeg_bytes(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbImage::new(width, height);
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A minimal one-page PDF (a black 100x100 square), built with a
/// correct xref table so `pdftoppm` can render it.
fn minimal_pdf() -> Vec<u8> {
    let mut pdf = Vec::new();
    let mut offsets: Vec<usize> = Vec::new();
    let obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, n: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };
    pdf.extend_from_slice(b"%PDF-1.4\n");
    obj(
        &mut pdf,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );
    obj(
        &mut pdf,
        &mut offsets,
        2,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    );
    obj(
        &mut pdf,
        &mut offsets,
        3,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> /Contents 4 0 R >>",
    );
    // Stream content is exactly 25 bytes: "0 0 0 rg 0 0 100 100 re f".
    obj(
        &mut pdf,
        &mut offsets,
        4,
        b"<< /Length 25 >>\nstream\n0 0 0 rg 0 0 100 100 re f\nendstream",
    );
    let xref_pos = pdf.len();
    pdf.extend_from_slice(b"xref\n0 5\n");
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n").as_bytes(),
    );
    pdf
}

fn binary_available(name: &str) -> bool {
    std::process::Command::new(name)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Serve `bytes` once on 127.0.0.1 (ephemeral port) and return the
/// port. The server thread exits after one request.
fn serve_once(bytes: Vec<u8>, content_type: &str) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let content_type = content_type.to_string();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(&bytes);
        }
    });
    port
}

// ---- Gap 1: conversion chains ------------------------------------------

#[laravel::test(app = create)]
async fn jpeg_conversion_keeps_jpeg_format_and_extension(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            1,
            "images",
            "photo",
            "photo.jpg",
            &jpeg_bytes(400, 200),
            Some("image/jpeg"),
        )
        .await
        .unwrap();
    // The thumbnail is JPEG bytes named .jpg — not PNG bytes named .jpg.
    let thumb = library.read(&media, Some("thumb")).unwrap();
    assert_eq!(&thumb[..2], &[0xFF, 0xD8]);
    assert!(library
        .url(&media, Some("thumb"))
        .contains("thumb-photo.jpg"));
    assert!(library
        .root()
        .join(media.id.to_string())
        .join("conversions")
        .join("thumb-photo.jpg")
        .exists());
    // A PNG original still gets PNG conversions.
    let png = library
        .add_media(
            "post",
            1,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    let thumb = library.read(&png, Some("thumb")).unwrap();
    assert_eq!(&thumb[..8], b"\x89PNG\r\n\x1a\n");
    assert!(library.url(&png, Some("thumb")).contains("thumb-photo.png"));
}

#[laravel::test(app = create)]
async fn explicit_format_overrides_the_original(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_conversions(vec![
        Conversion::new("thumb", 100, 100).format(ImageFormat::WebP),
        Conversion::new("small", 50, 50)
            .format(ImageFormat::Jpeg)
            .quality(10),
    ]);
    let media = library
        .add_media(
            "post",
            2,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    let thumb = library.read(&media, Some("thumb")).unwrap();
    assert_eq!(
        rupirate_medialibrary::media::detect_mime(&thumb).as_deref(),
        Some("image/webp")
    );
    assert!(library
        .url(&media, Some("thumb"))
        .contains("thumb-photo.webp"));
    let small = library.read(&media, Some("small")).unwrap();
    assert_eq!(&small[..2], &[0xFF, 0xD8]);
    assert!(library
        .url(&media, Some("small"))
        .contains("small-photo.jpg"));
}

#[laravel::test(app = create)]
async fn crop_and_exact_conversions_have_exact_dimensions(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_conversions(vec![
        Conversion::new("square", 100, 100).crop(),
        Conversion::new("wide", 100, 100).exact(),
    ]);
    let media = library
        .add_media(
            "post",
            3,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    for name in ["square", "wide"] {
        let bytes = library.read(&media, Some(name)).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (100, 100), "{name}");
    }
    // Fit (the default) preserves aspect ratio.
    let base = app.resolve::<MediaLibrary>().await;
    let media = base
        .add_media(
            "post",
            3,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    let thumb = base.read(&media, Some("thumb")).unwrap();
    let img = image::load_from_memory(&thumb).unwrap();
    assert_eq!((img.width(), img.height()), (150, 75));
}

#[laravel::test(app = create)]
async fn grayscale_conversion_is_grayscale(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg)
        .with_conversions(vec![Conversion::new("thumb", 10, 10).grayscale()]);
    let mut rgb = image::RgbImage::new(10, 10);
    for pixel in rgb.pixels_mut() {
        *pixel = image::Rgb([200, 30, 30]);
    }
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(rgb)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    let media = library
        .add_media(
            "post",
            4,
            "images",
            "red",
            "red.png",
            &out.into_inner(),
            Some("image/png"),
        )
        .await
        .unwrap();
    let thumb = library.read(&media, Some("thumb")).unwrap();
    let decoded = image::load_from_memory(&thumb).unwrap().to_rgb8();
    let pixel = decoded.get_pixel(0, 0);
    assert_eq!(pixel.0[0], pixel.0[1]);
    assert_eq!(pixel.0[1], pixel.0[2]);
}

// ---- Gap 2: queued conversions -----------------------------------------

#[laravel::test(app = create)]
async fn queued_conversion_is_dispatched_not_generated_sync(app: Application) {
    let queue = queue::fake();
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_conversions(vec![
        Conversion::new("thumb", 150, 150),
        Conversion::new("big", 800, 800).queued(),
    ]);
    let media = library
        .add_media(
            "post",
            5,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    // The synchronous conversion exists; the queued one does not (yet).
    assert!(library.read(&media, Some("thumb")).is_ok());
    assert!(library.read(&media, Some("big")).is_err());
    assert_eq!(media.conversions.as_deref().unwrap_or_default(), ["thumb"]);
    queue.assert_pushed_where::<GenerateMediaConversions>(|pushed| {
        pushed.job().media_id == media.id
            && pushed.job().conversions.iter().any(|c| c.name == "big")
    });
}

#[laravel::test(app = create)]
async fn queued_job_regenerates_the_conversion(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_conversions(vec![
        Conversion::new("thumb", 150, 150),
        Conversion::new("big", 800, 800).queued(),
    ]);
    let media = library
        .add_media(
            "post",
            6,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    // Running the job (again — a sync queue driver may already have
    // run it during the attach) generates the conversion.
    queue::dispatch_sync(GenerateMediaConversions {
        media_id: media.id,
        conversions: vec![rupirate_medialibrary::QueuedConversion::from(
            &Conversion::new("big", 800, 800).queued(),
        )],
    })
    .await
    .unwrap();
    assert!(library.read(&media, Some("big")).is_ok());
    let updated = library.find(media.id).await.unwrap().unwrap();
    assert!(updated
        .conversions
        .as_deref()
        .unwrap_or_default()
        .contains(&"big".to_string()));
}

// ---- Gap 3: responsive images ------------------------------------------

#[laravel::test(app = create)]
async fn responsive_variants_and_srcset(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_responsive_widths(vec![100, 200, 400, 800]);
    let media = library
        .add_media(
            "post",
            7,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    // 400 and 800 are at/above the original width: no upscaling.
    assert_eq!(media.responsive_widths(), vec![100, 200]);
    assert_eq!(
        media.responsive_file(100),
        Some("responsive-100w-photo.png")
    );
    let srcset = library.responsive_srcset(&media).unwrap();
    assert!(srcset.contains("100w"), "{srcset}");
    assert!(srcset.contains("200w"), "{srcset}");
    assert!(srcset.contains("/storage/media/"), "{srcset}");
    let variant = library.read(&media, Some("responsive-100w")).unwrap();
    let img = image::load_from_memory(&variant).unwrap();
    assert_eq!((img.width(), img.height()), (100, 50));
    // A media with no variants has no srcset.
    let base = app.resolve::<MediaLibrary>().await;
    let plain = base
        .add_media(
            "post",
            7,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert!(base.responsive_srcset(&plain).is_none());
}

// ---- Gap 4: PDF / video conversions ------------------------------------

#[laravel::test(app = create)]
async fn pdf_first_page_gets_conversions(app: Application) {
    if !binary_available("pdftoppm") {
        eprintln!("skipping: pdftoppm not installed");
        return;
    }
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            8,
            "docs",
            "doc",
            "doc.pdf",
            &minimal_pdf(),
            Some("application/pdf"),
        )
        .await
        .unwrap();
    assert_eq!(media.mime_type.as_deref(), Some("application/pdf"));
    let thumb = library.read(&media, Some("thumb")).unwrap();
    let img = image::load_from_memory(&thumb).unwrap();
    assert!(img.width() > 0 && img.height() > 0);
}

#[laravel::test(app = create)]
async fn video_frame_gets_conversions(app: Application) {
    if !binary_available("ffmpeg") {
        eprintln!("skipping: ffmpeg not installed");
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "rupirate-media-video-{}-{}.mp4",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=64x64:d=1",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    assert!(made, "ffmpeg could not create the test video");
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media_from_disk("post", 9, "videos", "clip", &path, Some("video/mp4"))
        .await
        .unwrap();
    let thumb = library.read(&media, Some("thumb")).unwrap();
    let img = image::load_from_memory(&thumb).unwrap();
    assert!(img.width() > 0 && img.height() > 0);
    let _ = std::fs::remove_file(&path);
}

// ---- Gap 5: per-collection disks + conversions disk --------------------

#[laravel::test(app = create)]
async fn per_collection_disk_and_conversions_disk(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let avatars_root =
        std::env::temp_dir().join(format!("rupirate-media-avatars-{}-{n}", std::process::id()));
    let conversions_root =
        std::env::temp_dir().join(format!("rupirate-media-conv-{}-{n}", std::process::id()));
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg)
        .with_collection_disk("avatars", &avatars_root)
        .with_conversions_disk(&conversions_root);
    let avatar = library
        .add_media(
            "user",
            10,
            "avatars",
            "face",
            "face.png",
            &png_bytes(100, 100),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(avatar.disk, "collection:avatars");
    assert!(avatars_root
        .join(avatar.id.to_string())
        .join("face.png")
        .exists());
    assert!(conversions_root
        .join(avatar.id.to_string())
        .join("conversions")
        .join("thumb-face.png")
        .exists());
    // Reads resolve through the collection / conversions roots.
    assert!(library.read(&avatar, None).is_ok());
    assert!(library.read(&avatar, Some("thumb")).is_ok());
    // A collection without its own disk uses the default root.
    let photo = library
        .add_media(
            "post",
            10,
            "images",
            "photo",
            "photo.png",
            &png_bytes(100, 100),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(photo.disk, "local");
    assert!(base
        .root()
        .join(photo.id.to_string())
        .join("photo.png")
        .exists());
    // Its conversions still go to the conversions disk.
    assert!(conversions_root
        .join(photo.id.to_string())
        .join("conversions")
        .join("thumb-photo.png")
        .exists());
    // Delete removes files from both roots.
    assert!(library.delete_media(avatar.id).await.unwrap());
    assert!(!avatars_root.join(avatar.id.to_string()).exists());
    assert!(!conversions_root.join(avatar.id.to_string()).exists());
}

// ---- Gap 6: collection rules -------------------------------------------

#[laravel::test(app = create)]
async fn single_file_collection_replaces_previous(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library =
        MediaLibrary::new(&cfg).with_collections(vec![Collection::new("avatar").single_file()]);
    let first = library
        .add_media(
            "user",
            11,
            "avatar",
            "one",
            "one.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    let second = library
        .add_media(
            "user",
            11,
            "avatar",
            "two",
            "two.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    let listed = library.media_for("user", 11, "avatar").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, second.id);
    assert!(library.find(first.id).await.unwrap().is_none());
    assert!(!base.root().join(first.id.to_string()).exists());
}

#[laravel::test(app = create)]
async fn collection_mime_allow_list_rejects_others(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_collections(vec![
        Collection::new("images").accepts_mime_types(["image/*"])
    ]);
    let err = library
        .add_media(
            "post",
            12,
            "images",
            "doc",
            "doc.pdf",
            &minimal_pdf(),
            Some("application/pdf"),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not accepted"), "{err:?}");
    assert!(library
        .media_for("post", 12, "images")
        .await
        .unwrap()
        .is_empty());
    library
        .add_media(
            "post",
            12,
            "images",
            "photo",
            "photo.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
}

#[laravel::test(app = create)]
async fn fallback_url_returned_when_no_media(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_collections(vec![
        Collection::new("avatar").fallback_url("https://example.com/default-avatar.png")
    ]);
    assert_eq!(
        library.fallback_url("avatar"),
        Some("https://example.com/default-avatar.png")
    );
    assert_eq!(
        library
            .url_or_fallback("user", 13, "avatar")
            .await
            .unwrap()
            .as_deref(),
        Some("https://example.com/default-avatar.png")
    );
    let media = library
        .add_media(
            "user",
            13,
            "avatar",
            "face",
            "face.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(
        library
            .url_or_fallback("user", 13, "avatar")
            .await
            .unwrap()
            .as_deref(),
        Some(library.url(&media, None).as_str())
    );
    // No fallback registered and no media: None.
    assert!(library
        .url_or_fallback("user", 13, "other")
        .await
        .unwrap()
        .is_none());
}

// ---- Gap 7: custom properties ------------------------------------------

#[laravel::test(app = create)]
async fn custom_properties_set_read_update(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media_with_properties(
            "post",
            14,
            "images",
            "photo",
            "photo.png",
            &png_bytes(10, 10),
            Some("image/png"),
            serde_json::json!({"alt": "A photo", "by": "ada"}),
        )
        .await
        .unwrap();
    assert_eq!(
        media.custom_property("alt").and_then(|v| v.as_str()),
        Some("A photo")
    );
    assert!(library
        .update_custom_property(media.id, "alt", serde_json::json!("A new caption"))
        .await
        .unwrap());
    let updated = library.find(media.id).await.unwrap().unwrap();
    assert_eq!(
        updated.custom_property("alt").and_then(|v| v.as_str()),
        Some("A new caption")
    );
    // The untouched key survives the merge.
    assert_eq!(
        updated.custom_property("by").and_then(|v| v.as_str()),
        Some("ada")
    );
    assert!(library
        .set_custom_properties(media.id, Some(serde_json::json!({"only": 1})))
        .await
        .unwrap());
    let replaced = library.find(media.id).await.unwrap().unwrap();
    assert!(replaced.custom_property("alt").is_none());
    assert_eq!(
        replaced.custom_property("only").and_then(|v| v.as_i64()),
        Some(1)
    );
    assert!(!library
        .update_custom_property(999_999, "x", serde_json::json!(1))
        .await
        .unwrap());
}

// ---- Gap 8: UUID --------------------------------------------------------

#[laravel::test(app = create)]
async fn uuid_generated_and_findable(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            15,
            "images",
            "photo",
            "photo.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    let uuid = media.uuid.clone().unwrap();
    assert_eq!(uuid.len(), 36);
    assert_eq!(uuid.chars().filter(|c| *c == '-').count(), 4);
    let found = library.find_by_uuid(&uuid).await.unwrap().unwrap();
    assert_eq!(found.id, media.id);
    assert!(library
        .find_by_uuid("00000000-0000-0000-0000-000000000000")
        .await
        .unwrap()
        .is_none());
}

#[laravel::test(app = create)]
async fn old_rows_without_new_columns_read_fine(app: Application) {
    // A row shaped like a pre-migration row (NULL uuid, custom
    // properties, responsive images) must survive and read back.
    let now = laravel::now().timestamp();
    let model_type = "post";
    let collection = "images";
    let name = "legacy";
    let file_name = "legacy.txt";
    let disk = "local";
    let size = 5i64;
    let id: Option<i64> = db::query!(
        "INSERT INTO media (model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, order_column, created_at, updated_at) VALUES ({model_type}, 16, {collection}, {name}, {file_name}, 'text/plain', {disk}, {size}, '[]', 0, {now}, {now}) RETURNING id"
    )
    .insert_returning_id()
    .await
    .unwrap();
    let id = id.unwrap();
    let library = app.resolve::<MediaLibrary>().await;
    let media = library.find(id).await.unwrap().unwrap();
    assert!(media.uuid.is_none());
    assert!(media.custom_properties.is_none());
    assert!(media.responsive_images.is_none());
    assert!(media.conversions.as_deref().unwrap_or_default().is_empty());
}

// ---- Gap 9: ordering ----------------------------------------------------

#[laravel::test(app = create)]
async fn ordering_set_and_reorder(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let mut ids = Vec::new();
    for n in 0..3 {
        let media = library
            .add_media(
                "post",
                17,
                "images",
                &format!("photo{n}"),
                &format!("photo{n}.txt"),
                b"hello",
                Some("text/plain"),
            )
            .await
            .unwrap();
        ids.push(media.id);
    }
    assert!(library.set_order(ids[0], 10).await.unwrap());
    assert!(library.set_order(ids[1], 20).await.unwrap());
    assert!(!library.set_order(999_999, 0).await.unwrap());
    let listed = library.media_for("post", 17, "images").await.unwrap();
    assert_eq!(
        listed.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![ids[2], ids[0], ids[1]]
    );
    // Reorder to [1, 0, 2]; an id from another model is ignored.
    let updated = library
        .reorder("post", 17, "images", &[ids[1], ids[0], ids[2], 999_999])
        .await
        .unwrap();
    assert_eq!(updated, 3);
    let listed = library.media_for("post", 17, "images").await.unwrap();
    assert_eq!(
        listed.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![ids[1], ids[0], ids[2]]
    );
}

// ---- Gap 10: add-from variants -----------------------------------------

#[laravel::test(app = create)]
async fn add_media_from_base64(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let png = png_bytes(20, 20);
    let media = library
        .add_media_from_base64(
            "post",
            18,
            "images",
            "photo",
            "photo.png",
            &base64_of(&png),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert!(library.read(&media, Some("thumb")).is_ok());
    // Data URI: the MIME in the URI is used.
    let uri = format!("data:image/png;base64,{}", base64_of(&png));
    let media = library
        .add_media_from_base64("post", 18, "images", "photo", "photo.png", &uri, None)
        .await
        .unwrap();
    assert_eq!(media.mime_type.as_deref(), Some("image/png"));
    assert!(library
        .add_media_from_base64(
            "post",
            18,
            "images",
            "photo",
            "photo.png",
            "!!!not-base64!!!",
            None
        )
        .await
        .is_err());
}

#[laravel::test(app = create)]
async fn add_media_from_disk(app: Application) {
    let path = std::env::temp_dir().join(format!(
        "rupirate-media-disk-{}-{}.png",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, png_bytes(30, 30)).unwrap();
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media_from_disk("post", 19, "images", "photo", &path, Some("image/png"))
        .await
        .unwrap();
    assert_eq!(media.file_name, path.file_name().unwrap().to_string_lossy());
    assert!(library.read(&media, Some("thumb")).is_ok());
    assert!(library
        .add_media_from_disk(
            "post",
            19,
            "images",
            "photo",
            std::path::Path::new("/nonexistent/nope.png"),
            None
        )
        .await
        .is_err());
    let _ = std::fs::remove_file(&path);
}

#[laravel::test(app = create)]
async fn add_media_from_url_local_server(app: Application) {
    let port = serve_once(png_bytes(40, 40), "image/png");
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg).with_url_fetch_allow_private_hosts(true);
    let media = library
        .add_media_from_url(
            "post",
            20,
            "images",
            "photo",
            &format!("http://127.0.0.1:{port}/photo.png"),
        )
        .await
        .unwrap();
    assert_eq!(media.file_name, "photo.png");
    assert_eq!(media.mime_type.as_deref(), Some("image/png"));
    assert!(library.read(&media, Some("thumb")).is_ok());
}

#[laravel::test(app = create)]
async fn add_media_from_url_rejects_private_hosts(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let port = serve_once(png_bytes(40, 40), "image/png");
    // Loopback without the opt-in: rejected before connecting.
    let err = library
        .add_media_from_url(
            "post",
            21,
            "images",
            "photo",
            &format!("http://127.0.0.1:{port}/photo.png"),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("non-public"), "{err:?}");
    // Non-HTTP schemes are rejected.
    let err = library
        .add_media_from_url("post", 21, "images", "photo", "file:///etc/passwd")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unsupported scheme"), "{err:?}");
    assert!(library
        .media_for("post", 21, "images")
        .await
        .unwrap()
        .is_empty());
}

// ---- Gap 11: events ------------------------------------------------------

#[laravel::test(app = create)]
async fn events_fire_on_add_delete_and_regenerate(app: Application) {
    let events = event::fake();
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            22,
            "images",
            "photo",
            "photo.png",
            &png_bytes(60, 60),
            Some("image/png"),
        )
        .await
        .unwrap();
    events.assert_dispatched_times::<MediaAdded>(1);
    events.assert_dispatched_where::<MediaAdded>(|e| e.media.id == media.id);
    std::fs::remove_dir_all(
        library
            .root()
            .join(media.id.to_string())
            .join("conversions"),
    )
    .unwrap();
    library.regenerate_conversions().await.unwrap();
    events.assert_dispatched_times::<MediaConversionsRegenerated>(1);
    events.assert_dispatched_where::<MediaConversionsRegenerated>(|e| {
        e.media.id == media.id && e.conversions.contains(&"thumb".to_string())
    });
    assert!(library.delete_media(media.id).await.unwrap());
    events.assert_dispatched_times::<MediaDeleted>(1);
    events.assert_dispatched_where::<MediaDeleted>(|e| e.media.id == media.id);
}

// ---- Gap 12: clear-by-collection ----------------------------------------

#[laravel::test(app = create)]
async fn clear_collection_removes_only_that_collection(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    for collection in ["images", "docs"] {
        library
            .add_media(
                "post",
                23,
                collection,
                "file",
                "file.txt",
                b"hello",
                Some("text/plain"),
            )
            .await
            .unwrap();
    }
    let removed = library
        .clear_collection("post", 23, "images")
        .await
        .unwrap();
    assert_eq!(removed, 1);
    assert!(library
        .media_for("post", 23, "images")
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        library.media_for("post", 23, "docs").await.unwrap().len(),
        1
    );
    // Clearing again removes nothing.
    assert_eq!(
        library
            .clear_collection("post", 23, "images")
            .await
            .unwrap(),
        0
    );
}

// ---- Gap 13: custom generators -------------------------------------------

struct CdnUrlGenerator;
impl UrlGenerator for CdnUrlGenerator {
    fn url(
        &self,
        _prefix: &str,
        media: &Media,
        file_name: &str,
        _conversion: Option<&str>,
    ) -> String {
        format!("https://cdn.example.com/m/{}/{}", media.id, file_name)
    }
}

struct NestedPathGenerator;
impl PathGenerator for NestedPathGenerator {
    fn media_dir(&self, root: &std::path::Path, media_id: i64) -> std::path::PathBuf {
        root.join(format!("m-{media_id}"))
    }

    fn conversions_dir(&self, root: &std::path::Path, media_id: i64) -> std::path::PathBuf {
        self.media_dir(root, media_id).join("variants")
    }
}

struct PrefixedFileNameGenerator;
impl FileNameGenerator for PrefixedFileNameGenerator {
    fn file_name(&self, media: &Media) -> String {
        format!("orig-{}", media.file_name)
    }

    fn conversion_file_name(
        &self,
        conversion: &Conversion,
        original_file_name: &str,
        _original_mime: Option<&str>,
    ) -> String {
        format!("c-{}-{}", conversion.name, original_file_name)
    }
}

#[laravel::test(app = create)]
async fn custom_generators_override_layout_and_urls(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg)
        .with_url_generator(CdnUrlGenerator)
        .with_path_generator(NestedPathGenerator)
        .with_file_name_generator(PrefixedFileNameGenerator);
    let media = library
        .add_media(
            "post",
            24,
            "images",
            "photo",
            "photo.png",
            &png_bytes(50, 50),
            Some("image/png"),
        )
        .await
        .unwrap();
    // Files live at the custom layout, under the custom names.
    assert!(base
        .root()
        .join(format!("m-{}", media.id))
        .join("orig-photo.png")
        .exists());
    assert!(base
        .root()
        .join(format!("m-{}", media.id))
        .join("variants")
        .join("c-thumb-photo.png")
        .exists());
    assert_eq!(
        library.url(&media, None),
        format!("https://cdn.example.com/m/{}/orig-photo.png", media.id)
    );
    assert_eq!(
        library.url(&media, Some("thumb")),
        format!("https://cdn.example.com/m/{}/c-thumb-photo.png", media.id)
    );
    assert!(library.read(&media, None).is_ok());
    assert!(library.read(&media, Some("thumb")).is_ok());
    assert!(library.delete_media(media.id).await.unwrap());
    assert!(!base.root().join(format!("m-{}", media.id)).exists());
}

// ---- Gap 14: per-model / per-collection conversions ----------------------

#[laravel::test(app = create)]
async fn per_model_collection_conversions_precedence(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let library = MediaLibrary::new(&cfg)
        .with_conversions(vec![
            Conversion::new("thumb", 150, 150),
            Conversion::new("card", 60, 60).perform_on_collections(["docs"]),
        ])
        .with_conversions_for("post", "images", vec![Conversion::new("banner", 200, 200)]);
    // Exact (post, images) registration wins: only banner.
    let post_image = library
        .add_media(
            "post",
            25,
            "images",
            "photo",
            "photo.png",
            &png_bytes(300, 300),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(
        post_image.conversions.as_deref().unwrap_or_default(),
        ["banner"]
    );
    // (post, docs): global set filtered by perform_on_collections.
    let post_doc = library
        .add_media(
            "post",
            25,
            "docs",
            "photo",
            "photo.png",
            &png_bytes(300, 300),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(
        post_doc.conversions.as_deref().unwrap_or_default(),
        ["thumb", "card"]
    );
    // (user, images): no exact registration; card does not apply.
    let user_image = library
        .add_media(
            "user",
            25,
            "images",
            "photo",
            "photo.png",
            &png_bytes(300, 300),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(
        user_image.conversions.as_deref().unwrap_or_default(),
        ["thumb"]
    );
}

// ---- Gap 15: image-optimizer hook ----------------------------------------

#[laravel::test(app = create)]
async fn image_optimizer_hook_runs_on_conversions(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = config_for(base.root());
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_in_hook = Arc::clone(&calls);
    let library = MediaLibrary::new(&cfg).with_image_optimizer(move |bytes| {
        calls_in_hook.fetch_add(1, Ordering::SeqCst);
        bytes.to_vec()
    });
    let media = library
        .add_media(
            "post",
            26,
            "images",
            "photo",
            "photo.png",
            &png_bytes(400, 200),
            Some("image/png"),
        )
        .await
        .unwrap();
    // One call per generated conversion (thumb + preview).
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(library.read(&media, Some("thumb")).is_ok());
    assert!(library.read(&media, Some("preview")).is_ok());
}

// ---- New issue (b): corrupt image fails the attach -----------------------

#[laravel::test(app = create)]
async fn corrupt_image_fails_the_attach(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let mut png = png_bytes(100, 100);
    png.truncate(png.len() / 2);
    // Sniffs as image/png (magic bytes intact) but cannot decode.
    let err = library
        .add_media(
            "post",
            27,
            "images",
            "broken",
            "broken.png",
            &png,
            Some("image/png"),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("could not be decoded"), "{err:?}");
    assert!(library
        .media_for("post", 27, "images")
        .await
        .unwrap()
        .is_empty());
}

// ---- New issue (c): delete order -----------------------------------------
//
// Files go first, so a failure leaves the row and a retry works. The
// failure is forced by replacing the media directory with a regular
// file (`remove_dir_all` on a file errors) — permissions would not
// work, because the test suite runs as root.

#[laravel::test(app = create)]
async fn delete_media_leaves_row_when_files_cannot_be_removed(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            28,
            "images",
            "photo",
            "photo.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    let dir = library.root().join(media.id.to_string());
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(&dir, b"not a directory").unwrap();
    // The files cannot be removed: the delete fails and the row stays.
    assert!(library.delete_media(media.id).await.is_err());
    assert!(library.find(media.id).await.unwrap().is_some());
    // Remove the blocker: the retry now works.
    std::fs::remove_file(&dir).unwrap();
    assert!(library.delete_media(media.id).await.unwrap());
    assert!(library.find(media.id).await.unwrap().is_none());
}

// ---- New issue (d): regenerate bumps updated_at --------------------------

#[laravel::test(app = create)]
async fn regenerate_bumps_updated_at(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            29,
            "images",
            "photo",
            "photo.png",
            &png_bytes(60, 60),
            Some("image/png"),
        )
        .await
        .unwrap();
    let id = media.id;
    db::query!("UPDATE media SET updated_at = 1 WHERE id = {id}")
        .update()
        .await
        .unwrap();
    library.regenerate_conversions().await.unwrap();
    let updated = library.find(id).await.unwrap().unwrap();
    assert!(updated.updated_at.as_second() > 1);
}

// ---- New issue (a): paging ------------------------------------------------

#[laravel::test(app = create)]
async fn clear_all_pages_through_a_large_table(app: Application) {
    // 600 rows inserted directly (no files): above the 500-row page.
    let now = laravel::now().timestamp();
    for i in 0..600 {
        let model_type = "post";
        let collection = "images";
        let name = format!("file{i}");
        let file_name = format!("file{i}.txt");
        let disk = "local";
        let size = 1i64;
        db::query!(
            "INSERT INTO media (model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, order_column, created_at, updated_at) VALUES ({model_type}, 30, {collection}, {name}, {file_name}, 'text/plain', {disk}, {size}, '[]', 0, {now}, {now})"
        )
        .insert()
        .await
        .unwrap();
    }
    let library = app.resolve::<MediaLibrary>().await;
    let removed = library.clear_all().await.unwrap();
    assert_eq!(removed, 600);
    assert!(library
        .media_for("post", 30, "images")
        .await
        .unwrap()
        .is_empty());
}

#[laravel::test(app = create)]
async fn regenerate_report_pages_through_a_large_table(app: Application) {
    // 600 image rows with no files on disk: every one is skipped, and
    // the report must count all 600 (both pages).
    let now = laravel::now().timestamp();
    for i in 0..600 {
        let model_type = "post";
        let collection = "images";
        let name = format!("file{i}");
        let file_name = format!("file{i}.png");
        let disk = "local";
        let size = 1i64;
        db::query!(
            "INSERT INTO media (model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, order_column, created_at, updated_at) VALUES ({model_type}, 31, {collection}, {name}, {file_name}, 'image/png', {disk}, {size}, '[]', 0, {now}, {now})"
        )
        .insert()
        .await
        .unwrap();
    }
    let library = app.resolve::<MediaLibrary>().await;
    let report = library.regenerate_conversions_report().await.unwrap();
    assert_eq!(report.skipped, 600);
    assert_eq!(report.regenerated, 0);
    assert_eq!(report.failures.len(), 600);
}
