//! Open Graph preset package tests: provider, route, and
//! commands under `all(og, laravel)`.
#![cfg(all(feature = "og", feature = "laravel"))]

use std::path::{Path, PathBuf};

use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use rupirate_image::og::{OgImage, OgImageConfig, OgImageServiceProvider};

/// Minimal test application: testing env + the og-image provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(OgImageServiceProvider);
        })
        .create()
}

fn cache_dir(app: &Application) -> PathBuf {
    PathBuf::from(app.config().section::<OgImageConfig>().cache_path.clone())
}

fn remove_quietly(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn remove_empty_parents(dir: &Path) {
    let mut current = Some(dir.to_path_buf());
    while let Some(path) = current {
        if std::fs::remove_dir(&path).is_err() {
            break;
        }
        current = path.parent().map(|p| p.to_path_buf());
    }
}

#[laravel::test(app = create)]
async fn og_image_service_is_registered(app: Application) {
    let og = app.resolve::<OgImage>().await;
    assert_eq!(og.get_width(), 1200);
    assert_eq!(og.get_height(), 630);
}

#[laravel::test(app = create)]
async fn config_defaults_come_from_the_section(app: Application) {
    let config = app.config().section::<OgImageConfig>();
    assert_eq!(config.width, 1200);
    assert_eq!(config.height, 630);
    assert_eq!(config.background, "#1a1a2e");
    assert_eq!(config.format, "png");
    assert_eq!(config.quality, 90);
    assert_eq!(config.cache_path, "storage/app/og-images");
    assert!(config.serve_route);
}

#[laravel::test(app = create)]
async fn svg_rendering_needs_no_font(app: Application) {
    let og = (*app.resolve::<OgImage>().await)
        .clone()
        .title("How Counting Started")
        .subtitle("A story in six minutes");
    let svg = og.to_svg().unwrap();
    assert!(svg.contains("How Counting Started"));
    assert!(svg.contains("A story in six minutes"));
    assert!(svg.contains("1200"));
}

#[laravel::test(app = create)]
async fn generate_command_writes_a_png(app: Application) {
    let dir = std::env::temp_dir().join(format!("rupirate-og-image-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("og.png");
    app.command(&format!(
        "og-image:generate \"Test Title\" --output {}",
        output.display()
    ))
    .await
    .assert_successful()
    .assert_error_output_contains("OG image written");

    let bytes = std::fs::read(&output).unwrap();
    assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
    let img = image::load_from_memory(&bytes).unwrap();
    assert_eq!(img.width(), 1200);
    assert_eq!(img.height(), 630);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn generate_command_writes_svg_without_a_font(app: Application) {
    let dir =
        std::env::temp_dir().join(format!("rupirate-og-image-svg-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("og.svg");
    app.command(&format!(
        "og-image:generate \"SVG Title\" --svg --output {}",
        output.display()
    ))
    .await
    .assert_successful();

    let svg = std::fs::read_to_string(&output).unwrap();
    assert!(svg.contains("SVG Title"));
    assert!(svg.starts_with("<svg"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn generate_command_format_and_size_flags(app: Application) {
    let dir = std::env::temp_dir().join(format!(
        "rupirate-og-image-flags-test-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("og.jpg");
    app.command(&format!(
        "og-image:generate \"Flag Title\" --format jpg --quality 80 --width 800 --height 400 --output {}",
        output.display()
    ))
    .await
    .assert_successful();

    let bytes = std::fs::read(&output).unwrap();
    assert_eq!(&bytes[0..3], b"\xff\xd8\xff");
    let img = image::load_from_memory(&bytes).unwrap();
    assert_eq!(img.width(), 800);
    assert_eq!(img.height(), 400);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn generate_command_rejects_a_bad_format(app: Application) {
    app.command("og-image:generate \"Bad Format\" --format gif")
        .await
        .assert_failed();
}

/// Route serving, lazy regeneration, and the clear command share one
/// cache directory, so they run as a single sequential test: parallel
/// tests would delete each other's cache files.
#[laravel::test(app = create)]
async fn cached_route_and_clear_workflow(app: Application) {
    let dir = cache_dir(&app);

    // 1. Generate into the cache, serve it over the route.
    let og = OgImage::new().title("Route Test Image Unique 31");
    let path = og.generate_cached(&dir).unwrap();
    let file = path.file_name().unwrap().to_string_lossy().into_owned();
    let spec = dir.join(format!("{}.json", og.cache_key()));

    app.get(format!("/og-image/{file}"))
        .await
        .assert_ok()
        .assert_header("content-type", "image/png")
        .assert_header("cache-control", "public, max-age=31536000, immutable");

    // 2. Delete the image only: the next request regenerates it from the spec.
    std::fs::remove_file(&path).unwrap();
    assert!(!path.exists());
    app.get(format!("/og-image/{file}")).await.assert_ok();
    assert!(path.exists());

    remove_quietly(&path);
    remove_quietly(&spec);

    // 3. The --cached command writes the same shape of cache entry.
    let config = app.config().section::<OgImageConfig>().clone();
    let og2 = OgImage::from_config(&config).title("Clear Test Image Unique 31");
    let image_path = dir.join(og2.cache_file_name());
    let spec_path = dir.join(format!("{}.json", og2.cache_key()));
    let sentinel = dir.join("keep-me.txt");

    app.command("og-image:generate \"Clear Test Image Unique 31\" --cached")
        .await
        .assert_successful()
        .assert_error_output_contains("OG image cached");
    assert!(image_path.exists());
    assert!(spec_path.exists());

    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(&sentinel, "do not delete").unwrap();

    // 4. Clear removes only the package's own cache files.
    app.command("og-image:clear")
        .await
        .assert_successful()
        .assert_error_output_contains("Removed");
    assert!(!image_path.exists());
    assert!(!spec_path.exists());
    assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "do not delete");

    remove_quietly(&sentinel);
    remove_empty_parents(&dir);
}

#[laravel::test(app = create)]
async fn cached_route_rejects_traversal_and_unknown_files(app: Application) {
    app.get("/og-image/abc.png").await.assert_not_found();
    let unknown = "d".repeat(64);
    app.get(format!("/og-image/{unknown}.png"))
        .await
        .assert_not_found();
    // Spec files are never served, even with a well-formed hash.
    app.get(format!("/og-image/{unknown}.json"))
        .await
        .assert_not_found();
    app.get(format!("/og-image/{unknown}.gif"))
        .await
        .assert_not_found();
    app.get(format!("/og-image/{}.png", "D".repeat(64)))
        .await
        .assert_not_found();
}
