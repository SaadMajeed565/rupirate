# Changelog

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::image::`) and the docs recommend the facade. No code changes.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features image`). No code changes.

## 0.1.0 — 2026-12-08

- `Image`: Intervention-style fluent API — `read` / `open` / `new` /
  `solid`, `resize` / `resize_exact` / `cover` / `scale` / `thumbnail`,
  `crop` (clamped), `rotate90/180/270`, `flip_horizontal/vertical`,
  `grayscale`, `invert`, `blur`, `sharpen`, `brightness`, `contrast`,
  `watermark` (position + opacity), `encode` / `save`.
- `Format`: PNG, JPEG (quality), GIF, WebP, BMP, TIFF, ICO, parsed
  from names, file paths, and file content (`detect`).
- `ImageManager` service + `ImageServiceProvider`: configured default
  format and JPEG quality (`IMAGE_DEFAULT_FORMAT`, `IMAGE_JPEG_QUALITY`).
- Decompression-bomb limits (`Limits`, `MAX_IMAGE_DIMENSION`,
  `MAX_IMAGE_PIXELS`): every read checks the header before decoding
  (16384 px per side, 100 megapixels by default); operations clamp
  their results to the same limits. Configurable per app
  (`IMAGE_MAX_WIDTH`, `IMAGE_MAX_HEIGHT`, `IMAGE_MAX_PIXELS`) and per
  call (`read_with_limits`, `read_unlimited`, `open_with_limits`,
  `open_unlimited`).
- EXIF orientation: `read_oriented` / `open_oriented`,
  `apply_orientation`, `exif_orientation` (JPEG APP1 and TIFF, both
  byte orders, bounds-checked).
- More operations: `resize_width` / `resize_height`, `dpr`, `pad`
  (fill fit), `border`, `focal_crop`, `pixelate`, `sepia`,
  `watermark_at`, `watermark_with_padding`, `try_pixel`,
  `dimensions_of`, `format_of`.
- `Format::Tiff` and `Format::Ico` encode support (ICO up to 256x256).
- Docs rewritten to the two-file spec: short README, full
  DOCUMENTATION.md.
