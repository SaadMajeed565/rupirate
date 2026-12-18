# rupirate-image

One image package for Rust: manipulate, optimize, draw text, and render Open Graph images, in one vocabulary — one `Format`, one `ImageError`, one name for each operation.

Version 0.5.0 folds three crates into one. `rupirate-image-optimizer` is now the `optimize` feature, `rupirate-og-image` is now the `text` and `og` features, and the duplicate alias vocabulary that `rupirate-image` 0.4 carried from its own earlier merge is gone. If you are coming from any of those, [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/DOCUMENTATION.md) has a migration table for each.

**A plain install is framework-free manipulation.** The framework integration is never a default feature, and every other capability is opt-in:

| Feature | What it adds | Crates in tree* |
|---|---|---|
| `manipulate` (default) | The `Image` API, `ImageManager`, plain `ImageConfig`; the codec stack | ~87 |
| `optimize` | `optimize::OptimizerChain`: file optimization via external CLI tools | +0 on a plain install |
| `text` | `Font`, `TextAlign`, `Image::draw_text` | ~91 |
| `og` | `og::OgImage`: the Open Graph preset (rendering, SVG, cache, meta tags), framework-free | ~104 |
| `laravel` | `ImageServiceProvider` and the environment-backed config section | ~341 |
| `og` + `laravel` | Plus `og::OgImageServiceProvider`: the `GET /og-image/{file}` route and `og-image:*` commands | ~346 |

\* Unique crate names in `cargo tree`, including this crate. `optimize` does not imply `manipulate`, so an optimizer-only install stays light:

```toml
# Optimizer only: ~8 crates, no codec stack. The
# default-features = false is load-bearing — without it you also
# get the default manipulation stack (~87 crates).
rupirate-image = { version = "0.5", default-features = false, features = ["optimize"] }
```

## Features

- Fluent, by-value manipulation: `open`/`from_bytes`, `resize`/`cover`/`thumbnail`/`pad`/`pad_down`, strict `crop` plus `crop_clamped`/`crop_position`/focal crops, watermarks with options, borders, arbitrary-angle `rotate`, trim, hue, saturation, gamma, colorize, opacity, flatten, shape drawing, sepia, pixelate.
- Decodes PNG, JPEG, GIF, WebP, BMP, TIFF, ICO, and more; encodes seven formats. `Format` also names `Svg` and `Avif` (detectable and optimizable, not encodable — `encode` says so with `UnsupportedFormat`).
- Decompression-bomb limits on every decode: 16384 px per side, 100 megapixels by default, checked from the header. EXIF orientation via `open_oriented`/`from_bytes_oriented`.
- File optimization with seven CLI tools (jpegoptim, pngquant, optipng, svgo, gifsicle, cwebp, avifenc+avifdec): content-based routing, missing binaries skipped and reported, per-tool timeouts, safe-output mode, custom optimizers. Handles SVG, AVIF, and animated GIF, which manipulation cannot.
- Text rendering: load a font explicitly (hard failure, never a silent fallback), from bytes, or by system discovery; measure, wrap, and `draw_text` with kerning and coverage blending.
- Open Graph preset: 1200×630 title/subtitle images as PNG, JPEG, WebP, or SVG, over a colour or a darkened background image; content-hash caching with byte-compatible spec JSON and cache keys; meta tags; and, with `laravel`, the serving route and console commands. No headless browser.
- Atomic saves, save-in-place, base64 data URLs; re-encoding strips EXIF and ICC metadata. Format detection reads file content, not the file name.
- One typed `ImageError` for all of it, with no feature-gated variants.
- `ImageManager` service with configured defaults, registered by `ImageServiceProvider` under the `laravel` feature. `OgImageServiceProvider` is a separate provider: enabling `og` never silently adds a public route.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["image"] }
```

```bash
# Or with cargo:
cargo add rupirate --features image
```

Examples use the direct crate paths (`rupirate_image::`). Through the facade, manipulation lives at `rupirate::image::`.

```toml
# Or install the crate directly. A plain install is framework-free:
[dependencies]
rupirate-image = "0.5"
```

```toml
# Everything, in a Laravel Rust app:
[dependencies]
rupirate-image = { version = "0.5", features = ["laravel", "og", "optimize"] }
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-image = { path = "../rupirate-image" }
```

With the `laravel` feature, register the providers you want:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate_image::ImageServiceProvider);
    // Only if you want the OG cache route and commands:
    providers.add(rupirate_image::og::OgImageServiceProvider);
})
```

