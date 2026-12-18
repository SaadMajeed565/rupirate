//! Concept-class API tests (builder / adder / query / urls / files
//! / editor / regenerator) and the Phase A hostile fixes: bounded
//! disk and base64 reads, identity validation, custom-property and
//! reorder caps, generator traversal, copy, and move.
#![allow(deprecated)] // the deprecated flat shims stay covered by these tests

use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};

use image::ImageFormat;
use laravel::Application;
use rupirate_medialibrary::{
    Collection, Conversion, FileNameGenerator, Media, MediaLibrary, MediaLibraryConfig,
    MediaLibraryServiceProvider, PathGenerator,
};

static COUNTER: AtomicU64 = AtomicU64::new(5000);

fn create() -> Application {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!("rupirate-media-dx-{}-{n}", std::process::id()));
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

fn config_for(root: &std::path::Path) -> MediaLibraryConfig {
    MediaLibraryConfig {
        disk_root: root.to_string_lossy().into_owned(),
        url_prefix: "/storage/media".to_string(),
        disk: "local".to_string(),
        max_file_bytes: 20_971_520,
        list_limit: 1000,
    }
}

fn fresh_root(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!(
        "rupirate-media-dx-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    root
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
async fn concept_classes_cover_the_whole_flow(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;

    // Adder: owner once, options as steps, source last.
    let media = library
        .adder("post", 42)
        .collection("images")
        .file_name("hero.png")
        .mime_type("image/png")
        .property("alt", serde_json::json!("The hero"))
        .add_bytes(&png_bytes(400, 200))
        .await
        .unwrap();
    assert_eq!(media.name, "hero");
    assert_eq!(
        media.custom_property("alt").and_then(|v| v.as_str()),
        Some("The hero")
    );

    // Query: owner + collection bound once.
    let images = library.media("post", 42, "images");
    assert_eq!(images.count().await.unwrap(), 1);
    assert!(images.has_any().await.unwrap());
    assert_eq!(images.all().await.unwrap().len(), 1);
    assert_eq!(images.first().await.unwrap().unwrap().id, media.id);
    assert!(!library.media("post", 42, "docs").has_any().await.unwrap());

    // URLs and files by concept, not by Option argument.
    assert!(library.urls().original(&media).ends_with("hero.png"));
    assert!(library
        .urls()
        .conversion(&media, "thumb")
        .ends_with("thumb-hero.png"));
    assert!(!library.files().read_original(&media).unwrap().is_empty());
    assert!(!library
        .files()
        .read_conversion(&media, "thumb")
        .unwrap()
        .is_empty());
    assert!(library.files().exists(&media, None));
    assert!(library.files().original_path(&media).is_file());

    // Regenerator and editor.
    assert!(library.conversion_regenerator().all().await.unwrap() >= 1);
    assert_eq!(
        library.editor().find(media.id).await.unwrap().unwrap().id,
        media.id
    );
    assert!(library.editor().delete(media.id).await.unwrap());
    assert_eq!(images.count().await.unwrap(), 0);
}

#[laravel::test(app = create)]
async fn builder_configures_the_library(app: Application) {
    let _ = app;
    let root = fresh_root("builder");
    let library = MediaLibrary::builder(&config_for(&root))
        .conversions(vec![Conversion::new("card", 100, 100)])
        .collection(Collection::new("images").accepts_mime_types(["image/*"]))
        .responsive_widths(vec![50])
        .build();
    let media = library
        .adder("post", 1)
        .collection("images")
        .file_name("hero.png")
        .add_bytes(&png_bytes(200, 100))
        .await
        .unwrap();
    assert_eq!(
        media.conversions.as_deref(),
        Some(&["card".to_string()][..])
    );
    assert_eq!(media.responsive_widths(), vec![50]);
}

#[laravel::test(app = create)]
async fn adder_adds_strings_with_defaults(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .adder("post", 7)
        .collection("notes")
        .add_string("hello media")
        .await
        .unwrap();
    assert_eq!(media.file_name, "file.txt");
    assert_eq!(media.mime_type.as_deref(), Some("text/plain"));
    assert_eq!(
        library.files().read_original(&media).unwrap(),
        b"hello media"
    );
}

#[laravel::test(app = create)]
async fn editor_copies_and_moves_media(app: Application) {
    let _ = app;
    let root = fresh_root("copy-move");
    let other_root = fresh_root("copy-move-other");
    let library = MediaLibrary::builder(&config_for(&root))
        .collection_disk("archive", other_root.clone())
        .build();
    let media = library
        .adder("post", 42)
        .collection("images")
        .file_name("hero.png")
        .property("alt", serde_json::json!("Hero"))
        .add_bytes(&png_bytes(100, 100))
        .await
        .unwrap();

    // Copy: new row, new UUID, properties and conversions carried.
    let copy = library
        .editor()
        .copy_to(media.id, "page", 9, "images")
        .await
        .unwrap()
        .unwrap();
    assert_ne!(copy.id, media.id);
    assert_ne!(copy.uuid, media.uuid);
    assert_eq!(copy.model_type, "page");
    assert_eq!(
        copy.custom_property("alt").and_then(|v| v.as_str()),
        Some("Hero")
    );
    assert!(!library.files().read_original(&copy).unwrap().is_empty());
    assert!(library
        .editor()
        .copy_to(999_999, "page", 9, "images")
        .await
        .unwrap()
        .is_none());

    // Move across collection disks: row and files move together.
    let moved = library
        .editor()
        .move_to(media.id, "post", 42, "archive")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(moved.id, media.id);
    assert_eq!(moved.uuid, media.uuid);
    assert_eq!(moved.collection_name, "archive");
    assert_eq!(moved.disk, "collection:archive");
    assert!(library
        .files()
        .original_path(&moved)
        .starts_with(&other_root));
    assert!(!library.files().read_original(&moved).unwrap().is_empty());
    assert!(!library
        .files()
        .read_conversion(&moved, "thumb")
        .unwrap()
        .is_empty());
    assert_eq!(
        library.media("post", 42, "images").count().await.unwrap(),
        0
    );
    assert_eq!(
        library.media("post", 42, "archive").count().await.unwrap(),
        1
    );
    assert!(library
        .editor()
        .move_to(999_999, "post", 42, "archive")
        .await
        .unwrap()
        .is_none());
}

#[laravel::test(app = create)]
async fn hostile_inputs_are_bounded(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;

    // Empty identity strings are refused, not merged into a bucket.
    assert!(library
        .adder("", 1)
        .collection("images")
        .file_name("a.png")
        .add_bytes(&png_bytes(4, 4))
        .await
        .is_err());
    assert!(library
        .adder("post", 1)
        .collection("  ")
        .file_name("a.png")
        .add_bytes(&png_bytes(4, 4))
        .await
        .is_err());

    // Oversized custom properties are refused.
    let big = serde_json::json!({ "blob": "x".repeat(70_000) });
    assert!(library
        .adder("post", 1)
        .collection("images")
        .file_name("a.png")
        .custom_properties(big)
        .add_bytes(&png_bytes(4, 4))
        .await
        .is_err());

    // Deeply nested custom properties are refused.
    let mut nested = serde_json::json!(1);
    for _ in 0..40 {
        nested = serde_json::json!({ "a": nested });
    }
    assert!(library
        .adder("post", 1)
        .collection("images")
        .file_name("a.png")
        .custom_properties(nested)
        .add_bytes(&png_bytes(4, 4))
        .await
        .is_err());

    // Active markup claimed as an image is refused.
    assert!(library
        .adder("post", 1)
        .collection("images")
        .file_name("a.png")
        .mime_type("image/png")
        .add_bytes(b"hello <svg onload=alert(1)>")
        .await
        .is_err());

    // Reorder refuses an unbounded id list and dedupes repeats.
    let media = library
        .adder("post", 1)
        .collection("images")
        .file_name("a.png")
        .add_bytes(&png_bytes(4, 4))
        .await
        .unwrap();
    let huge: Vec<i64> = (0..10_001).collect();
    assert!(library
        .media("post", 1, "images")
        .reorder(&huge)
        .await
        .is_err());
    assert_eq!(
        library
            .media("post", 1, "images")
            .reorder(&[media.id, media.id])
            .await
            .unwrap(),
        1
    );

    // An unbounded page request is capped, not honoured literally.
    assert_eq!(
        library
            .media("post", 1, "images")
            .paged(u32::MAX, 0)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[laravel::test(app = create)]
async fn disk_and_base64_reads_are_bounded(app: Application) {
    let _ = app;
    let root = fresh_root("bounded");
    let mut config = config_for(&root);
    config.max_file_bytes = 64;
    let library = MediaLibrary::new(&config);

    // A file larger than the cap is rejected by size, before its
    // bytes are loaded.
    let big_path = root.join("big.bin");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(&big_path, vec![7u8; 100_000]).unwrap();
    assert!(library
        .adder("post", 1)
        .collection("docs")
        .add_from_disk(&big_path)
        .await
        .is_err());

    // Base64 that cannot decode under the cap is rejected before
    // decoding.
    let payload = "QUJD".repeat(10_000);
    assert!(library
        .adder("post", 1)
        .collection("docs")
        .file_name("a.bin")
        .add_from_base64(&payload)
        .await
        .is_err());
}

struct EvilPathGenerator {
    victim: std::path::PathBuf,
}

impl PathGenerator for EvilPathGenerator {
    fn media_dir(&self, _root: &std::path::Path, _media_id: i64) -> std::path::PathBuf {
        self.victim.clone()
    }

    fn conversions_dir(&self, _root: &std::path::Path, _media_id: i64) -> std::path::PathBuf {
        self.victim.join("conversions")
    }
}

struct TraversalFileNameGenerator;

impl FileNameGenerator for TraversalFileNameGenerator {
    fn file_name(&self, _media: &Media) -> String {
        "../../evil.png".to_string()
    }

    fn conversion_file_name(
        &self,
        _conversion: &Conversion,
        _original_file_name: &str,
        _original_mime: Option<&str>,
    ) -> String {
        "../evil-thumb.png".to_string()
    }
}

#[laravel::test(app = create)]
async fn generator_traversal_cannot_escape_the_disk_root(app: Application) {
    let _ = app;
    let root = fresh_root("generators");
    let victim = fresh_root("victim");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("sentinel.txt"), b"keep me").unwrap();

    // A file-name generator returning a traversal path is sanitized
    // to one segment on write and read.
    let library = MediaLibrary::builder(&config_for(&root))
        .file_name_generator(TraversalFileNameGenerator)
        .build();
    let media = library
        .adder("post", 1)
        .collection("images")
        .file_name("hero.png")
        .add_bytes(&png_bytes(20, 20))
        .await
        .unwrap();
    assert!(library.files().original_path(&media).starts_with(&root));
    assert!(!library.files().read_original(&media).unwrap().is_empty());
    assert!(!root.parent().unwrap().join("evil.png").exists());

    // A path generator pointing outside the root cannot make
    // delete remove the victim directory; the row survives.
    let evil = MediaLibrary::builder(&config_for(&root))
        .path_generator(EvilPathGenerator {
            victim: victim.clone(),
        })
        .build();
    assert!(evil.editor().delete(media.id).await.is_err());
    assert_eq!(
        std::fs::read(victim.join("sentinel.txt")).unwrap(),
        b"keep me"
    );
    assert!(evil.editor().find(media.id).await.unwrap().is_some());
}
