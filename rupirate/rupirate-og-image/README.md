# rupirate-og-image

Open Graph images for Laravel Rust: render 1200x630 social-share images
(title and subtitle over a color or background image) as PNG, JPEG, WebP,
or SVG, with content-hash caching and a route that serves the cached files.

You build the image with a small fluent builder, cache it under a
content-hash filename, and point your pages at it with the meta-tag helper.
It is inspired by [spatie/laravel-og-image](https://github.com/spatie/laravel-og-image)
for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie.

## Features

- PNG, JPEG, WebP, and SVG rendering from one builder, no browser needed.
- Content-hash caching: the same inputs always produce the same filename.
- `GET /og-image/{file}` route serves cached images with immutable caching.
- Meta-tag helper for `og:image`, `twitter:image`, and `twitter:card`.
- Background color or cover-fitted background image, alignment and padding.
- `og-image:generate` and `og-image:clear` console commands.

## Installation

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

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::og_image::OgImageServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::og_image::OgImage;

// Render a PNG and cache it under its content-hash filename.
let og = OgImage::new()
    .title("How Counting Started")
    .subtitle("A story in six minutes");
let path = og.generate_cached("storage/app/og-images")?;

// Put the tags in your page's <head> (base URL is your APP_URL).
let tags = og.meta_tags("https://example.com");
```

From a handler, inject the configured service:

```rust
use laravel::container::Inject;
use rupirate::og_image::OgImage;

async fn og(og: Inject<OgImage>) -> laravel::http::Response {
    let png = (*og).clone().title("My Post").render_png().unwrap();
    laravel::http::Response::new(png)
}
```

## Configuration

All knobs live in the `OgImageConfig` section (`OG_IMAGE_*` env vars):

| Setting | Env | Default |
|---|---|---|
| `width` | `OG_IMAGE_WIDTH` | `1200` |
| `height` | `OG_IMAGE_HEIGHT` | `630` |
| `background` | `OG_IMAGE_BACKGROUND` | `#1a1a2e` |
| `title_color` | `OG_IMAGE_TITLE_COLOR` | `#ffffff` |
| `subtitle_color` | `OG_IMAGE_SUBTITLE_COLOR` | `#e0e0e0` |
| `font_path` | `OG_IMAGE_FONT_PATH` | auto-detect |
| `title_size` | `OG_IMAGE_TITLE_SIZE` | `72` |
| `subtitle_size` | `OG_IMAGE_SUBTITLE_SIZE` | `36` |
| `format` | `OG_IMAGE_FORMAT` | `png` |
| `quality` | `OG_IMAGE_QUALITY` | `90` |
| `cache_path` | `OG_IMAGE_CACHE_PATH` | `storage/app/og-images` |
| `serve_route` | `OG_IMAGE_SERVE_ROUTE` | `true` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-og-image/DOCUMENTATION.md) for the full guide: rendering,
formats, caching and the image route, meta tags, and commands.

## Limitations

- This crate renders title and subtitle text natively. It does not render
  arbitrary HTML the way upstream does with a headless browser.
- PNG, JPEG, and WebP rendering need a TrueType font; SVG does not.
- The cache route only serves files this package generated, and it
  regenerates a missing image only when its spec file is still present.
- Single font for title and subtitle; no per-weight font selection.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-og-image/LICENSE).
