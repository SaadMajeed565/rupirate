#![allow(deprecated)] // the deprecated flat shims stay covered by these tests
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use image::ImageFormat;
use laravel::testing::MakesConsoleRequests;
use laravel::Application;
use rupirate_medialibrary::{MediaLibrary, MediaLibraryServiceProvider};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Minimal test application: testing env, in-memory SQLite, a fresh
/// media disk root per test, and the media library provider.
fn create_app(max_file_bytes: Option<&str>) -> Application {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    // PID in the name: roots are deterministic per process (COUNTER
    // restarts at 0), and these tests plant symlinks — a re-run must
    // not collide with leftovers from the previous run.
    let root = std::env::temp_dir().join(format!("rupirate-media-test-{}-{n}", std::process::id()));
    let mut app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("MEDIA_DISK_ROOT", root.to_string_lossy());
    if let Some(limit) = max_file_bytes {
        app = app.with_env("MEDIA_MAX_FILE_BYTES", limit);
    }
    app.refresh_database()
        .with_providers(|providers| {
            providers.add(MediaLibraryServiceProvider);
        })
        .create()
}

fn create() -> Application {
    create_app(None)
}

fn create_small_max() -> Application {
    create_app(Some("64"))
}

fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbImage::new(width, height);
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[laravel::test(app = create)]
async fn add_and_list_media(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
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

    assert_eq!(media.model_type, "post");
    assert_eq!(media.model_id, 1);
    assert_eq!(media.collection_name, "images");
    assert_eq!(media.size, png_bytes(400, 200).len() as i64);
    assert!(library.url(&media, None).starts_with("/storage/media/"));
    assert!(library
        .url(&media, Some("thumb"))
        .contains("thumb-photo.png"));

    let listed = library.media_for("post", 1, "images").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, media.id);
    assert!(library
        .first_media("post", 1, "other")
        .await
        .unwrap()
        .is_none());
}

#[laravel::test(app = create)]
async fn traversal_file_names_stay_inside_the_media_directory(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            6,
            "images",
            "photo",
            "../../evil.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();

    assert_eq!(media.file_name, "evil.png");
    let inside = library.root().join(media.id.to_string()).join("evil.png");
    assert!(inside.exists());
    assert!(!library.root().join("evil.png").exists());
    assert!(library.read(&media, None).is_ok());
}

#[laravel::test(app = create)]
async fn image_conversions_are_generated_on_disk(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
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

    let conversions = media.conversions.clone().unwrap_or_default();
    assert!(conversions.contains(&"thumb".to_string()));
    assert!(conversions.contains(&"preview".to_string()));

    let thumb = library.read(&media, Some("thumb")).unwrap();
    let img = image::load_from_memory(&thumb).unwrap();
    assert_eq!((img.width(), img.height()), (150, 75));

    // Non-images get no conversions.
    let doc = library
        .add_media(
            "post",
            2,
            "docs",
            "notes",
            "notes.txt",
            b"hello",
            Some("text/plain"),
        )
        .await
        .unwrap();
    assert!(doc.conversions.as_deref().unwrap_or_default().is_empty());
    assert!(library.read(&doc, Some("thumb")).is_err());
}

#[laravel::test(app = create)]
async fn delete_media_removes_row_and_files(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            3,
            "images",
            "photo",
            "photo.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    let dir = library.root().join(media.id.to_string());
    assert!(dir.exists());

    assert!(library.delete_media(media.id).await.unwrap());
    assert!(library.find(media.id).await.unwrap().is_none());
    assert!(!dir.exists());
    assert!(!library.delete_media(media.id).await.unwrap());
}

#[laravel::test(app = create)]
async fn regenerate_command_rebuilds_conversions(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            4,
            "images",
            "photo",
            "photo.png",
            &png_bytes(300, 300),
            Some("image/png"),
        )
        .await
        .unwrap();
    std::fs::remove_dir_all(
        library
            .root()
            .join(media.id.to_string())
            .join("conversions"),
    )
    .unwrap();
    assert!(library.read(&media, Some("thumb")).is_err());

    app.command("media:regenerate").await.assert_successful();
    assert!(library.read(&media, Some("thumb")).is_ok());
}

