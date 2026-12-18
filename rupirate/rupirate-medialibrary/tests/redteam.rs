//! Hostile red-team tests for rupirate-medialibrary (Step A2).
//!
//! Each test attacks the crate's own code with local test data only.
//! These tests were INVERTED in the fix program (Step B): where the
//! audit asserted dangerous behaviour and the test passed, the test
//! now asserts the fixed behaviour. A test that FAILS here proves the
//! fix regressed or never landed.
#![allow(deprecated)] // the deprecated flat shims stay covered by these tests

use std::io::Cursor;
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicU64, Ordering};

use image::ImageFormat;
use laravel::db;
use laravel::Application;
use rupirate_medialibrary::{
    Conversion, MediaLibrary, MediaLibraryConfig, MediaLibraryServiceProvider,
};

static COUNTER: AtomicU64 = AtomicU64::new(1000);

/// Minimal test application: testing env, in-memory SQLite, a fresh
/// media disk root per test, and the media library provider.
fn create_app() -> Application {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    // PID in the name: roots are deterministic per process (COUNTER
    // restarts at 1000), and these tests plant symlinks — a re-run must
    // not collide with leftovers from the previous run.
    let root = std::env::temp_dir().join(format!("rupirate-media-rt-{}-{n}", std::process::id()));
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

/// App whose MEDIA_DISK_ROOT is relative, so the provider must resolve
/// it against the application base path (the crate directory in tests).
/// Used by the L5 provider-resolution test (R-T23).
fn create_relative_root() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("MEDIA_DISK_ROOT", "storage/app/media")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(MediaLibraryServiceProvider);
        })
        .create()
}

/// App whose MEDIA_DISK_ROOT is a SYMLINK to a victim directory holding
/// a sentinel file. Used by the clear_all symlink attack (R-T4).
fn create_symlink_root() -> Application {
    let base = std::env::temp_dir().join("rupirate-media-rt4");
    let _ = std::fs::remove_dir_all(&base);
    let victim = base.join("victim");
    let link = base.join("link");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("sentinel.txt"), b"keep me").unwrap();
    symlink(&victim, &link).unwrap();
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("MEDIA_DISK_ROOT", link.to_string_lossy())
        .refresh_database()
        .with_providers(|providers| {
            providers.add(MediaLibraryServiceProvider);
        })
        .create()
}

fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let img = image::RgbImage::new(width, height);
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// R-T1 — ATTACK: traversal file names. Expect BLOCKED: the Dec 3 fix
/// (sanitize to one segment) must still hold for ../, absolute, and
/// Windows-style names.
#[laravel::test(app = create)]
async fn traversal_file_names_stay_inside(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    for evil in [
        "../../evil.png",
        "/etc/passwd",
        "..\\evil.png",
        "a/b/c.png",
        "..",
        "",
    ] {
        let media = library
            .add_media(
                "post",
                1,
                "images",
                "x",
                evil,
                &png_bytes(4, 4),
                Some("image/png"),
            )
            .await
            .unwrap();
        assert!(
            !media.file_name.contains('/'),
            "file_name escaped: {}",
            media.file_name
        );
        assert!(
            !media.file_name.contains('\\'),
            "file_name escaped: {}",
            media.file_name
        );
        assert!(
            library
                .root()
                .join(media.id.to_string())
                .join(&media.file_name)
                .exists(),
            "stored file is not inside its media dir for {evil}"
        );
    }
    // Nothing escaped to the disk root itself.
    assert!(!library.root().join("evil.png").exists());
    assert!(!library.root().join("passwd").exists());
}

/// R-T2 — ATTACK: a media row whose file_name was poisoned in the DB
/// (e.g. by another bug) to `../../etc/passwd`. read() and url() must
/// never resolve outside the media dir. Expect BLOCKED.
#[laravel::test(app = create)]
async fn poisoned_db_row_file_name_cannot_escape(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            2,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    let id = media.id;
    let poison = "../../etc/passwd".to_string();
    db::query!("UPDATE media SET file_name = {poison} WHERE id = {id}")
        .update()
        .await
        .unwrap();
    let poisoned = library.find(id).await.unwrap().unwrap();
    assert_eq!(poisoned.file_name, "../../etc/passwd");
    // read() must not return /etc/passwd (or any file outside the dir).
    let read = library.read(&poisoned, None);
    assert!(
        read.is_err(),
        "read() resolved a poisoned file_name: {:?}",
        read
    );
    // url() must not contain a traversal.
    assert!(!library.url(&poisoned, None).contains(".."));
}

