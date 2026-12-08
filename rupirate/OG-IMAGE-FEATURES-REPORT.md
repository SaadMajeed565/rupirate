# rupirate-og-image — features report

Upstream: Spatie `spatie/laravel-og-image` v1 (docs read live 2026-12-08 at
spatie.be/docs/laravel-og-image/v1/basic-usage/getting-started, plus the
freek.dev launch post). Upstream renders arbitrary Blade HTML through a
headless browser (Browsershot). This crate renders natively instead: title
and subtitle text over a color or background image, no Chrome or Node.js.
That is a deliberate design decision, not a gap left by accident; the
HTML-screenshot path is listed under "Deliberately not built" below.

## What upstream has, and what this crate ships

| Upstream feature | This crate |
|---|---|
| Image from HTML template (Blade component / view) | Not built (see below). Native title/subtitle renderer instead |
| `og:image`, `twitter:image`, `twitter:card` meta tags | `meta_tags`, `meta_tags_for`, `image_url` |
| Hash URL `/og-image/{hash}.jpeg`, lazy generation on first crawler request | `GET /og-image/{file}` serving `<sha256>.<ext>`, regenerates a missing image from its `<hash>.json` spec |
| `Cache-Control` headers so CDNs cache the image | `public, max-age=31536000, immutable` on every served image |
| JPEG default, PNG and WebP formats | `OutputFormat`: PNG (crate default), JPEG, WebP (lossless), SVG |
| Quality setting | `quality` builder method, `OG_IMAGE_QUALITY` (default 90), JPEG only |
| Custom dimensions per image | `size(w, h)`, `width`, `height`, `OG_IMAGE_WIDTH` / `OG_IMAGE_HEIGHT` |
| 2x device scale factor | Not built: raster output is 1x at the requested canvas size |
| Fallback images (`fallbackUsing` closure per request) | Not built (see below) |
| Pre-generation (`generateForUrl`, `og-image:generate <urls>`) | `generate_cached` (library) and `og-image:generate --cached` (console) |
| Clearing generated images (`og-image:clear`) | `og-image:clear`, removes only `<sha256>.<ext>` and `<sha256>.json` files |
| Disk + path config (`disk('s3', 'og-images')`) | `OG_IMAGE_CACHE_PATH` (local disk only, default `storage/app/og-images`) |
| Cloudflare Browser Rendering driver | Not built (no browser rendering at all) |
| `configureScreenshot` (wait-until, etc.) | Not applicable (no browser rendering) |
| Preview via `?ogimage` | Not built (no HTML template to preview) |
| `resolveScreenshotUrlUsing` | Not applicable (URLs are content hashes, not page URLs) |
| Title / description text | `title`, `subtitle`, `description` alias, `OgImage::make()` alias |

## Built in this loop (beyond the starting crate)

- JPEG and WebP output (`render_jpeg`, `render_webp`, `render_as`,
  `render`), with quality honored for JPEG. The starting crate had PNG
  and SVG only, and its `OG_IMAGE_FORMAT` config value was dead (nothing
  read it). `from_config` now applies format and quality.
- Text alignment (`align`, `align_name`) and padding (`padding`), with
  wrapping inside `width - 2 * padding`. Default padding 96 reproduces
  the old 0.84 wrap width exactly.
- SVG now embeds a set background image as a base64 PNG data URI. The
  starting crate silently ignored the background image in SVG output,
  and a bad background path was silently ignored too; it now fails with
  `BackgroundImageUnreadable`.
- `save` creates parent directories and picks the format from the file
  extension (`.png`, `.jpg`/`.jpeg`, `.webp`, `.svg`), falling back to
  the configured format.
- Content-hash cache (`cache_key`, `cache_file_name`,
  `generate_cached`) with a `<hash>.json` spec for regeneration.
- The `GET /og-image/{file}` route, gated on `OG_IMAGE_SERVE_ROUTE`
  (default true), with strict filename validation and a 64 MiB serve cap.
- Meta-tag helpers (`meta_tags`, `image_url`, `meta_tags_for`).
- `og-image:generate` gained `--background-image`, `--format`,
  `--quality`, `--width`, `--height`, `--align`, `--cached`; new
  `og-image:clear` command.
- Config gained `quality` (`OG_IMAGE_QUALITY`, 90), `cache_path`
  (`OG_IMAGE_CACHE_PATH`, `storage/app/og-images`), `serve_route`
  (`OG_IMAGE_SERVE_ROUTE`, true), plus `output_format()` and
  `jpeg_quality()` helpers.
- New dependencies, all already in the workspace lock: `base64 0.22`
  (SVG data URIs), `serde_json 1` (cache specs), `sha2 0.10` (cache keys).
  No new dependency was added without a use in the shipped code.

## Deliberately not built

- HTML-template screenshots. Upstream's core mechanism is a headless
  browser screenshotting Blade HTML. Laravel Rust has no Blade, and this
  VM has no Chrome, so the path could not be verified live. Apps that
  need an HTML screenshot can use `rupirate-browsershot` directly and
  serve the result with `meta_tags_for`. Documented in Limitations in
  both doc files.
- Middleware meta-tag injection. Upstream injects the three image tags
  into every page response. This crate does not rewrite responses; the
  app adds the tags from `meta_tags` to its layout or page head.
  Documented in Limitations.
- Per-request fallback images (`fallbackUsing`). Upstream runs a closure
  per request to build a fallback view. There is no equivalent hook in
  this crate; a fallback is a once-rendered image whose URL the app
  uses for pages without their own image. Documented in Limitations.
- 2x device scale factor. Raster output is 1x at the requested canvas
  size; a caller wanting retina output renders at double size.
- S3 / remote disks. The cache is local disk only.
- Separate bold / subtitle fonts. One font serves title and subtitle.
