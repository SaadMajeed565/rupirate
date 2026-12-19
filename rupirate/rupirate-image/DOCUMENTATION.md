# rupirate-image

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Manipulation](#manipulation)
  - [Reading Images](#reading-images)
  - [Creating Images](#creating-images)
  - [Resizing](#resizing)
  - [Cropping](#cropping)
  - [Padding and Borders](#padding-and-borders)
  - [Rotating and Flipping](#rotating-and-flipping)
  - [Colour, Tone, and Effects](#colour-tone-and-effects)
  - [Watermarks](#watermarks)
  - [Encoding and Saving](#encoding-and-saving)
- [Formats](#formats)
- [Limits and Untrusted Input](#limits-and-untrusted-input)
- [The Manager and Configuration](#the-manager-and-configuration)
- [Optimization](#optimization)
- [Text](#text)
- [Open Graph Images](#open-graph-images)
  - [The Builder](#the-builder)
  - [Rendering](#rendering)
  - [Caching, URLs, and Meta Tags](#caching-urls-and-meta-tags)
  - [Open Graph Configuration](#open-graph-configuration)
  - [Provider, Route, and Commands](#provider-route-and-commands)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Image](#image)
  - [Optimizer Chain](#optimizer-chain)
  - [Open Graph Preset](#open-graph-preset)
- [Limitations](#limitations)
- [Migration from rupirate-image 0.4](#migration-from-rupirate-image-04)
- [Migration from rupirate-image-optimizer](#migration-from-rupirate-image-optimizer)
- [Migration from rupirate-og-image](#migration-from-rupirate-og-image)
- [License](#license)

## Introduction

`rupirate-image` is one image package: manipulate, optimize, draw text, and render Open Graph images, in one vocabulary. There is one `Format` (including `Svg` and `Avif`), one `ImageError` with no feature-gated variants, and one name for each operation. JPEG quality lives only in `Format::Jpeg { quality }`. The framework integration is never a default feature.

The pieces are separate modules, one per capability. Manipulation is the `Image` API in `src/core.rs` with transforms in `src/transform.rs`, effects in `src/effects.rs`, and encoding in `src/encode.rs`. Optimization is `optimize::OptimizerChain` in `src/optimize.rs`, file-based through external CLI tools. Text is `Font`, `TextAlign`, and `Image::draw_text` in `src/text.rs`. The Open Graph preset is `og::OgImage` in `src/og.rs`, built on the text primitive. `ImageManager` in `src/manager.rs` applies configured defaults, and the providers live in `src/provider.rs` and `src/og/provider.rs`.

This guide uses one example throughout: a story site publishing "How Counting Started". An uploaded photo becomes an 800x800 thumbnail, the upload itself is optimized in place, a headline is drawn on a banner, and the story gets a 1200x630 Open Graph share image with meta tags. Each capability is an opt-in feature, and each section names the feature it needs.

Examples use the facade paths (`rupirate::image::`). If you installed the crate directly, swap the prefix for `rupirate_image::` and every example works unchanged.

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

Or install the crate directly. A plain install is framework-free manipulation:

```toml
[dependencies]
rupirate-image = "0.5.1"
```

Each capability is a Cargo feature, and the feature choice sets the size of your dependency tree:

| Feature | What it adds | Crates in tree |
|---|---|---|
| `manipulate` (default) | The `Image` API, `ImageManager`, plain `ImageConfig`; the codec stack | ~87 |
| `optimize` | `optimize::OptimizerChain`: file optimization via CLI tools | +0 on a plain install |
| `text` | `Font`, `TextAlign`, `Image::draw_text` (implies `manipulate`) | ~91 |
| `og` | `og::OgImage` preset: rendering, SVG, cache, meta tags (implies `text`) | ~104 |
| `laravel` | `ImageServiceProvider`, environment-backed config (implies `manipulate`) | ~341 |
| `og` + `laravel` | Plus `og::OgImageServiceProvider`: route and commands | ~346 |
| no features | `Format` and `ImageError` only | 7 |

Crate counts are unique crate names in `cargo tree --edges normal`, including this crate.

`optimize` does not imply `manipulate`. An optimizer-only install stays light, but the spelling matters:

```toml
[dependencies]
# Optimizer only: ~8 crates, no codec stack.
rupirate-image = { version = "0.5.1", default-features = false, features = ["optimize"] }
```

**Warning:** `features = ["optimize"]` without `default-features = false` also enables the default `manipulate` feature and silently grows the tree from ~8 to ~87 crates. Cargo features are additive; nothing in the crate can prevent that combination, so check the spelling when you migrate. Adding `optimize` to an existing manipulation install, by contrast, adds zero crates. Through the facade, `image_optimize` is already the light spelling: it does not imply the `image` feature, so it carries no manipulation and no Laravel Rust.

`laravel` does not imply `optimize`, `text`, or `og`, and `og` does not imply `laravel`: the OG preset renders, caches, and produces meta tags framework-free. The serving shell (provider, route, commands) exists only under `og` plus `laravel`, and `OgImageServiceProvider` is separate from `ImageServiceProvider`, so enabling `og` never silently adds a public route.

Everything in a Laravel Rust application, direct install:

```toml
[dependencies]
rupirate-image = { version = "0.5.1", features = ["laravel", "og", "optimize"] }
```

With the `laravel` feature, register the providers you want. There are no migrations:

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

`ImageServiceProvider` registers `ImageManager` as a singleton built from the `ImageConfig` environment section. `OgImageServiceProvider` registers `OgImage` and `OgImageConfig` singletons, the cache route, and the `og-image:*` commands.

## Getting Started

The story photo arrives as an upload. With the default `manipulate` feature, open it, cover-crop it to the thumbnail box, and encode it as JPEG:

```rust
use rupirate::image::{Format, Image, ImageError};

fn story_thumbnail() -> Result<Vec<u8>, ImageError> {
    Image::open("uploads/photo.jpg")?
        .cover(800, 800)
        .grayscale()
        .encode(Format::Jpeg { quality: 85 })
}
```

Operations are fluent and by value: each returns the image, so chains read top to bottom. Decoding sniffs the content, not the file name, and every decode goes through the decompression-bomb limits first.

The same upload, optimized in place with the `optimize` feature, never decodes a pixel:

```rust
use rupirate::image::optimize::OptimizerChain;
use rupirate::image::ImageError;

fn optimize_upload() -> Result<u64, ImageError> {
    let report = OptimizerChain::new().optimize("uploads/photo.jpg")?;
    println!("skipped: {:?}", report.skipped);
    Ok(report.bytes_saved())
}
```

And the share image, with the `og` feature, renders and caches itself under its content hash:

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

The sections below cover each capability in full: manipulation first, then formats and limits, the manager, optimization, text, and the Open Graph preset.

## Manipulation

Everything in this section needs the `manipulate` feature (the default), and it lives in `src/core.rs`, `src/transform.rs`, `src/effects.rs`, `src/watermark.rs`, and `src/encode.rs`. Operations are fluent and by value: each returns the image, so chains read top to bottom. The story thumbnail from Getting Started is the shape of every chain:

```rust
use rupirate::image::{Format, Image, ImageError};

fn story_thumbnail() -> Result<Vec<u8>, ImageError> {
    Image::open("uploads/photo.jpg")?
        .cover(800, 800)
        .grayscale()
        .encode(Format::Jpeg { quality: 85 })
}
```

### Reading Images

- `Image::open(path)` / `Image::from_bytes(bytes)` decode under the default limits. `bytes` is `impl AsRef<[u8]>`, so `&[u8]`, `Vec<u8>`, and `&Vec<u8>` all work.
- `open_with_limits` / `from_bytes_with_limits` take explicit `Limits`; `open_unlimited` / `from_bytes_unlimited` skip the header check (only for trusted input).
- `open_oriented` / `from_bytes_oriented` also apply the EXIF orientation, turning phone photos the right way up. `Orientation::from_bytes(bytes)` reads the tag without decoding, and `image.orient(orientation)` applies one manually.
- `Image::dimensions_of(bytes)` reads the header size without decoding.
- Decoding sniffs the content, not the file name: a PNG saved as `.jpg` still opens.

### Creating Images

`Image::new(w, h)` is blank black, `Image::solid(w, h, [r, g, b])` is a colour. Both clamp to the default limits; `new_with_limits` / `solid_with_limits` take explicit limits, and `try_new` / `try_solid` error instead of clamping. `Image::from_dynamic` / `inner` / `into_inner` are the escape hatch to the underlying `image` crate type, and `pixel(x, y)` / `try_pixel` read single pixels.

### Resizing

| Verb | Behaviour |
|---|---|
| `resize(w, h)` | Contain: fit inside the box, keep aspect, may enlarge |
| `thumbnail(w, h)` | Contain, never enlarge |
| `resize_exact(w, h)` | Stretch to the exact box |
| `cover(w, h)` | Crop to fill the exact box, no stretching |
| `cover_down(w, h)` | Cover, never enlarge |
| `pad(w, h, rgb)` | Contain (may enlarge), pad the rest with colour to the exact box |
| `pad_down(w, h, rgb)` | Pad without enlarging the image itself |
| `resize_width(w)` / `resize_height(h)` | One side named, aspect kept |
| `scale(factor)` | Multiply both sides |

Targets over the default limits are clamped down. The cover-style operations crop the source first and resize the crop, so no intermediate larger than the source or target is allocated.

### Cropping

- `crop(x, y, w, h)` is strict and returns a `Result`: a rectangle past an edge or with a zero side is an `InvalidArgument` error.
- `crop_clamped(x, y, w, h)` clamps to the edge instead.
- `crop_position(w, h, Position)` anchors the window at one of nine positions.
- `focal_crop(w, h, fx, fy)` keeps a focal point (0.0 to 1.0) as close to the centre as the edges allow; `focal_crop_zoom` adds a zoom factor.

### Padding and Borders

`pad` / `pad_down` are above. `border(size, BorderType, rgb)` adds a frame: `BorderType::Expand` grows the canvas, `Shrink` draws inside the current size, `Overlay` draws over the edge.

### Rotating and Flipping

`rotate90` / `rotate180` / `rotate270` are exact quarter turns. `rotate(degrees)` turns clockwise by any finite angle, growing the canvas; `rotate_on(degrees, Option<rgb>)` names the fill colour for the exposed corners. `flip_horizontal` / `flip_vertical` mirror.

### Colour, Tone, and Effects

`grayscale`, `invert`, `sepia`, `brightness`, `contrast`, `gamma`, `colorize`, `hue`, `saturation`, `opacity`, `flatten(rgb)` (alpha over a colour), `fill(rgb)`, `blur(sigma)`, `sharpen(sigma, threshold)`, `pixelate(block)`, `trim(tolerance)`, and shape drawing: `draw_rectangle`, `draw_circle`, `draw_line`, `draw_pixel`. With the `text` feature, `draw_text` joins them (see [Text](#text)).

### Watermarks

```rust
use rupirate::image::{Image, ImageError, Position, WatermarkOptions};

fn watermarked() -> Result<Image, ImageError> {
    let logo = Image::open("uploads/logo.png")?;
    Ok(Image::open("uploads/photo.jpg")?.watermark(
        &logo,
        WatermarkOptions::new()
            .position(Position::BottomRight)
            .padding(24)
            .opacity(0.8),
    ))
}
```

`WatermarkOptions` carries position (nine `Position` values), padding (uniform or per-axis), opacity, and an optional mark size. `watermark_at(mark, x, y, opacity)` is the exact-coordinate form.

### Encoding and Saving

- `encode(format)` returns bytes. JPEG quality is `Format::Jpeg { quality }`; there is no stateful quality/format/background on the chain.
- `encode_base64(format)` and `data_url(format)` return text forms.
- `save(path)` infers the format from the extension (JPEG at quality 90) and writes atomically. A path with no usable extension, or `.svg` / `.avif`, which cannot be encoded from pixels, is an `UnsupportedFormat` error; use `save_as(path, format)` to name the format explicitly.
- `save_in_place()` writes back to the path the image was opened from; `source_path()` reports it.
- Re-encoding strips EXIF and ICC metadata.

## Formats

`Format` is the one format vocabulary for manipulation, optimization, and the OG preset:

The variants are `Png`, `Jpeg { quality }`, `Gif`, `WebP`, `Bmp`, `Tiff`, `Ico`, `Svg`, and `Avif`:

```rust
use rupirate::image::Format;

fn format_facts() {
    let jpeg = Format::Jpeg { quality: 85 };
    assert!(jpeg.is_encodable());
    assert!(jpeg.is_optimizable());
    assert!(!jpeg.is_vector());
    assert_eq!(jpeg.extension(), "jpg");
    assert_eq!(Format::from_name("jpg"), Some(Format::Jpeg { quality: 90 }));
    assert!(!Format::Svg.is_encodable());
    assert!(Format::Svg.is_vector());
}
```

It is `#[non_exhaustive]`: match with a wildcard arm. The predicates state what each stage can do:

- `is_encodable()`: false only for `Svg` and `Avif`. `Image::encode` returns `UnsupportedFormat` for those; they are vector/optimizer formats, not pixel formats.
- `is_optimizable()`: JPEG, PNG, GIF, SVG, WebP, AVIF (the formats with optimizer tools). BMP, TIFF, and ICO are not optimizable.
- `is_vector()`: `Svg` only.

Helpers: `from_name("jpg")` (dot/case/space tolerant, JPEG at quality 90), `from_path(path)`, `extension()` / `extensions()`, `mime_type()`, `quality()` / `with_quality(q)` (clamped 1-100, no-op for non-JPEG), `Display` / `FromStr`.

`Format::detect(bytes)` sniffs magic bytes (including SVG text and AVIF brands) and validates BMP headers; a detected JPEG reports quality 90, because detection cannot read the quality it was encoded with. `Format::detect_path(path)` sniffs a file, falling back to the `.svg` extension, and errors `UnsupportedFormat` when nothing matches.

## Limits and Untrusted Input

Every decode goes through `Limits` first: 16384 px per side and 100 megapixels by default (`Limits::default()`), checked from the header before any decoder allocates a pixel buffer, so a decompression bomb fails cheaply as `ImageError::TooLarge`. `Limits::new(max_width, max_height, max_pixels)` and the `with_max_*` builders set explicit caps. EXIF orientation is read by a small bounds-checked parser; truncated or hostile segments return `None`, never a panic.

## The Manager and Configuration

`ImageManager` applies configured defaults. It constructs images (`open*`, `from_bytes*` including `from_bytes_with_limits` and `from_bytes_oriented`, `create`, `solid`), encodes with the configured default (`encode_default`) or a named format (`encode_as`), and saves (`save`, `save_as`). Under the `laravel` feature, `ImageServiceProvider` registers it as a singleton; without the feature, build one from a plain `ImageConfig`:

```rust
use rupirate::image::{ImageConfig, ImageError, ImageManager};

fn manager_thumbnail() -> Result<Vec<u8>, ImageError> {
    let manager = ImageManager::new(ImageConfig::default());
    let image = manager.open("uploads/photo.jpg")?.cover(800, 800);
    manager.encode_default(&image)
}
```

`ImageConfig::parsed_default_format()` is the encodable default format, falling back to PNG. `try_default_format()` returns `None` for an unknown or non-encodable value, for startup validation. `clamped_jpeg_quality()` clamps the quality to 1-100, and `limits()` is the decode limits the config describes. A limit value of 0 turns that cap off.

| Env var | Default | Description |
|---|---|---|
| `IMAGE_DEFAULT_FORMAT` | `png` | Format `encode_default` uses. An encodable format only: `svg`/`avif`/unknown fall back to PNG |
| `IMAGE_JPEG_QUALITY` | `90` | JPEG quality (1-100) for that default |
| `IMAGE_MAX_WIDTH` | `16384` | Largest width, in pixels, the manager reads |
| `IMAGE_MAX_HEIGHT` | `16384` | Largest height, in pixels, the manager reads |
| `IMAGE_MAX_PIXELS` | `100000000` | Largest pixel count the manager reads |

## Optimization

The `optimize` feature is file-based: the chain never decodes a pixel, so it handles formats manipulation cannot touch (SVG, AVIF, animated GIF) and an optimize-only install carries no codec stack. There is deliberately no pixel-level `Image::optimize()`; shrinking a file is a different stage from encoding one.

Install the binaries you need (Debian/Ubuntu):

```sh
sudo apt-get install jpegoptim optipng pngquant gifsicle webp libavif-bin
npm install -g svgo
```

```rust
use rupirate::image::optimize::OptimizerChain;
use rupirate::image::ImageError;

fn optimize_story_photo() -> Result<u64, ImageError> {
    let report = OptimizerChain::new().optimize("uploads/photo.jpg")?;
    println!("saved {} bytes", report.bytes_saved());
    println!("skipped: {:?}", report.skipped);
    println!("failed: {:?}", report.failed);

    // Keep the original and write the result elsewhere.
    let copied = OptimizerChain::new()
        .optimize_to("uploads/photo.jpg", "uploads/photo-small.jpg")?;
    println!("copied status: {:?}", copied.status);

    // Publish only a smaller, error-free result.
    let safe = OptimizerChain::new()
        .safe_output(true)
        .optimize("uploads/photo.jpg")?;
    println!("status: {:?}, saved {} bytes", safe.status, safe.bytes_saved());
    Ok(report.bytes_saved())
}
```

`OptimizerChain::new()` builds the default chain with all seven tools and their default options: jpegoptim, pngquant, optipng, svgo, gifsicle, cwebp, and avifenc (with avifdec). The chain detects the format from the file contents (SVG falls back to the extension), so a JPEG saved as `.png` is still optimized as a JPEG, and runs the tools that handle that format. Routing by extension (`optimizers_for`) uses a narrower allowlist, jpg/jpeg/png/gif/svg/webp/avif only, so BMP/TIFF/ICO files are `UnsupportedFormat`, never silently claimed.

Semantics to know:

- **Missing binaries are skipped and reported** in `report.skipped`, not fatal: partial installs work. AVIF needs both `avifdec` and `avifenc`; if either is missing, AVIF files are skipped.
- **Failures are logged and the chain continues** by default, recorded in `report.failed`. `throws(true)` aborts on the first failure; `on_error(handler)` decides per failure.
- **Per-tool timeout** is 60 seconds by default (`set_timeout`), so a hung tool cannot block you forever; a timeout is `ImageError::OptimizerTimeout` and the process is killed.
- **Safe output** (`safe_output(true)`) optimizes a working copy and publishes only a smaller, error-free result; `report.status` says whether anything was written. Without it, a failure can leave a partial or larger file behind.
- **Quality defaults differ by stage on purpose.** Encoding a JPEG defaults to quality 90 (`Format::Jpeg`); the optimizer tools keep their tool defaults (JPEG 85, PNG 85, WebP 90, AVIF cq-level 23). `OptimizerChain::with_quality(q)` / `set_quality(q)` rewrites the tool arguments (jpegoptim `-m`, pngquant `--quality`, cwebp `-q`, avifenc cq-level).
- **Custom chains:** `OptimizerChain::empty()`, `add_optimizer(Optimizer::new(name, binary).with_args(...).for_formats(...))`, `set_options(tool, ...)`, `set_binary_path(dir)`, and per-tool binary setters (`jpegoptim(path)`, `pngquant(path)`, and the rest). `Tool::all()`, `Tool::from_name`, `Tool::formats()` (JPEG reported at quality 90; quality is ignored when matching), and `Tool::default_options()` describe the built-ins. SVGO ships with no default options: it runs with the tool's own defaults, so its output follows your installed SVGO version.
- The chain runs external processes: that is a deployment surface. Binaries are resolved from `PATH` or the paths you set, arguments are passed without a shell, and temp files are created `0600`.

There are no environment variables, no config section, and no service provider for the optimizer; configure the chain in code.

## Text

The `text` feature is the generic primitive behind the OG preset, usable on its own.

```rust
use rupirate::image::{Font, Image, ImageError};

fn headline() -> Result<Image, ImageError> {
    let font = Font::system()?;
    Ok(Image::solid(800, 400, [26, 26, 46])
        .draw_text("Hello", 40.0, 120.0, &font, 72.0, [255, 255, 255]))
}
```

- `Font::load(path)` loads an explicit font file. An explicitly configured font is a promise, not a hint: unreadable, unparsable, or over the 16MiB cap is a loud error (`FontUnreadable`, `InvalidFont`, `FontTooLarge`), never a silent fallback to a different font. Paths containing `..` or NUL are `InvalidPath`.
- `Font::from_bytes(bytes)` loads from memory under the same cap.
- `Font::system()` discovers a system font (DejaVu Sans on Linux, Helvetica on macOS, Arial on Windows), skipping unreadable candidates; `Font::system_candidates()` lists the locations tried. No usable font is `FontNotFound`.
- `font.measure(text, size)`, `font.wrap(text, size, max_width)`, `font.line_height(size)`, and `font.ascent(size)` give layout metrics. Sizes are sanitized to 8-512px everywhere (non-finite falls back to 8), so a hostile size from config cannot panic the glyph rasterizer.
- `Image::draw_text(text, x, baseline_y, font, size, rgb)` draws one line with kerning and coverage blending; parts outside the image are clipped. An RGB8 image stays RGB8; any other image becomes RGBA8 with alpha blended toward opaque where glyphs land. A line whose top is at `y` draws at baseline `y + font.ascent(size)`.
- `TextAlign::{Left, Center, Right}` with `from_name` (`left`, `center`/`centre`, `right`, case-insensitive) is the one alignment vocabulary.

## Open Graph Images

The `og` feature is the preset: a 1200x630 (by default) social-share image with a title and an optional subtitle, over a solid colour or a darkened background image, as PNG, JPEG, WebP, or SVG. Rendering, caching, and meta tags work framework-free; the serving shell additionally needs `laravel`.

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

### The Builder

Defaults: 1200x630, background `#1a1a2e`, title white, subtitle `#e0e0e0`, 72/36px text, padding 96, PNG, align centre. Setters: `title`, `subtitle`, `width`/`height`/`size` (clamped 1-4096), `background`/`title_color`/`subtitle_color` (hex `#rrggbb` or `#rgb`, returning `Result`), `font(path)`, `title_size`/`subtitle_size` (sanitized 8-512), `background_image(path)`, `format(Format)`, `align(TextAlign)`, `padding`. Getters keep the `get_` prefix because the bare names are setters: `get_title`, `get_subtitle`, `get_width`, `get_height`, `get_format`, `get_align`. JPEG quality lives only in `Format::Jpeg { quality }`, set through `format(...)`.

`OgImage::from_config(&OgImageConfig)` builds from config (bad colours fall back to defaults instead of failing startup). `spec()` / `OgImage::from_spec(&spec)` round-trip the serializable form.

### Rendering

- `render()` renders the configured format; `render_as(format)` a named one; `to_svg()` returns SVG text (no font needed; text is XML-escaped, a background image is embedded as a PNG data URI).
- Only PNG, JPEG, WebP, and SVG render. A configured GIF/BMP/TIFF/ICO/AVIF fails at render time with `UnsupportedFormat`.
- Raster rendering needs a TrueType font: the explicit `font(path)` (hard failure, see [Text](#text)) or system discovery.
- A background image is cover-fitted, flattened over black (transparent areas become black, not their stored RGB), and darkened by a factor of 0.45 so the title stays readable. Decode caps: 8192px per side and 16,777,216 pixels; over-cap backgrounds are `TooLarge`, unreadable ones `Unreadable`. Cover rounding differs slightly from `rupirate-og-image` 0.3 (the unified `cover` rounds where the old code took a ceiling), so background pixels may shift by a 1px crop. Clear the cache after upgrading if exact pixels matter.
- Title/subtitle are capped at 4096 characters (`TextTooLong`); paths containing `..` or NUL are `InvalidPath`.
- `save(path)` creates parent directories and returns the path. The extension names the format only when it is `png`, `jpg`, `jpeg`, `webp`, or `svg` (JPEG uses the configured format's quality, or 90); any other extension (`gif`, `bmp`, none) writes the configured format. This allowlist is narrower than `Format::from_path` on purpose.

### Caching, URLs, and Meta Tags

`cache_key()` is a SHA-256 over the spec JSON and, when a background image is set, its file contents (or its path when unreadable). Spec JSON field names, order, and shape are byte-compatible with `rupirate-og-image` 0.3: `format` serializes as `"Png"`/`"Jpeg"`/`"WebP"`/`"Svg"`, `quality` is its own field, `align` as `"Left"`/`"Center"`/`"Right"`, so old spec files parse, cache keys are byte-identical, and cached files and URLs keep working. One exception: a spec with a non-JPEG format and quality other than 90 (reachable through the old `quality()` on PNG) re-emits quality 90 after a round-trip, changing its key; the old entry is orphaned and regenerated under the new key.

`cache_file_name()` is `<cache_key>.<ext>`. `generate_cached(dir)` writes the image there if missing, with a `<hash>.json` spec sidecar the route regenerates from; the spec is written first and removed again when rendering fails. `image_url(base_url)` is `{base}/og-image/{hash}.{ext}`. `meta_tags(base_url)` emits the `og:image`, `twitter:image`, and `twitter:card` tags; `meta_tags_for(url)` does the same for an image produced elsewhere, for example an HTML screenshot from `rupirate-browsershot`. There is no browsershot dependency or HTML renderer here; headless-browser rendering is deliberately not part of the preset.

### Open Graph Configuration

`OgImageConfig` carries the `OG_IMAGE_*` names and defaults below. With `laravel` it is an environment-backed section; without, a plain struct with the same defaults. `output_format()` parses the preset's allowlist (lowercase `png`/`jpg`/`jpeg`/`webp`/`svg`, JPEG folding in the clamped `jpeg_quality()`, anything else, including `gif`, falling back to PNG).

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

### Provider, Route, and Commands

`OgImageServiceProvider` is separate from `ImageServiceProvider`: register it only if you want the serving shell. It registers `OgImage` (from config) and `OgImageConfig` singletons, the route (unless `OG_IMAGE_SERVE_ROUTE` is false), and the commands.

- `GET /og-image/{file}` serves `<sha256>.<ext>` cache files only (64 lowercase hex digits; `png`/`jpg`/`jpeg`/`webp`/`svg`; `.gif`, `.json`, uppercase, and traversal 404), with a one-year immutable cache header and a 64MiB serve cap. A missing image is regenerated lazily from its `<hash>.json` spec; with no spec, the route 404s.
- `og-image:generate "Title" [--subtitle TEXT] [--output PATH] [--background COLOR] [--background-image PATH] [--svg] [--format png|jpg|webp|svg] [--quality N] [--width N] [--height N] [--align left|center|right] [--cached]`. `--format gif` is an error. `--quality` folds into a JPEG format and is dropped otherwise, so `--quality 80 --output og.jpg` on a PNG-configured preset writes JPEG quality 90 (the old code used the set quality); spell it `--format jpg --quality 80`.
- `og-image:clear` removes only the package's own cache files (`<sha256>.<ext>` images and `<sha256>.json` specs); anything else in the directory is left alone.

## Errors

One `ImageError` for every feature, `#[non_exhaustive]`, with no feature-gated variants. Match with a wildcard arm, and the same match compiles in every feature combination:

- `Unreadable { path, source }`, `Unwritable { path, source }`, `Encoding { format, source }`: `source` is a boxed error (`Box<dyn Error + Send + Sync>`), so the enum needs no codec dependency in an optimize-only install.
- `UnsupportedFormat(String)`, `InvalidArgument(String)`, `TooLarge { width, height }`, `Io(io::Error)`.
- Optimizer: `BinaryNotFound`, `OptimizerFailed { binary, status, stderr }`, `OptimizerTimeout { binary, timeout }`, `InvalidQuality(u8)`.
- Text/OG: `InvalidColor(String)`, `FontNotFound`, `InvalidFont`, `FontUnreadable { path, message }`, `FontTooLarge(usize)`, `TextTooLong(usize)`, `InvalidPath(String)`, `InvalidCacheEntry(String)`.

## Configuration

There is no config file to publish. With the `laravel` feature, `ImageConfig` and `OgImageConfig` are environment-backed sections the providers discover; applications override them in `src/config/` like any other section. Without the feature, both are plain structs with the same defaults. The optimizer has no environment variables and no provider; configure the `OptimizerChain` in code.

Manipulation (`ImageConfig`, in `src/config.rs`):

| Env var | Default | Description |
|---|---|---|
| `IMAGE_DEFAULT_FORMAT` | `png` | Format `encode_default` uses. An encodable format only: `svg`, `avif`, and unknown values fall back to PNG |
| `IMAGE_JPEG_QUALITY` | `90` | JPEG quality (1-100) for that default |
| `IMAGE_MAX_WIDTH` | `16384` | Largest width, in pixels, the manager reads. `0` turns the cap off |
| `IMAGE_MAX_HEIGHT` | `16384` | Largest height, in pixels, the manager reads. `0` turns the cap off |
| `IMAGE_MAX_PIXELS` | `100000000` | Largest pixel count the manager reads. `0` turns the cap off |

Open Graph (`OgImageConfig`, in `src/og/config.rs`, under the `og` feature):

| Env var | Default | Description |
|---|---|---|
| `OG_IMAGE_WIDTH` | `1200` | Canvas width |
| `OG_IMAGE_HEIGHT` | `630` | Canvas height |
| `OG_IMAGE_BACKGROUND` | `#1a1a2e` | Background colour |
| `OG_IMAGE_TITLE_COLOR` | `#ffffff` | Title colour |
| `OG_IMAGE_SUBTITLE_COLOR` | `#e0e0e0` | Subtitle colour |
| `OG_IMAGE_FONT_PATH` | _(empty)_ | TTF font for raster rendering; empty auto-detects |
| `OG_IMAGE_TITLE_SIZE` | `72` | Title font size |
| `OG_IMAGE_SUBTITLE_SIZE` | `36` | Subtitle font size |
| `OG_IMAGE_FORMAT` | `png` | `png`, `jpg`, `webp`, or `svg` |
| `OG_IMAGE_QUALITY` | `90` | JPEG quality (1-100) |
| `OG_IMAGE_CACHE_PATH` | `storage/app/og-images` | Cache directory |
| `OG_IMAGE_SERVE_ROUTE` | `true` | Serve `GET /og-image/{file}` (with `laravel`) |

## API Reference

### Image

| Area | Methods |
|---|---|
| Reading | `open`, `open_with_limits`, `open_unlimited`, `open_oriented`, `from_bytes`, `from_bytes_with_limits`, `from_bytes_unlimited`, `from_bytes_oriented`, `dimensions_of` |
| Creating | `new`, `solid`, `new_with_limits`, `solid_with_limits`, `try_new`, `try_solid`, `from_dynamic`, `inner`, `into_inner`, `pixel`, `try_pixel` |
| Resizing | `resize`, `thumbnail`, `resize_exact`, `cover`, `cover_down`, `pad`, `pad_down`, `resize_width`, `resize_height`, `scale` |
| Cropping | `crop`, `crop_clamped`, `crop_position`, `focal_crop`, `focal_crop_zoom` |
| Transform | `border`, `rotate90`, `rotate180`, `rotate270`, `rotate`, `rotate_on`, `flip_horizontal`, `flip_vertical`, `orient` |
| Effects | `grayscale`, `invert`, `sepia`, `brightness`, `contrast`, `gamma`, `colorize`, `hue`, `saturation`, `opacity`, `flatten`, `fill`, `blur`, `sharpen`, `pixelate`, `trim`, `draw_rectangle`, `draw_circle`, `draw_line`, `draw_pixel`, `draw_text` (the `text` feature) |
| Watermark | `watermark(mark, WatermarkOptions)`, `watermark_at(mark, x, y, opacity)` |
| Encoding | `encode`, `encode_base64`, `data_url`, `save`, `save_as`, `save_in_place`, `source_path` |
| Manager | `ImageManager::new`, `config`, `limits`, `open`, `open_with_limits`, `open_oriented`, `from_bytes`, `from_bytes_with_limits`, `from_bytes_oriented`, `create`, `solid`, `encode_default`, `encode_as`, `save`, `save_as` |
| Format and limits | `Format::from_name`, `from_path`, `detect`, `detect_path`, `extension`, `extensions`, `mime_type`, `quality`, `with_quality`, `is_encodable`, `is_optimizable`, `is_vector`; `Limits::new`, `with_max_width`, `with_max_height`, `with_max_pixels`, `no_limits`, `check_dimensions`, `clamp_dimensions` |
| Text | `Font::load`, `from_bytes`, `system`, `system_candidates`, `measure`, `wrap`, `line_height`, `ascent`; `TextAlign::from_name` |

### Optimizer Chain

| Type | Methods |
|---|---|
| `OptimizerChain` | `new`, `empty`, `with_quality`, `set_quality`, `add_optimizer`, `get_optimizers`, `optimizers_for`, `optimizers_for_format`, `timeout`, `set_timeout`, `throws`, `on_error`, `safe_output`, `set_binary_path`, `set_options`, `optimize`, `optimize_to`, and the per-tool binary setters `jpegoptim`, `pngquant`, `optipng`, `gifsicle`, `svgo`, `cwebp`, `avifenc`, `avifdec` |
| `Optimizer` | `new(name, binary)`, `with_args`, `for_formats`, `with_decode_binary`, `can_handle` |
| `Tool` | `all`, `from_name`, `name`, `formats`, `default_options`, `optimizer`, `with_options` |
| Report | `bytes_saved()`, plus `skipped`, `failed`, and `status` fields |

### Open Graph Preset

| Type | Methods |
|---|---|
| `OgImage` | `new`, `from_config`, `from_spec`, `spec`, the builder setters and `get_` getters in The Builder, `render`, `render_as`, `to_svg`, `save`, `cache_key`, `cache_file_name`, `generate_cached`, `image_url`, `meta_tags`, `meta_tags_for` |
| `OgImageConfig` | The `OG_IMAGE_*` fields, plus `output_format()` and `jpeg_quality()` |

## Limitations

- Only the first frame of an animated GIF or WebP is decoded for manipulation (the optimizer handles animated files whole). WebP encodes losslessly; quality only affects JPEG. ICO encodes only images up to 256x256. SVG and AVIF cannot be encoded from pixels.
- Re-encoding drops EXIF and colour-profile metadata.
- The optimizers are external binaries: you must install them, and the chain never optimizes without them. Without safe output, a failure can leave a partial or larger file behind.
- The OG preset renders title and subtitle text natively; it does not render arbitrary HTML the way a headless browser does. Raster rendering needs a TrueType font; SVG does not. The cache route only serves files this package generated, and regenerates a missing image only when its spec file is still present.
- Single font for OG title and subtitle; no per-weight font selection.

## Migration from rupirate-image 0.4

The alias vocabulary died; every operation has one name. `rupirate-image = "0.5.1"`, same features (`laravel` still opt-in, never default).

### Construction and Inspection

| 0.4 | 0.5 |
|---|---|
| `Image::load(path)`, `load_with_limits`, `load_unlimited`, `load_oriented` | `Image::open`, `open_with_limits`, `open_unlimited`, `open_oriented` |
| `Image::read(bytes)`, `read_with_limits`, `read_unlimited`, `read_oriented` | `Image::from_bytes`, `from_bytes_with_limits`, `from_bytes_unlimited`, `from_bytes_oriented` (bytes now `impl AsRef<[u8]>`) |
| `Image::exif_orientation(bytes)`, `orientation_of(bytes)` | `Orientation::from_bytes(bytes)` |
| `image.apply_orientation(tag)` | `image.orient(Orientation::from_exif(tag).unwrap_or(Orientation::Normal))` |
| `Image::format_of(bytes)` | `Format::detect(bytes)` (now also detects SVG/AVIF: `Some` where 0.4 said `None`) |
| `ImageManager::read*` / `load*` | `from_bytes*` / `open*` (same renames; `from_bytes_with_limits` is new) |

### Stateful Output Settings

Quality, format, and background are no longer chain state; they are named where they are used.

| 0.4 | 0.5 |
|---|---|
| `image.quality(85).save("x.jpg")` | `image.save_as("x.jpg", Format::Jpeg { quality: 85 })` |
| `image.format(Format::Png).to_bytes()` | `image.encode(Format::Png)` |
| `image.base64()` / `data_uri()` / `base64_raw()` | `image.encode_base64(format)` / `data_url(format)` (name the format) |
| `image.background(rgb).fit_mode(Fit::Fill, w, h)` | `image.pad(w, h, rgb)` |
| `jpeg_quality()` / `output_format()` / `background_color()` getters | gone (no state to read) |
| `manager.encode(&image, None)` / `encode(&image, Some(f))` | `manager.encode_default(&image)` / `manager.encode_as(&image, f)` |
| `config.default_format()` / `config.jpeg_quality()` (deprecated aliases) | `config.parsed_default_format()` / `config.clamped_jpeg_quality()` |
| `save("photo")` (no extension, used chain format) | `save_as("photo", format)`. `save` now errors `UnsupportedFormat` with no usable extension, and for `.svg`/`.avif` |
| `IMAGE_DEFAULT_FORMAT=svg` | falls back to PNG (`parsed_default_format` is encodable-only) |

### Fit Modes

`Fit`, `fit`, and `fit_mode` are gone, including `Fit`'s `Display`/`FromStr` config-string parsing. Each mode is a named verb:

| 0.4 | 0.5 |
|---|---|
| `fit_mode(Fit::Contain, w, h)` / `fit(w, h)` | `resize(w, h)` |
| `fit_mode(Fit::Max, w, h)` | `thumbnail(w, h)` |
| `fit_mode(Fit::Stretch, w, h)` | `resize_exact(w, h)` |
| `fit_mode(Fit::Crop, w, h)` | `cover(w, h)` |
| `fit_mode(Fit::CropMax, w, h)` | `cover_down(w, h)` |
| `fit_mode(Fit::Fill, w, h)` (+ `background(rgb)`) | `pad(w, h, rgb)` |
| `fit_mode(Fit::FillMax, w, h)` (+ `background(rgb)`) | `pad_down(w, h, rgb)` |
| `scale_down(w, h)` | `thumbnail(w, h)` |
| `dpr(factor)` | `scale(factor)` |
| `width_to(w)` / `height_to(h)` | `resize_width(w)` / `resize_height(h)` |
| `manual_crop(w, h, x, y)` | `crop(x, y, w, h)` (strict, `Result`) or `crop_clamped(x, y, w, h)` |

### Rotate, Flip, Effects, Watermark, Border

| 0.4 | 0.5 |
|---|---|
| `rotate(90)` (strict `u16`) | `rotate90()` / `rotate180()` / `rotate270()`, or `rotate(90.0)` |
| `rotate_quarter(-90)` (strict `i16`) | `rotate(-90.0)` (validation capability lost: any finite angle turns) |
| `rotate_degrees(a)` | `rotate(a)` |
| `rotate_by(a, rgb)` | `rotate_on(a, Some(rgb))` |
| `flip_both()` | `flip_horizontal().flip_vertical()` (same as `rotate180()`) |
| `greyscale()` | `grayscale()` |
| `sharpen_amount(n)` (0-100) | `sharpen(n as f32 / 20.0, 0)` |
| `watermark(mark, position, opacity)` | `watermark(mark, WatermarkOptions::new().position(position).opacity(opacity))` |
| `watermark_with_padding(mark, position, opacity, padding)` | `watermark(mark, WatermarkOptions::new().position(position).opacity(opacity).padding(padding))` |
| `watermark_position(mark, position)` | `watermark(mark, WatermarkOptions::new().position(position))` |
| `watermark_with_options(mark, options)` | `watermark(mark, options)` |
| `border(size, rgb)` / `border_with_type(size, kind, rgb)` | `border(size, kind, rgb)` |
| `WatermarkPosition` / `CropPosition` / `AlignPosition` type aliases | `Position` |

### Errors and Formats

- `ImageError` is `#[non_exhaustive]` and gained the optimizer/OG variants; add a wildcard match arm. `Unreadable`/`Unwritable`/`Encoding` sources are now `Box<dyn Error + Send + Sync>` instead of `image::ImageError`: `matches!` patterns still work, manual construction and downcasting to the codec type break.
- `Format` gained `Svg` and `Avif` and is `#[non_exhaustive]`. `Format::from_name("avif")` is now `Some(Format::Avif)`; `encode(Format::Svg | Format::Avif)` is `UnsupportedFormat`.

## Migration from rupirate-image-optimizer

```toml
# Before:
rupirate-image-optimizer = "0.1"
# After (optimizer only; default-features = false is load-bearing,
# see the trap under Installation):
rupirate-image = { version = "0.5.1", default-features = false, features = ["optimize"] }
```

| Before | After |
|---|---|
| `rupirate_image_optimizer::OptimizerChain` | `rupirate::image::optimize::OptimizerChain` |
| `ImageFormat` | `Format` |
| `ImageFormat::Webp` | `Format::WebP` |
| `ImageFormat::Jpeg` | `Format::Jpeg { quality: 90 }` (quality ignored when matching tools) |
| `detect_format(path)` | `Format::detect_path(path)` |
| `format.mime()` | `format.mime_type()` |
| `ImageFormat::from_extension(ext)` | `Format::from_name(ext)` for parsing; note the chain's own extension routing stays a narrower allowlist (no BMP/TIFF/ICO) |
| `ImageOptimizerError` | `ImageError` |
| `UnsupportedType(path)` | `UnsupportedFormat(path.display().to_string())` |
| `Timeout { .. }` | `OptimizerTimeout { .. }` |
| `Unreadable { path: PathBuf, source: io::Error }` | `Unreadable { path: String, source: Box<dyn Error + Send + Sync> }` |

Everything else is unchanged: tool set and default options, `empty`/`add_optimizer`/`set_options`, per-tool binary setters, 60s timeout, `throws`/`on_error`, `safe_output`, `optimize`/`optimize_to`, report/failure/status types, skip-missing/record-failure semantics, SVG/AVIF/animated-GIF handling. One behaviour change: `Format::detect_path` detects SVG/AVIF/BMP/TIFF/ICO content the old `detect_format` returned `None`/error for; the chain still rejects non-optimizable formats with `UnsupportedFormat` before running any tool.

## Migration from rupirate-og-image

```toml
# Before:
rupirate-og-image = "0.3"
# After (preset only, framework-free):
rupirate-image = { version = "0.5.1", features = ["og"] }
# After (with the route and commands):
rupirate-image = { version = "0.5.1", features = ["og", "laravel"] }
```

Environment names, route, command names, cache directory default, spec JSON, and `cache_key()` are unchanged; cached files and URLs keep working.

| Before | After |
|---|---|
| `rupirate_og_image::OgImage` | `rupirate::image::og::OgImage` |
| `rupirate_og_image::{OgImageConfig, OgImageSpec, OgImageServiceProvider}` | `rupirate::image::og::{OgImageConfig, OgImageSpec, OgImageServiceProvider}` |
| `rupirate_og_image::http::show_og_image` | `rupirate::image::og::http::show_og_image` |
| `OutputFormat` | `Format` (`Jpeg` becomes `Format::Jpeg { quality }`) |
| `Align` | `TextAlign` |
| `OgImageError` | `ImageError` |
| `OgImage::make()` | `OgImage::new()` |
| `.description(s)` | `.subtitle(s)` |
| `.format_name("jpg")` / `.align_name("left")` | `.format(Format::Jpeg { quality: 90 })` / `.align(TextAlign::Left)` (parse with `Format::from_name` / `TextAlign::from_name`; keep an allowlist where OG semantics are narrower) |
| `.quality(q)` / `.get_quality()` | `.format(Format::Jpeg { quality: q })` / `.get_format().quality()` |
| `.render_png()` / `.render_jpeg()` / `.render_webp()` | `.render_as(Format::Png)` / `.render_as(Format::Jpeg { quality: 90 })` / `.render_as(Format::WebP)` |
| `validate_user_path`, `parse_hex_color`, `rgb_to_hex`, `escape_xml`, `default_font_candidates` (public helpers) | crate-private; use `Font::system_candidates()` for font discovery |
| `BackgroundImageUnreadable` | `Unreadable` / `TooLarge` from the unified decode (better errors) |
| `InvalidFormat` / `InvalidAlign` | `UnsupportedFormat` / `InvalidArgument` (command-side parsing) |

Behaviour deltas, all deliberate:

- **Transparent background images flatten over black.** The old code kept the stored RGB of transparent pixels; the unified pipeline flattens alpha over black before darkening.
- **Background pixel cap is 16,777,216** (8192px per side). Some 16.7-21Mpx RGB backgrounds the old allocation cap accepted are now `TooLarge`.
- **Cover rounding may shift background pixels by a 1px crop** (unified `cover` rounds, old code took a ceiling). Clear the cache after upgrading if exact pixels matter.
- **Non-JPEG spec quality other than 90 orphans its cache entry** (see Caching above). Same for `from_config` with a non-JPEG `OG_IMAGE_FORMAT` and `OG_IMAGE_QUALITY` other than 90.
- **`og-image:generate --quality` without `--format jpg`** no longer affects a `.jpg` output path (see Commands above).
- `save("x.gif")` still writes the configured format, and the route still 404s `.gif`: the preset allowlists are explicit, not bare `Format` parsing.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/LICENSE).
