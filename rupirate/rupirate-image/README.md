# rupirate-image

[![crates.io](https://img.shields.io/crates/v/rupirate-image.svg)](https://crates.io/crates/rupirate-image)
[![downloads](https://img.shields.io/crates/d/rupirate-image.svg)](https://crates.io/crates/rupirate-image)
[![license](https://img.shields.io/crates/l/rupirate-image.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/LICENSE)
[![docs.rs](https://docs.rs/rupirate-image/badge.svg)](https://docs.rs/rupirate-image)

One image package for Rust: manipulate, optimize, draw text, and render Open Graph images, in one vocabulary. There is one `Format`, one `ImageError`, and one name for each operation. A plain install is framework-free manipulation. The framework integration is never a default feature, and every other capability is opt-in.

## Features

- Fluent, by-value manipulation: `open` and `from_bytes`, `resize`, `cover`, `thumbnail`, `pad`, and `pad_down`, strict `crop` plus `crop_clamped`, `crop_position`, and focal crops, watermarks with options, borders, arbitrary-angle `rotate`, trim, hue, saturation, gamma, colorize, opacity, flatten, shape drawing, sepia, and pixelate.
- Decodes PNG, JPEG, GIF, WebP, BMP, TIFF, ICO, and more; encodes seven formats. `Format` also names `Svg` and `Avif`, which are detectable and optimizable but not encodable from pixels.
- Decompression-bomb limits on every decode: 16384 px per side and 100 megapixels by default, checked from the header. EXIF orientation through `open_oriented` and `from_bytes_oriented`.
- File optimization with seven CLI tools (jpegoptim, pngquant, optipng, svgo, gifsicle, cwebp, avifenc with avifdec): content-based routing, missing binaries skipped and reported, per-tool timeouts, safe-output mode, and custom optimizers. Handles SVG, AVIF, and animated GIF, which manipulation cannot.
- Text rendering: load a font explicitly with a hard failure instead of a silent fallback, from bytes, or by system discovery; measure, wrap, and `draw_text` with kerning and coverage blending.
- Open Graph preset: 1200x630 title and subtitle images as PNG, JPEG, WebP, or SVG, over a colour or a darkened background image, with content-hash caching, meta tags, and, with `laravel`, the serving route and console commands.
- Atomic saves, save-in-place, and base64 data URLs. Re-encoding strips EXIF and ICC metadata. Format detection reads file content, not the file name.
- One typed `ImageError` for all of it, with no feature-gated variants.
- `ImageManager` service with configured defaults, registered by `ImageServiceProvider` under the `laravel` feature. `OgImageServiceProvider` is a separate provider: enabling `og` never silently adds a public route.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need). The `image` feature is manipulation with the Laravel Rust provider. The other features add one capability each:

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["image"] }
# Text rendering as well:
# rupirate = { version = "0.5.1", features = ["image_text"] }
# Open Graph preset as well (implies text):
# rupirate = { version = "0.5.1", features = ["image_og"] }
# Optimizer only, light: no manipulation, no Laravel Rust:
# rupirate = { version = "0.5.1", features = ["image_optimize"] }
```

```bash
# Or with cargo:
cargo add rupirate --features image
```

Examples use the facade paths (`rupirate::image::`). If you installed the crate directly, use `rupirate_image::` instead.

Or install the crate directly. A plain install is framework-free manipulation:

```toml
[dependencies]
rupirate-image = "0.5.1"
```

Each capability is a feature, and the feature choice sets the size of your dependency tree:

| Feature | What it adds | Crates in tree |
|---|---|---|
| `manipulate` (default) | The `Image` API, `ImageManager`, plain `ImageConfig`; the codec stack | ~87 |
| `optimize` | `optimize::OptimizerChain`: file optimization via external CLI tools | +0 on a plain install |
| `text` | `Font`, `TextAlign`, `Image::draw_text` (implies `manipulate`) | ~91 |
| `og` | `og::OgImage`: the Open Graph preset, framework-free (implies `text`) | ~104 |
| `laravel` | `ImageServiceProvider` and the environment-backed config section (implies `manipulate`) | ~341 |
| `og` + `laravel` | Plus `og::OgImageServiceProvider`: the `GET /og-image/{file}` route and `og-image:*` commands | ~346 |
| no features | `Format` and `ImageError` only | 7 |

Crate counts are unique crate names in `cargo tree`, including this crate. `optimize` does not imply `manipulate`, so an optimizer-only install stays light, but the spelling matters:

```toml
[dependencies]
# Optimizer only: ~8 crates, no codec stack.
rupirate-image = { version = "0.5.1", default-features = false, features = ["optimize"] }
```

**Warning:** `features = ["optimize"]` without `default-features = false` also enables the default `manipulate` feature and silently grows the tree from ~8 to ~87 crates. Cargo features are additive; nothing in the crate can prevent that combination, so check the spelling. Through the facade, `image_optimize` is already the light spelling.

Everything in a Laravel Rust application, direct install:

```toml
[dependencies]
rupirate-image = { version = "0.5.1", features = ["laravel", "og", "optimize"] }
```

With the `laravel` feature, register the providers you want:

```rust
use laravel::Application;
use rupirate::image::og::OgImageServiceProvider;
use rupirate::image::ImageServiceProvider;

fn register() {
    Application::configure().with_providers(|providers| {
        providers.add(ImageServiceProvider);
        // Only if you want the OG cache route and commands:
        providers.add(OgImageServiceProvider);
    });
}
```

There are no migrations. Install the optimizer binaries you need for the `optimize` feature (Debian and Ubuntu):

```bash
sudo apt-get install jpegoptim optipng pngquant gifsicle webp libavif-bin
npm install -g svgo
```

## Quick Start

Manipulation, with the default `manipulate` feature:

```rust
use rupirate::image::{Format, Image, ImageError};

fn thumbnail() -> Result<Vec<u8>, ImageError> {
    Image::open("photo.jpg")?
        .cover(800, 800)
        .grayscale()
        .encode(Format::Jpeg { quality: 85 })
}
```

Optimization, with the `optimize` feature. It is file-based and never decodes a pixel:

```rust
use rupirate::image::optimize::OptimizerChain;
use rupirate::image::ImageError;

fn optimize_upload() -> Result<u64, ImageError> {
    let report = OptimizerChain::new().optimize("uploads/photo.jpg")?;
    println!("skipped: {:?}", report.skipped);
    Ok(report.bytes_saved())
}
```

Text, with the `text` feature:

```rust
use rupirate::image::{Font, Image, ImageError};

fn headline() -> Result<Image, ImageError> {
    let font = Font::system()?;
    Ok(Image::solid(800, 400, [26, 26, 46])
        .draw_text("Hello", 40.0, 120.0, &font, 72.0, [255, 255, 255]))
}
```

Open Graph, with the `og` feature:

```rust
use rupirate::image::og::OgImage;
use rupirate::image::ImageError;
use std::path::PathBuf;

fn share_image() -> Result<(PathBuf, String), ImageError> {
    let og = OgImage::new()
        .title("How Counting Started")
        .subtitle("A story in six minutes");
    let path = og.generate_cached("storage/app/og-images")?;
    let tags = og.meta_tags("https://example.com");
    Ok((path, tags))
}
```

## Configuration

Manipulation (`ImageConfig`, read by the provider under `laravel`; a plain struct with the same defaults without it):

| Env var | Default | Description |
|---|---|---|
| `IMAGE_DEFAULT_FORMAT` | `png` | Format `ImageManager::encode_default` uses |
| `IMAGE_JPEG_QUALITY` | `90` | JPEG quality (1-100) for that default |
| `IMAGE_MAX_WIDTH` | `16384` | Largest width, in pixels, the manager reads |
| `IMAGE_MAX_HEIGHT` | `16384` | Largest height, in pixels, the manager reads |
| `IMAGE_MAX_PIXELS` | `100000000` | Largest pixel count the manager reads |

Open Graph (`OgImageConfig`, under `og`; environment-backed with `laravel`, a plain struct with the same defaults without it):

| Env var | Default | Description |
|---|---|---|
| `OG_IMAGE_WIDTH` / `OG_IMAGE_HEIGHT` | `1200` / `630` | Canvas size |
| `OG_IMAGE_BACKGROUND` | `#1a1a2e` | Background colour |
| `OG_IMAGE_TITLE_COLOR` / `OG_IMAGE_SUBTITLE_COLOR` | `#ffffff` / `#e0e0e0` | Text colours |
| `OG_IMAGE_FONT_PATH` | _(empty)_ | TTF font for raster rendering; empty auto-detects |
| `OG_IMAGE_TITLE_SIZE` / `OG_IMAGE_SUBTITLE_SIZE` | `72` / `36` | Font sizes |
| `OG_IMAGE_FORMAT` | `png` | `png`, `jpg`, `webp`, or `svg` |
| `OG_IMAGE_QUALITY` | `90` | JPEG quality (1-100) |
| `OG_IMAGE_CACHE_PATH` | `storage/app/og-images` | Cache directory |
| `OG_IMAGE_SERVE_ROUTE` | `true` | Serve `GET /og-image/{file}` |

The optimizer has no environment variables and no provider; configure the `OptimizerChain` in code.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/DOCUMENTATION.md) for the full guide: manipulation, formats, limits, optimization, text, Open Graph images, errors, migration tables, and the configuration and API references.

## Limitations

- Only the first frame of an animated GIF or WebP is decoded for manipulation; the optimizer handles animated files whole. WebP encodes losslessly, and quality only affects JPEG. ICO encodes only images up to 256x256. SVG and AVIF cannot be encoded from pixels.
- Re-encoding drops EXIF and colour-profile metadata.
- The optimizers are external binaries: you must install them, and the chain never optimizes without them. Missing binaries are skipped and reported.
- The OG preset renders title and subtitle text natively; it does not render arbitrary HTML the way a headless browser does. Raster rendering needs a TrueType font; SVG does not.
- Single font for OG title and subtitle; no per-weight font selection.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/LICENSE).