/// R-T3 — ATTACK: a symlink planted at the media directory
/// `<root>/<id>` pointing at a victim dir, then delete_media(id).
/// Expect BLOCKED: the victim dir's contents must survive. (read() is
/// symlink-guarded; delete_media() has no such guard.)
#[cfg(unix)]
#[laravel::test(app = create)]
async fn delete_media_with_symlinked_media_dir(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            3,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    let dir = library.root().join(media.id.to_string());
    let victim = std::env::temp_dir().join(format!("rupirate-media-rt3-victim-{}", media.id));
    let _ = std::fs::remove_dir_all(&victim);
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("sentinel.txt"), b"keep me").unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    symlink(&victim, &dir).unwrap();
    assert!(library.delete_media(media.id).await.unwrap());
    assert!(
        victim.join("sentinel.txt").exists(),
        "VULNERABILITY: delete_media followed the symlink and wiped the victim dir"
    );
    assert_eq!(
        std::fs::read(victim.join("sentinel.txt")).unwrap(),
        b"keep me"
    );
}

/// R-T4 — ATTACK: MEDIA_DISK_ROOT is a symlink to a victim dir, then
/// media:clear / clear_all(). Expect BLOCKED: clear_all() refuses a
/// symlinked disk root, and the victim dir's contents survive.
/// (Fixed in Step B: H1.)
#[cfg(unix)]
#[laravel::test(app = create_symlink_root)]
async fn clear_all_with_symlinked_disk_root(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let victim = std::env::temp_dir()
        .join("rupirate-media-rt4")
        .join("victim");
    assert!(victim.join("sentinel.txt").exists());
    assert!(
        library.clear_all().await.is_err(),
        "clear_all accepted a symlinked disk root"
    );
    assert!(
        victim.join("sentinel.txt").exists(),
        "VULNERABILITY: clear_all followed the symlinked disk root and wiped the victim dir"
    );
}

