# rupirate-image

Image manipulation for Laravel Rust, in the shape of Intervention Image: read an image, chain operations on it, encode it. Pure processing, no routes, no database, no HTTP.

You use it to resize, crop, watermark, and re-encode images in a Laravel Rust app, or on its own with no app at all. It is inspired by Intervention Image and Spatie `spatie/image` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Intervention, Spatie, or Laravel.

## Features

- Fluent, by-value API: `read`, `resize`, `cover`, `crop`, `watermark`, `encode`.
- Decodes PNG, JPEG, GIF, WebP, BMP, TIFF, ICO, and more; encodes seven formats.
- Decompression-bomb limits on every read: 16384 px per side, 100 megapixels by default.
- EXIF orientation: `read_oriented` turns phone photos the right way up.
- Watermarks with position, padding, and opacity; focal-point crops; sepia, pixelate, borders, and padding.
- `ImageManager` service with configured defaults, registered by `ImageServiceProvider`.
- Format detection from file content, not from the file name.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["image"] }
```

```bash
# Or with cargo:
cargo add rupirate --features image
```

Examples use the facade paths (`rupirate::image::`). If you installed the crate directly, use `rupirate_image::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-image = "0.2.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-image = { path = "../rupirate-image" }
```

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::image::ImageServiceProvider);
})
```

The provider registers an `ImageManager` singleton. You can also use `Image` directly with no setup at all.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::image::{Format, Image};

// Fluent, by value: every operation returns the image.
let bytes = Image::open("photo.jpg")?
    .cover(800, 800)
    .grayscale()
    .encode(Format::Jpeg { quality: 85 })?;
```

Or through the manager, which applies the app's configured defaults:

```rust
use laravel::container::Inject;
use rupirate::image::ImageManager;

let manager: Inject<ImageManager> = ...;
let thumbnail = manager.read(bytes)?.thumbnail(400, 400);
let png = manager.encode(&thumbnail, None)?; // None: configured default format
```

## Configuration

| Env var | Default | What it does |
|---|---|---|
| `IMAGE_DEFAULT_FORMAT` | `png` | Format `ImageManager::encode` uses when none is given |
| `IMAGE_JPEG_QUALITY` | `90` | JPEG quality (1-100) for that default |
| `IMAGE_MAX_WIDTH` | `16384` | Largest width, in pixels, the manager reads |
| `IMAGE_MAX_HEIGHT` | `16384` | Largest height, in pixels, the manager reads |
| `IMAGE_MAX_PIXELS` | `100000000` | Largest pixel count the manager reads |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/DOCUMENTATION.md) for the full guide.

## Limitations

- Only the first frame of an animated GIF or WebP is decoded.
- WebP encodes losslessly; the quality setting only affects JPEG.
- ICO encodes only images up to 256x256.
- Re-encoding drops EXIF and colour-profile metadata.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/LICENSE).
