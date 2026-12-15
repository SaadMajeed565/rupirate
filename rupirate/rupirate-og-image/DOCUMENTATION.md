# rupirate-og-image documentation

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Rendering images](#rendering-images)
  - [PNG, JPEG, and WebP](#png-jpeg-and-webp)
  - [SVG](#svg)
  - [Saving to disk](#saving-to-disk)
- [The builder](#the-builder)
- [Formats and quality](#formats-and-quality)
- [Alignment and padding](#alignment-and-padding)
- [Backgrounds](#backgrounds)
  - [Background color](#background-color)
  - [Background image](#background-image)
- [Fonts](#fonts)
- [Caching and the image route](#caching-and-the-image-route)
  - [Generating into the cache](#generating-into-the-cache)
  - [The image route](#the-image-route)
  - [Clearing the cache](#clearing-the-cache)
- [Meta tags](#meta-tags)
- [Console commands](#console-commands)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this package to make the preview image social networks show when someone shares one of your pages. You give it a title and an optional subtitle, and it renders a 1200x630 image over a background color or a background image.

The package has four moving parts.

- The builder. `OgImage` in `src/og_image.rs` holds the title, subtitle, size, colors, font, format, and layout, and renders PNG, JPEG, WebP, or SVG.
- The cache. `generate_cached` writes the image under a content-hash filename, so the same inputs always produce the same file and the same URL.
- The route. `GET /og-image/{file}` in `src/http.rs` serves cached images with a one-year immutable cache header, and regenerates a missing image from its spec file.
- The commands. `og-image:generate` and `og-image:clear` in `src/commands.rs` generate and clear cached images from the console.

The running example in this guide is a blog post. The post is titled "How Counting Started", its subtitle is "A story in six minutes", and the site lives at `https://example.com`.

## Installation

You add the crate to your `Cargo.toml` and register the provider.

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["og_image"] }
```

```bash
# Or with cargo:
cargo add rupirate --features og_image
```

Examples use the facade paths (`rupirate::og_image::`). If you installed the crate directly, use `rupirate_og_image::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-og-image = "0.2.1"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-og-image = { path = "../rupirate-og-image" }
```

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::og_image::OgImageServiceProvider);
})
```

The provider registers the configured `OgImage` service, the `OgImageConfig` section, the `GET /og-image/{file}` route, and the console commands. You need no database migration and no extra setup.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

You build an image, cache it, and put its meta tags in the page head.

```rust
use rupirate::og_image::OgImage;

let og = OgImage::new()
    .title("How Counting Started")
    .subtitle("A story in six minutes");
let path = og.generate_cached("storage/app/og-images")?;
let tags = og.meta_tags("https://example.com");
```

The first call renders the PNG and writes it to `storage/app/og-images/<sha256>.png`. The second call returns the three meta tags that point at `/og-image/<sha256>.png`. You put `tags` in the `<head>` of the post page.

## Rendering images

The builder in `src/og_image.rs` renders in memory. You pick the format per call or once for the whole builder.

### PNG, JPEG, and WebP

```rust
use rupirate::og_image::OgImage;

let og = OgImage::new().title("How Counting Started");
let png = og.render_png()?;
let jpeg = og.render_jpeg()?;
let webp = og.render_webp()?;
```

Each method returns the image bytes. `render_png` returns a PNG with the standard 8-byte signature, `render_jpeg` returns a JPEG at the configured quality, and `render_webp` returns a lossless WebP file. All three need a TrueType font; see [Fonts](#fonts).

You can also render in the configured format with one call.

```rust
let bytes = OgImage::new()
    .title("How Counting Started")
    .format_name("jpg")?
    .render()?;
```

The result is JPEG bytes, because the configured format is JPEG. `render_as` renders in a format you pass, ignoring the configured one.

### SVG

```rust
let svg = OgImage::new().title("How Counting Started").to_svg()?;
```

The result is SVG text with the title and subtitle as `<text>` elements. SVG rendering needs no font file, so it works on machines with no fonts installed. Title and subtitle text is escaped, so markup in the title cannot break out of the SVG. A background image, when set, is embedded as a base64 PNG data URI.

### Saving to disk

```rust
OgImage::new()
    .title("How Counting Started")
    .save("storage/app/og-images/post.png")?;
```

The file extension picks the format: `.png`, `.jpg` or `.jpeg`, `.webp`, and `.svg` are recognized. Any other extension uses the configured format. Parent directories are created when they do not exist. The method returns the path it wrote.

## The builder

Every builder method returns the builder, so you chain calls. Methods that can fail return `Result<Self, OgImageError>`.

| Method | What it sets |
|---|---|
| `title(text)` | The title text, required for a useful image |
| `subtitle(text)` | The subtitle under the title |
| `description(text)` | Alias for `subtitle`, matching the upstream name |
| `size(width, height)` | Canvas size in pixels, clamped to 1-4096 |
| `width(px)` / `height(px)` | One canvas side, clamped to 1-4096 |
| `background(color)` | Background color as `#rrggbb` or `#rgb` |
| `title_color(color)` | Title color as `#rrggbb` or `#rgb` |
| `subtitle_color(color)` | Subtitle color as `#rrggbb` or `#rgb` |
| `font(path)` | TrueType font path for raster rendering |
| `title_size(px)` / `subtitle_size(px)` | Font sizes, clamped to 8-512 |
| `background_image(path)` | Background image, cover-fitted and darkened |
| `format(format)` / `format_name(name)` | Output format for `render` and `save` |
| `quality(1-100)` | JPEG quality, clamped to 1-100 |
| `align(align)` / `align_name(name)` | Text alignment: left, center, or right |
| `padding(px)` | Horizontal padding in pixels, default 96 |

`OgImage::new()` starts from the defaults: 1200x630, dark `#1a1a2e` background, white title, light grey subtitle, 72px title, 36px subtitle, centered text, PNG output. `OgImage::make()` is an alias for `new()`, matching the upstream entry point.

```rust
let og = OgImage::new()
    .title("How Counting Started")
    .subtitle("A story in six minutes")
    .background("#0f766e")?
    .title_size(84.0)
    .size(1200, 630);
```

The call above builds a teal 1200x630 image with a larger title. The `?` is needed because `background` validates the color and fails on a bad value.

You read the current settings back with `get_title`, `get_subtitle`, `get_width`, `get_height`, `get_format`, `get_quality`, and `get_align`.

## Formats and quality

The output format is `OutputFormat` in `src/og_image.rs`: `Png`, `Jpeg`, `WebP`, or `Svg`. You parse a name with `OutputFormat::from_name`, which accepts `png`, `jpg` and `jpeg`, `webp`, and `svg`, case-insensitively.

```rust
use rupirate::og_image::OutputFormat;

assert_eq!(OutputFormat::from_name("JPG"), Some(OutputFormat::Jpeg));
assert_eq!(OutputFormat::Jpeg.extension(), "jpg");
assert_eq!(OutputFormat::Jpeg.mime_type(), "image/jpeg");
```

The default format is PNG. Upstream renders JPEG by default; this crate defaults to PNG because it is lossless, and you pick JPEG when you want the smaller file. You set the default format in config with `OG_IMAGE_FORMAT`, or per image with `format` or `format_name`.

JPEG quality comes from `quality` (default 90) or `OG_IMAGE_QUALITY`. Only JPEG output uses it. WebP output is lossless, because the `image` crate's WebP encoder has no lossy mode, and PNG and SVG ignore quality entirely.

## Alignment and padding

Text is centered by default. You align it left or right, and you set the horizontal padding that text keeps from the canvas edge.

```rust
let og = OgImage::new()
    .title("How Counting Started")
    .align_name("left")?
    .padding(80);
```

The text wraps inside `width - 2 * padding`, so a padding of 96 on a 1200px canvas leaves a 1008px text column. Left-aligned text starts at the padding, right-aligned text ends at `width - padding`, and centered text is centered on the canvas. The vertical position stays centered as a block: title lines, a gap, then subtitle lines.

## Backgrounds

### Background color

```rust
let og = OgImage::new()
    .title("How Counting Started")
    .background("#0f766e")?;
```

The color is a `#rrggbb` or `#rgb` hex string, with or without the leading `#`. A bad value fails with `OgImageError::InvalidColor`. The default background is `#1a1a2e`.

### Background image

```rust
let og = OgImage::new()
    .title("How Counting Started")
    .background_image("storage/app/images/counting.jpg");
```

The image is cover-fitted to the canvas: it is cropped to the canvas aspect ratio and resized to the canvas size, then darkened to 45 percent brightness so the title stays readable. The file is decoded with size limits (8192px per side, 64 MiB allocation), so a crafted image cannot exhaust memory. A missing or undecodable file fails with `OgImageError::BackgroundImageUnreadable`.

Paths are validated before use: a path containing `..` or a NUL byte fails with `OgImageError::InvalidPath`. This applies to the font path and the background image path alike.

> [!WARNING]
> The background image path is stored in the cache spec and read again when the route regenerates a missing image. Keep background files where the app can still read them, or the regeneration fails and the route returns 404.

## Fonts

Raster rendering (PNG, JPEG, WebP) needs a TrueType font. SVG rendering does not. The package looks for a system font when you do not configure one.

```rust
let og = OgImage::new()
    .title("How Counting Started")
    .font("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf");
```

The auto-detect order is DejaVu Sans Bold, DejaVu Sans, Liberation Sans Bold, Liberation Sans, Noto Sans Bold, Noto Sans on Linux, then Helvetica on macOS and Arial on Windows. You override it with the `font` builder method or the `OG_IMAGE_FONT_PATH` env var.

An explicitly configured font is a promise, not a hint. When the file cannot be read, is not a valid font, or is larger than 16 MiB, rendering fails with `FontUnreadable`, `InvalidFont`, or `FontTooLarge` instead of silently rendering in a different font. When no font is configured and no system font exists, rendering fails with `FontNotFound`.

## Caching and the image route

### Generating into the cache

```rust
let path = OgImage::new()
    .title("How Counting Started")
    .subtitle("A story in six minutes")
    .generate_cached("storage/app/og-images")?;
```

The method renders the image into the directory under its content-hash filename, `<sha256>.png`, and returns the path. When the file already exists, it returns the path without rendering again. It also writes `<sha256>.json` next to the image: the spec of every input that produced it, so the route can regenerate the image if the file is deleted. When rendering fails, the spec is removed again instead of leaving a cache entry that can never render.

The cache key is the SHA-256 hex of the serialized spec plus the background image content hash. Two images with the same key render the same bytes, so the key is safe as a filename. Changing the title, the colors, the size, the format, the quality, the alignment, or the background image bytes changes the key, so a changed image gets a new URL and crawlers pick it up automatically.

```rust
let key = OgImage::new().title("How Counting Started").cache_key();
let name = OgImage::new().title("How Counting Started").cache_file_name();
```

`cache_key` returns the 64-character lowercase hex string. `cache_file_name` returns `<key>.<ext>` for the configured format.

### The image route

The provider registers `GET /og-image/{file}` when `serve_route` is true (the default). The route serves a cached image file with its content type and a `Cache-Control: public, max-age=31536000, immutable` header. The filename is a content hash, so new content always gets a new URL and the long cache lifetime is safe.

When the image file is missing but its `<hash>.json` spec is still present, the route regenerates the image from the spec, writes it back to the cache, and serves it. This mirrors upstream, which generates lazily on the first crawler request. When neither the image nor the spec exists, the route returns 404.

The route only serves filenames that match the cache shape exactly: 64 lowercase hex digits and a known image extension. Anything else returns 404, including `..` segments, URL-encoded traversal, uppercase hashes, `.json` spec files, and unknown extensions. Files larger than 64 MiB are never read into memory.

Set `OG_IMAGE_SERVE_ROUTE=false` when your application serves the cache directory itself or defines its own route for the same path. Registering two routes for the same path stops the application at startup, so turn the built-in route off before adding your own.

### Clearing the cache

```bash
laravel og-image:clear
```

The `og-image:clear` command removes the package's own cache files from the cache directory: `<sha256>.<ext>` images and `<sha256>.json` specs. It leaves every other file alone. See [Console commands](#console-commands).

## Meta tags

`meta_tags` in `src/og_image.rs` builds the three image meta tags for a page head.

```rust
let tags = OgImage::new()
    .title("How Counting Started")
    .meta_tags("https://example.com");
```

The result is:

```html
<meta property="og:image" content="https://example.com/og-image/<sha256>.png" />
<meta property="twitter:image" content="https://example.com/og-image/<sha256>.png" />
<meta name="twitter:card" content="summary_large_image" />
```

The URL is escaped for the attribute, so a base URL containing `&` or quotes cannot break out of it. `image_url` returns just the URL when you need it on its own, and `meta_tags_for` builds the same three tags for an image URL you already have, for example an image rendered elsewhere or an external image URL passed through unchanged.

```rust
let url = OgImage::new().title("How Counting Started").image_url("https://example.com");
let tags = OgImage::meta_tags_for("https://cdn.example.com/cover.png");
```

## Console commands

| Command | What it does |
|---|---|
| `og-image:generate "Title"` | Render one image and write it to a file |
| `og-image:generate "Title" --cached` | Render into the cache directory under the hash filename |
| `og-image:clear` | Remove cached images and specs from the cache directory |

`og-image:generate` takes the title as its first argument and these options:

| Option | What it does |
|---|---|
| `--subtitle "text"` | Subtitle under the title |
| `--output path` | Output path, default `og-image.<ext>` in the current directory |
| `--background "#rrggbb"` | Background color |
| `--background-image path` | Background image path |
| `--svg` | Render SVG instead of PNG |
| `--format png\|jpg\|webp\|svg` | Output format |
| `--quality 1-100` | JPEG quality |
| `--width px` / `--height px` | Canvas size |
| `--align left\|center\|right` | Text alignment |
| `--cached` | Write into the cache directory instead of `--output` |

```bash
laravel og-image:generate "How Counting Started" --subtitle "A story in six minutes" --output og.png
laravel og-image:generate "Hello" --svg --output og.svg
laravel og-image:generate "Hello" --background "#0f766e" --format jpg --quality 80
laravel og-image:generate "How Counting Started" --cached
laravel og-image:clear
```

The generate command prints the path it wrote, or the cache path and the served URL segment when `--cached` is used. A bad format, alignment, or color fails the command with an error message.

## Configuration

All settings live in the `OgImageConfig` section in `src/config.rs`, read from the environment when the provider's config hook runs. Applications override them in `src/config/` like any other section.

| Setting | Env | Default | Notes |
|---|---|---|---|
| `width` | `OG_IMAGE_WIDTH` | `1200` | Clamped to 1-4096 |
| `height` | `OG_IMAGE_HEIGHT` | `630` | Clamped to 1-4096 |
| `background` | `OG_IMAGE_BACKGROUND` | `#1a1a2e` | Bad values fall back to the default |
| `title_color` | `OG_IMAGE_TITLE_COLOR` | `#ffffff` | Bad values fall back to the default |
| `subtitle_color` | `OG_IMAGE_SUBTITLE_COLOR` | `#e0e0e0` | Bad values fall back to the default |
| `font_path` | `OG_IMAGE_FONT_PATH` | empty | Empty means auto-detect |
| `title_size` | `OG_IMAGE_TITLE_SIZE` | `72` | Clamped to 8-512 |
| `subtitle_size` | `OG_IMAGE_SUBTITLE_SIZE` | `36` | Clamped to 8-512 |
| `format` | `OG_IMAGE_FORMAT` | `png` | `png`, `jpg`, `webp`, or `svg` |
| `quality` | `OG_IMAGE_QUALITY` | `90` | JPEG quality, clamped to 1-100 |
| `cache_path` | `OG_IMAGE_CACHE_PATH` | `storage/app/og-images` | Cache and route directory |
| `serve_route` | `OG_IMAGE_SERVE_ROUTE` | `true` | Set false to disable `GET /og-image/{file}` |

You use the configured values by injecting the service, which is built from the section.

```rust
use laravel::container::Inject;
use rupirate::og_image::OgImage;

async fn og(og: Inject<OgImage>) -> laravel::http::Response {
    let png = (*og).clone().title("My Post").render_png().unwrap();
    laravel::http::Response::new(png)
}
```

The injected service carries the configured size, colors, font, format, and quality. You still set the title and subtitle per image. `OgImage::from_config` builds a builder from a section directly when you need one outside a handler.

## Limitations

- This crate renders title and subtitle text natively. It does not render arbitrary HTML the way upstream does with a headless browser, so you cannot lay out a card in HTML and CSS. Apps that need that can screenshot HTML with `rupirate-browsershot` and serve the result with `meta_tags_for`.
- Upstream injects meta tags into pages with middleware and serves images for any page through a hash URL. This crate serves cached images through its route, but it does not inject meta tags into your pages. You add the tags from `meta_tags` to your layout or page head yourself.
- Upstream supports per-page fallback images through a closure that runs per request. This crate has no per-request fallback hook. You render a fallback image once with the builder and use its URL for pages without their own image.
- PNG, JPEG, and WebP rendering need a TrueType font on the machine. SVG rendering does not.
- One font serves both the title and the subtitle. There is no separate bold or subtitle font.
- WebP output is lossless. The `image` crate's WebP encoder has no lossy mode, so `quality` does not change WebP file size.
- The route regenerates a missing image only when its `<hash>.json` spec is still in the cache directory. Clearing the specs with `og-image:clear` removes that ability until the image is generated again.
- The cache directory is local disk. Two app servers do not share it, so each server generates and serves its own copies.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-og-image/LICENSE).