/// R-T5 — ATTACK (footgun proof, now fixed): the disk root is a
/// shared directory holding files that are NOT media. clear_all()
/// must only remove media. Expect: the unrelated sentinel file
/// SURVIVES, the media row and its files are gone, and the root
/// directory itself is left in place. (Fixed in Step B: H1.)
#[laravel::test(app = create)]
async fn clear_all_wipes_unrelated_files_in_shared_root(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    std::fs::create_dir_all(library.root()).unwrap();
    std::fs::write(library.root().join("keep-me.txt"), b"not media").unwrap();
    let media = library
        .add_media(
            "post",
            5,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    let dir = library.root().join(media.id.to_string());
    let count = library.clear_all().await.unwrap();
    assert_eq!(count, 1);
    assert!(
        library.root().join("keep-me.txt").exists(),
        "VULNERABILITY: clear_all deleted unrelated files in a shared root"
    );
    assert!(
        library.root().exists(),
        "clear_all removed the disk root itself"
    );
    assert!(library.find(media.id).await.unwrap().is_none());
    assert!(!dir.exists());
}

/// R-T6 — ATTACK: the conversions directory is a symlink (planted at
/// the predicted next media id) when add_media runs. The conversions
/// guard must fail the call — and the whole attach must roll back:
/// no DB row and no file remain after the error. (Fixed in Step B: M1.)
#[cfg(unix)]
#[laravel::test(app = create)]
async fn conversions_symlink_leaves_row_and_file_after_error(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let root = library.root().to_path_buf();
    let victim = std::env::temp_dir().join("rupirate-media-rt6-victim");
    let _ = std::fs::remove_dir_all(&victim);
    std::fs::create_dir_all(&victim).unwrap();
    // Fresh in-memory DB: the first media row gets id 1.
    std::fs::create_dir_all(root.join("1")).unwrap();
    symlink(&victim, root.join("1").join("conversions")).unwrap();
    let err = library
        .add_media(
            "post",
            6,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await;
    assert!(
        err.is_err(),
        "add_media should have failed on the symlinked conversions dir"
    );
    assert!(
        library.find(1).await.unwrap().is_none(),
        "inconsistent state: row was left behind after the failed attach"
    );
    assert!(
        !root.join("1").join("photo.png").exists(),
        "inconsistent state: original file was left behind after the failed attach"
    );
    assert!(
        std::fs::read_dir(&victim).unwrap().next().is_none(),
        "victim dir was written into"
    );
}

/// R-T7 — ATTACK: file names with URL metacharacters. url() must
/// percent-encode them. Expect: the space, `?`, `=`, and `#` are
/// encoded, so no query string or fragment can be injected.
/// (Fixed in Step B: L1.)
#[laravel::test(app = create)]
async fn urls_are_not_percent_encoded(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            7,
            "images",
            "x",
            "a b.png?x=1#frag",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    let url = library.url(&media, None);
    assert!(
        url.contains("a%20b.png%3Fx%3D1%23frag"),
        "url was not encoded: {url}"
    );
    assert!(!url.contains(' '), "url contains a raw space: {url}");
}

/// R-T8 — ATTACK: mime spoofing. The stored mime_type must reflect the
/// bytes, not the caller's claim. Expect: both spoofed uploads are
/// REJECTED — HTML bytes labelled image/png, and PNG bytes labelled
/// text/html. (Fixed in Step B: M4.)
#[laravel::test(app = create)]
async fn mime_type_is_stored_verbatim(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let html = library
        .add_media(
            "post",
            8,
            "docs",
            "page",
            "page.html",
            b"<script>alert(1)</script>",
            Some("image/png"),
        )
        .await;
    assert!(html.is_err(), "HTML bytes labelled image/png were accepted");
    let png = library
        .add_media(
            "post",
            8,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("text/html"),
        )
        .await;
    assert!(png.is_err(), "PNG bytes labelled text/html were accepted");
    // Same-family claims still work, and no claim stores the sniffed type.
    let ok = library
        .add_media(
            "post",
            8,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/jpeg"),
        )
        .await
        .unwrap();
    assert_eq!(ok.mime_type.as_deref(), Some("image/jpeg"));
    let sniffed = library
        .add_media(
            "post",
            8,
            "images",
            "photo2",
            "photo2.png",
            &png_bytes(4, 4),
            None,
        )
        .await
        .unwrap();
    assert_eq!(sniffed.mime_type.as_deref(), Some("image/png"));
}

/// R-T9 — ATTACK: unbounded metadata strings. name / collection /
/// model_type are capped at 255 characters and the file name at 255
/// bytes. Expect: 100 KiB strings are rejected. (Fixed in Step B: L2.)
#[laravel::test(app = create)]
async fn metadata_strings_have_no_length_cap(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let big_name = "n".repeat(100_000);
    let big_collection = "c".repeat(100_000);
    let err = library
        .add_media(
            "post",
            9,
            &big_collection,
            &big_name,
            "f.bin",
            b"x",
            Some("application/octet-stream"),
        )
        .await;
    assert!(err.is_err(), "100 KiB metadata strings were accepted");
    assert!(
        err.unwrap_err().to_string().contains("exceeds 255"),
        "wrong error for oversized metadata"
    );
    assert!(library
        .media_for("post", 9, &big_collection)
        .await
        .unwrap()
        .is_empty());
    // A 255-character name is still accepted; 256 is rejected.
    let ok_name = "n".repeat(255);
    assert!(
        library
            .add_media(
                "post",
                9,
                "docs",
                &ok_name,
                "f.bin",
                b"x",
                Some("application/octet-stream")
            )
            .await
            .is_ok(),
        "255-character name was rejected"
    );
    let long_name = "n".repeat(256);
    assert!(
        library
            .add_media(
                "post",
                9,
                "docs",
                &long_name,
                "f.bin",
                b"x",
                Some("application/octet-stream")
            )
            .await
            .is_err(),
        "256-character name was accepted"
    );
}

/// R-T10 — ATTACK: media_for() has no limit. Expect: the default
/// call is capped at the configured list limit, and `media_for_paged`
/// pages through the rest. (Fixed in Step B: L3.)
#[laravel::test(app = create)]
async fn media_for_has_no_limit(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    for _ in 0..200 {
        library
            .add_media("post", 10, "docs", "d", "d.txt", b"x", Some("text/plain"))
            .await
            .unwrap();
    }
    // Default limit (1000) covers all 200 rows here.
    let all = library.media_for("post", 10, "docs").await.unwrap();
    assert_eq!(all.len(), 200);
    // A library with a small configured limit caps the call.
    let cfg = MediaLibraryConfig {
        disk_root: library.root().to_string_lossy().into_owned(),
        url_prefix: "/storage/media".to_string(),
        disk: "local".to_string(),
        max_file_bytes: 20_971_520,
        list_limit: 10,
    };
    let capped = MediaLibrary::new(&cfg);
    assert_eq!(
        capped.media_for("post", 10, "docs").await.unwrap().len(),
        10
    );
    assert_eq!(
        capped
            .media_for_limited("post", 10, "docs", 25)
            .await
            .unwrap()
            .len(),
        25
    );
    let page1 = capped
        .media_for_paged("post", 10, "docs", 10, 0)
        .await
        .unwrap();
    let page2 = capped
        .media_for_paged("post", 10, "docs", 10, 10)
        .await
        .unwrap();
    assert_eq!(page1.len(), 10);
    assert_eq!(page2.len(), 10);
    assert_ne!(page1[0].id, page2[0].id);
    assert_eq!(
        capped
            .media_for_paged("post", 10, "docs", 10, 200)
            .await
            .unwrap()
            .len(),
        0
    );
    // first_media still returns the first row, with a LIMIT 1 query.
    assert!(capped
        .first_media("post", 10, "docs")
        .await
        .unwrap()
        .is_some());
}

/// R-T11 — ATTACK: regenerate_conversions() aborts on the first media
/// whose conversions dir is bad. Expect: the bad media is SKIPPED and
/// reported, the run continues past it, and the error summarises what
/// was skipped. (Fixed in Step B: M3.) The bad dir is planted on the
/// FIRST media, so the old abort-on-first-error behaviour would have
/// left the second media untouched.
#[cfg(unix)]
#[laravel::test(app = create)]
async fn regenerate_aborts_midway_on_bad_dir(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let first = library
        .add_media(
            "post",
            11,
            "images",
            "a",
            "a.png",
            &png_bytes(100, 100),
            Some("image/png"),
        )
        .await
        .unwrap();
    let second = library
        .add_media(
            "post",
            11,
            "images",
            "b",
            "b.png",
            &png_bytes(100, 100),
            Some("image/png"),
        )
        .await
        .unwrap();
    let root = library.root().to_path_buf();
    for m in [&first, &second] {
        std::fs::remove_dir_all(root.join(m.id.to_string()).join("conversions")).unwrap();
    }
    let victim = std::env::temp_dir().join("rupirate-media-rt11-victim");
    let _ = std::fs::remove_dir_all(&victim);
    std::fs::create_dir_all(&victim).unwrap();
    symlink(&victim, root.join(first.id.to_string()).join("conversions")).unwrap();
    let report = library.regenerate_conversions_report().await.unwrap();
    assert_eq!(report.skipped, 1, "bad media was not reported as skipped");
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].0, first.id);
    assert_eq!(
        report.regenerated, 2,
        "good media was not regenerated past the bad one"
    );
    assert!(
        library.read(&first, Some("thumb")).is_err(),
        "bad media was regenerated despite the bad dir"
    );
    assert!(
        library.read(&second, Some("thumb")).is_ok(),
        "good media was not regenerated after the bad one"
    );
    // The plain wrapper fails cleanly with the summary.
    let err = library.regenerate_conversions().await;
    assert!(err.is_err(), "regenerate succeeded despite a skipped media");
    assert!(
        err.unwrap_err().to_string().contains("skipped 1"),
        "regenerate error does not summarise the skip"
    );
}

