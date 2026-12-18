//! Package tests. The core tests run on a plain install (no
//! framework); the provider tests need the `laravel` feature:
//! `cargo test --features laravel`.
#![cfg(feature = "manipulate")]

#[cfg(feature = "laravel")]
use laravel::Application;
use rupirate_image::{Format, Image, ImageConfig, ImageManager, Position, WatermarkOptions};

#[cfg(feature = "laravel")]
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(rupirate_image::ImageServiceProvider);
        })
        .create()
}

#[cfg(feature = "laravel")]
#[laravel::test(app = create)]
async fn manager_is_registered_with_defaults(app: Application) {
    let manager = app.resolve::<ImageManager>().await;
    assert_eq!(manager.config().parsed_default_format(), Format::Png);
    assert_eq!(manager.config().clamped_jpeg_quality(), 90);
}

#[cfg(feature = "laravel")]
#[laravel::test(app = create)]
async fn manager_reads_and_encodes(app: Application) {
    let manager = app.resolve::<ImageManager>().await;
    let png = manager
        .solid(120, 80, [12, 34, 56])
        .encode(Format::Png)
        .unwrap();
    let image = manager.from_bytes(png).unwrap();
    assert_eq!(image.dimensions(), (120, 80));
    // The configured default format (PNG) is used.
    let encoded = manager.encode_default(&image).unwrap();
    assert_eq!(&encoded[1..4], b"PNG");
}

#[test]
fn fluent_chain_produces_a_thumbnail() {
    let thumbnail = Image::solid(800, 600, [200, 100, 50])
        .resize(400, 400)
        .grayscale()
        .encode(Format::Jpeg { quality: 80 })
        .unwrap();
    let decoded = Image::from_bytes(thumbnail).unwrap();
    assert_eq!(decoded.dimensions(), (400, 300));
    let pixel = decoded.pixel(10, 10);
    assert_eq!(pixel[0], pixel[1]);
}

#[test]
fn cover_and_watermark_compose() {
    let mark = Image::solid(30, 30, [0, 0, 255]);
    let image = Image::solid(300, 200, [255, 0, 0])
        .cover(100, 100)
        .watermark(&mark, WatermarkOptions::new().position(Position::Center));
    assert_eq!(image.dimensions(), (100, 100));
    assert_eq!(image.pixel(50, 50)[2], 255);
}

#[test]
fn config_reads_env() {
    let config = ImageConfig {
        default_format: "webp".to_string(),
        jpeg_quality: 42,
        ..Default::default()
    };
    assert_eq!(config.parsed_default_format(), Format::WebP);
    assert_eq!(config.clamped_jpeg_quality(), 42);
    assert_eq!(config.limits(), rupirate_image::Limits::default());
    assert_eq!(Format::from_name("JPG"), Some(Format::Jpeg { quality: 90 }));
    assert_eq!(
        Format::from_path("photo.jpeg"),
        Some(Format::Jpeg { quality: 90 })
    );
    assert_eq!(Format::from_name("avif"), Some(Format::Avif));
}

#[test]
fn save_and_open_round_trip() {
    let path = std::env::temp_dir().join(format!("rupirate-image-test-{}.png", std::process::id()));
    Image::solid(40, 30, [9, 8, 7]).save(&path).unwrap();
    let image = Image::open(&path).unwrap();
    assert_eq!(image.dimensions(), (40, 30));
    assert_eq!(image.pixel(0, 0)[0], 9);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn manager_limits_reject_over_limit_images() {
    let manager = ImageManager::new(Default::default());
    let png = manager
        .solid(100, 100, [1, 2, 3])
        .encode(Format::Png)
        .unwrap();
    let tight = rupirate_image::Limits {
        max_width: 50,
        max_height: 50,
        max_pixels: 2_500,
    };
    assert!(manager.from_bytes_with_limits(&png, tight).is_err());
    assert!(manager.from_bytes(&png).is_ok());
}

#[test]
fn manager_from_bytes_oriented_and_detects_format() {
    let manager = ImageManager::new(Default::default());
    let png = manager
        .solid(60, 40, [1, 2, 3])
        .encode(Format::Png)
        .unwrap();
    assert_eq!(Format::detect(&png), Some(Format::Png));
    assert_eq!(Image::dimensions_of(&png).unwrap(), (60, 40));
    assert_eq!(
        manager.from_bytes_oriented(&png).unwrap().dimensions(),
        (60, 40)
    );
    // TIFF and ICO round trip through the manager too.
    let tiff = manager
        .solid(20, 20, [4, 5, 6])
        .encode(Format::Tiff)
        .unwrap();
    assert_eq!(Format::detect(&tiff), Some(Format::Tiff));
    let ico = manager
        .solid(16, 16, [4, 5, 6])
        .encode(Format::Ico)
        .unwrap();
    assert_eq!(manager.from_bytes(ico).unwrap().dimensions(), (16, 16));
}

#[test]
fn unlimited_open_sniffs_content_not_the_extension() {
    // A PNG saved under a .jpg name: open_unlimited used to trust the
    // extension (image::open) and fail or misdecode; every open path
    // now sniffs the content.
    let dir = std::env::temp_dir().join(format!("rupirate-image-sniff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("actually-a-png.jpg");
    Image::solid(30, 20, [1, 2, 3])
        .save_as(&path, Format::Png)
        .unwrap();
    assert_eq!(Image::open(&path).unwrap().dimensions(), (30, 20));
    assert_eq!(Image::open_unlimited(&path).unwrap().dimensions(), (30, 20));
    assert_eq!(Image::open_oriented(&path).unwrap().dimensions(), (30, 20));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn new_operations_chain() {
    let image = Image::solid(200, 100, [200, 100, 50])
        .rotate(30.0)
        .trim(0)
        .hue(90)
        .saturation(1.5)
        .gamma(1.2)
        .colorize(10, 0, -10)
        .opacity(0.9)
        .flatten([255, 255, 255])
        .draw_rectangle(0, 0, 10, 10, [0, 0, 0]);
    assert!(image.width() > 0 && image.height() > 0);
    let uri = image.data_url(Format::Png).unwrap();
    assert!(uri.starts_with("data:image/png;base64,"));
}