Install the optimizer binaries you need for the `optimize` feature (Debian/Ubuntu):

```sh
sudo apt-get install jpegoptim optipng pngquant gifsicle webp libavif-bin
npm install -g svgo
```

## Quick Start

Manipulation:

```rust
use rupirate_image::{Format, Image};

let bytes = Image::open("photo.jpg")?
    .cover(800, 800)
    .grayscale()
    .encode(Format::Jpeg { quality: 85 })?;
```

Optimization (file-based, never decodes a pixel):

```rust
use rupirate_image::optimize::OptimizerChain;

let report = OptimizerChain::new().optimize("uploads/photo.jpg")?;
println!("saved {} bytes", report.bytes_saved());
println!("skipped: {:?}", report.skipped);
```

Text:

```rust
use rupirate_image::{Font, Image};

let font = Font::system()?;
let image = Image::solid(800, 400, [26, 26, 46])
    .draw_text("Hello", 40.0, 120.0, &font, 72.0, [255, 255, 255]);
```

Open Graph:

```rust
use rupirate_image::og::OgImage;

let og = OgImage::new()
    .title("How Counting Started")
    .subtitle("A story in six minutes");
let path = og.generate_cached("storage/app/og-images")?;
let tags = og.meta_tags("https://example.com");
```

## Configuration

Manipulation (`ImageConfig`, read by the provider under `laravel`; a plain struct with the same defaults without it):

| Env var | Default | What it does |
|---|---|---|
| `IMAGE_DEFAULT_FORMAT` | `png` | Format `ImageManager::encode_default` uses |
| `IMAGE_JPEG_QUALITY` | `90` | JPEG quality (1-100) for that default |
| `IMAGE_MAX_WIDTH` | `16384` | Largest width, in pixels, the manager reads |
| `IMAGE_MAX_HEIGHT` | `16384` | Largest height, in pixels, the manager reads |
| `IMAGE_MAX_PIXELS` | `100000000` | Largest pixel count the manager reads |

Open Graph (`OgImageConfig`, same `OG_IMAGE_*` names and defaults as `rupirate-og-image`):

| Env var | Default | What it does |
|---|---|---|
| `OG_IMAGE_WIDTH` / `OG_IMAGE_HEIGHT` | `1200` / `630` | Canvas size |
| `OG_IMAGE_BACKGROUND` | `#1a1a2e` | Background colour |
| `OG_IMAGE_TITLE_COLOR` / `OG_IMAGE_SUBTITLE_COLOR` | `#ffffff` / `#e0e0e0` | Text colours |
| `OG_IMAGE_FONT_PATH` | auto-detect | TTF font for raster rendering |
| `OG_IMAGE_TITLE_SIZE` / `OG_IMAGE_SUBTITLE_SIZE` | `72` / `36` | Font sizes |
| `OG_IMAGE_FORMAT` | `png` | `png`, `jpg`, `webp`, or `svg` |
| `OG_IMAGE_QUALITY` | `90` | JPEG quality (1-100) |
| `OG_IMAGE_CACHE_PATH` | `storage/app/og-images` | Cache directory |
| `OG_IMAGE_SERVE_ROUTE` | `true` | Serve `GET /og-image/{file}` |

The optimizer has no environment variables and no provider; configure the `OptimizerChain` in code.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/DOCUMENTATION.md) for the full guide, including migration tables from `rupirate-image` 0.4, `rupirate-image-optimizer`, and `rupirate-og-image`.

## Limitations

- Only the first frame of an animated GIF or WebP is decoded for manipulation (the optimizer handles animated files whole). WebP encodes losslessly; quality only affects JPEG. ICO encodes only images up to 256x256. SVG and AVIF cannot be encoded from pixels.
- Re-encoding drops EXIF and colour-profile metadata.
- The optimizers are external binaries: you must install them, and the chain never optimizes without them.
- The OG preset renders title and subtitle text natively; it does not render arbitrary HTML the way a headless browser does. Raster rendering needs a TrueType font; SVG does not.
- Single font for OG title and subtitle; no per-weight font selection.

**Note:** `rupirate-image-manipulation` merged into this crate in 0.4.0, and `rupirate-image-optimizer` and `rupirate-og-image` merged in 0.5.0. The deprecated `rupirate-spatie-image` shim re-exports this crate for existing code.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/LICENSE).