/// R-T12 — CONTROL: delete_media() must be scoped to its own id.
/// Deleting one media must leave another's files alone.
#[laravel::test(app = create)]
async fn delete_media_is_scoped_to_its_own_id(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let a = library
        .add_media(
            "post",
            12,
            "images",
            "a",
            "a.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    let b = library
        .add_media(
            "post",
            12,
            "images",
            "b",
            "b.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert!(library.delete_media(a.id).await.unwrap());
    assert!(library.find(b.id).await.unwrap().is_some());
    assert!(library.root().join(b.id.to_string()).join("b.png").exists());
}

/// R-T15 — CONTROL: `name` is never used as a path, so a traversal in
/// `name` must have no filesystem effect.
#[laravel::test(app = create)]
async fn traversal_in_name_has_no_path_effect(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            15,
            "images",
            "../../evil",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(media.name, "../../evil");
    assert!(!library.root().join("evil").exists());
    assert!(library
        .root()
        .join(media.id.to_string())
        .join("photo.png")
        .exists());
}

/// R-T17 — ATTACK: two conversions with the same name. Expect: the
/// duplicate name is dropped (first wins), so `conversions` lists
/// "thumb" once, and empty names are dropped too.
/// (Fixed in Step B: L4.)
#[laravel::test(app = create)]
async fn duplicate_conversion_names_are_not_deduped(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = MediaLibraryConfig {
        disk_root: base.root().to_string_lossy().into_owned(),
        url_prefix: "/storage/media".to_string(),
        disk: "local".to_string(),
        max_file_bytes: 20_971_520,
        list_limit: 1000,
    };
    let custom = MediaLibrary::new(&cfg).with_conversions(vec![
        Conversion::new("thumb", 50, 50),
        Conversion::new("thumb", 60, 60),
        Conversion::new("", 70, 70),
        Conversion::new("card", 60, 60),
    ]);
    assert_eq!(
        custom
            .conversions()
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        ["thumb", "card"],
        "duplicate or empty conversion names were not dropped"
    );
    let media = custom
        .add_media(
            "post",
            17,
            "images",
            "photo",
            "photo.png",
            &png_bytes(100, 100),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert_eq!(
        media.conversions.as_deref().unwrap_or_default(),
        ["thumb", "card"],
        "duplicate conversion names were not deduped"
    );
}

/// R-T18 — ATTACK: a traversal in a configured conversion name.
/// Expect BLOCKED: Conversion::file_name() sanitizes, so the converted
/// file lands inside the conversions dir.
#[laravel::test(app = create)]
async fn traversal_conversion_name_stays_inside(app: Application) {
    let base = app.resolve::<MediaLibrary>().await;
    let cfg = MediaLibraryConfig {
        disk_root: base.root().to_string_lossy().into_owned(),
        url_prefix: "/storage/media".to_string(),
        disk: "local".to_string(),
        max_file_bytes: 20_971_520,
        list_limit: 1000,
    };
    let custom =
        MediaLibrary::new(&cfg).with_conversions(vec![Conversion::new("../../evil", 50, 50)]);
    let media = custom
        .add_media(
            "post",
            18,
            "images",
            "photo",
            "photo.png",
            &png_bytes(100, 100),
            Some("image/png"),
        )
        .await
        .unwrap();
    let conversions = media.conversions.as_deref().unwrap_or_default();
    assert!(conversions.contains(&"../../evil".to_string()));
    assert!(
        base.root()
            .join(media.id.to_string())
            .join("conversions")
            .join("evil-photo.png")
            .exists(),
        "converted file is not inside the conversions dir"
    );
    assert!(!base.root().join("evil-photo.png").exists());
}

/// R-T19 — ATTACK: a traversal in the conversion argument to read().
/// Expect BLOCKED: the name is sanitized to one segment.
#[laravel::test(app = create)]
async fn read_with_traversal_conversion_name(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            19,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    assert!(library.read(&media, Some("../../etc")).is_err());
    assert!(library.read(&media, Some("..\\etc")).is_err());
}

/// R-T20 — ATTACK: a symlink pre-planted at the exact file path
/// `<root>/1/photo.png` (predicted first id) pointing at a victim file.
/// add_media() writes with `create_new`, so the write must fail
/// instead of following the link — and the failed attach must roll
/// back, leaving no row. (Fixed in Step B: M2.)
#[cfg(unix)]
#[laravel::test(app = create)]
async fn write_follows_preplanted_file_symlink(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let root = library.root().to_path_buf();
    let victim = std::env::temp_dir().join("rupirate-media-rt20-victim.txt");
    std::fs::write(&victim, b"ORIGINAL-SECRET").unwrap();
    // Fresh in-memory DB: the first media row gets id 1.
    std::fs::create_dir_all(root.join("1")).unwrap();
    symlink(&victim, root.join("1").join("photo.png")).unwrap();
    let png = png_bytes(4, 4);
    let err = library
        .add_media(
            "post",
            20,
            "images",
            "photo",
            "photo.png",
            &png,
            Some("image/png"),
        )
        .await;
    assert!(
        err.is_err(),
        "add_media followed a pre-planted file symlink"
    );
    assert_eq!(
        std::fs::read(&victim).unwrap(),
        b"ORIGINAL-SECRET",
        "VULNERABILITY: victim file was overwritten through the symlink"
    );
    assert!(
        library.find(1).await.unwrap().is_none(),
        "failed attach left a row behind"
    );
}

/// R-T22 — ATTACK: a symlink planted as a CHILD inside the media dir
/// (replacing the stored file), pointing at a victim file, then
/// delete_media(id). remove_dir_all must not follow child symlinks.
/// Expect BLOCKED: the victim file must survive.
#[cfg(unix)]
#[laravel::test(app = create)]
async fn delete_media_with_symlinked_child_file(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    let media = library
        .add_media(
            "post",
            22,
            "images",
            "photo",
            "photo.png",
            &png_bytes(4, 4),
            Some("image/png"),
        )
        .await
        .unwrap();
    let victim = std::env::temp_dir().join("rupirate-media-rt22-victim.txt");
    std::fs::write(&victim, b"ORIGINAL-SECRET").unwrap();
    let link = library.root().join(media.id.to_string()).join("photo.png");
    std::fs::remove_file(&link).unwrap();
    symlink(&victim, &link).unwrap();
    assert!(library.delete_media(media.id).await.unwrap());
    assert_eq!(
        std::fs::read(&victim).unwrap(),
        b"ORIGINAL-SECRET",
        "VULNERABILITY: delete_media followed a child symlink and wiped the victim file"
    );
}

/// R-T21 — CONTROL (doc/code mismatch, now fixed): the config docs say
/// disk_root is "relative to the application base path". Direct
/// construction still stores a relative path verbatim (documented
/// CWD-relative behaviour), but the provider now resolves it against
/// the app base path. (Fixed in Step B: L5.)
#[laravel::test(app = create)]
async fn relative_disk_root_is_stored_verbatim(app: Application) {
    let _ = app;
    let cfg = MediaLibraryConfig {
        disk_root: "storage/app/media".to_string(),
        url_prefix: "/storage/media".to_string(),
        disk: "local".to_string(),
        max_file_bytes: 20_971_520,
        list_limit: 1000,
    };
    let library = MediaLibrary::new(&cfg);
    assert_eq!(
        library.root().to_string_lossy(),
        "storage/app/media",
        "direct construction should keep the relative path verbatim (CWD-relative)"
    );
}

/// R-T23 — The provider resolves a relative MEDIA_DISK_ROOT against
/// the application base path (the crate directory in tests).
#[laravel::test(app = create_relative_root)]
async fn provider_resolves_relative_disk_root(app: Application) {
    let library = app.resolve::<MediaLibrary>().await;
    assert_eq!(
        library.root(),
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("storage/app/media"),
        "provider did not resolve the relative disk root against the base path"
    );
}