#[laravel::test(app = create_small_max)]
async fn oversized_uploads_are_rejected(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let body = vec![0u8; 65];
    let err = library
        .add_media(
            "post",
            10,
            "docs",
            "big",
            "big.bin",
            &body,
            Some("application/octet-stream"),
        )
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("byte limit"),
        "expected size limit error, got {:?}",
        err
    );
    assert!(library
        .media_for("post", 10, "docs")
        .await
        .unwrap()
        .is_empty());
}

#[laravel::test(app = create)]
async fn mime_spoof_does_not_generate_conversions(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            11,
            "images",
            "fake",
            "fake.png",
            b"<?php echo 1;",
            Some("image/png"),
        )
        .await
        .unwrap();
    assert!(media.conversions.as_deref().unwrap_or_default().is_empty());
}

#[cfg(unix)]
#[laravel::test(app = create)]
async fn symlink_escape_is_blocked_on_read(app: Application) {
    use std::os::unix::fs::symlink;
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            12,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    let target = library.root().join("outside-secret");
    std::fs::write(&target, b"secret").unwrap();
    let link = library.root().join(media.id.to_string()).join("photo.png");
    std::fs::remove_file(&link).unwrap();
    symlink(&target, &link).unwrap();
    assert!(library.read(&media, None).is_err());
}

#[laravel::test(app = create)]
async fn clear_command_removes_everything(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    library
        .add_media(
            "post",
            5,
            "images",
            "photo",
            "photo.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    app.command("media:clear --force").await.assert_successful();
    assert!(library
        .media_for("post", 5, "images")
        .await
        .unwrap()
        .is_empty());
}

#[laravel::test(app = create)]
async fn clear_command_refuses_without_force(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            5,
            "images",
            "photo",
            "photo.png",
            &png_bytes(10, 10),
            Some("image/png"),
        )
        .await
        .unwrap();
    app.command("media:clear")
        .await
        .assert_failed()
        .assert_error_output_contains("--force");
    // Nothing was deleted.
    assert!(library.find(media.id).await.unwrap().is_some());
    assert!(library
        .root()
        .join(media.id.to_string())
        .join("photo.png")
        .exists());
}

#[laravel::test(app = create)]
async fn avif_upload_stores_without_conversions(app: Application) {
    // A valid AVIF file is an image this crate cannot decode; it must
    // still attach, stored with no conversions (like SVG), not fail.
    let library = app.resolve::<MediaLibrary>().await;
    let avif: Vec<u8> = b"\x00\x00\x00\x20ftypavif\x00\x00\x00\x00avifmif1miaf".to_vec();
    let media = library
        .add_media(
            "post",
            1,
            "images",
            "photo",
            "photo.avif",
            &avif,
            Some("image/avif"),
        )
        .await
        .unwrap();
    assert_eq!(media.mime_type.as_deref(), Some("image/avif"));
    assert!(media.conversions.clone().unwrap_or_default().is_empty());
    assert!(library.read(&media, None).is_ok());
}

#[laravel::test(app = create)]
async fn ico_upload_stores_without_conversions(app: Application) {
    // Same rule as AVIF: a valid ICO file stores without conversions.
    let library = app.resolve::<MediaLibrary>().await;
    let ico: Vec<u8> = vec![0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x10, 0x10, 0x00, 0x00];
    let media = library
        .add_media(
            "post",
            1,
            "images",
            "icon",
            "icon.ico",
            &ico,
            Some("image/x-icon"),
        )
        .await
        .unwrap();
    assert_eq!(media.mime_type.as_deref(), Some("image/x-icon"));
    assert!(media.conversions.clone().unwrap_or_default().is_empty());
}

#[laravel::test(app = create)]
async fn corrupt_png_still_fails_the_attach(app: Application) {
    // The AVIF/ICO fix must not let a corrupt file in a decodable
    // format through: a PNG header with garbage after it is an error.
    let library = app.resolve::<MediaLibrary>().await;
    let mut corrupt = png_bytes(10, 10);
    corrupt.truncate(corrupt.len() / 2);
    let result = library
        .add_media(
            "post",
            1,
            "images",
            "photo",
            "photo.png",
            &corrupt,
            Some("image/png"),
        )
        .await;
    assert!(result.is_err());
}
