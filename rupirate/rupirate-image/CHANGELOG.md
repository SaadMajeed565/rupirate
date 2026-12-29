# Changelog

## 0.7.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.6.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- The optional Laravel Rust integration moved to Laravel Rust 0.5.

## 0.5.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.5.0 — 2026-12-18

Unification release: one image package, one vocabulary.
`rupirate-image-optimizer` folded in as the `optimize` feature and
`rupirate-og-image` as the `text`/`og` features, and the duplicate
alias vocabulary 0.4 carried from its own merge died instead of
being preserved. One `Format` (now including `Svg` and `Avif`),
one `ImageError` (optimizer and OG variants folded in, none
feature-gated), JPEG quality only in `Format::Jpeg { quality }`.
Features: `default = ["manipulate"]`, `optimize` (light: an
optimize-only install is ~8 crates and does not pull the codec
stack; adding it to a plain install adds zero crates),
`text = ["manipulate", "ab_glyph"]`,
`og = ["text", "serde", "serde_json", "sha2"]`,
`laravel = ["laravel-rust", "manipulate"]`. The framework is never
a default feature; the OG serving shell (separate
`OgImageServiceProvider`, `GET /og-image/{file}` route,
`og-image:generate`/`og-image:clear` commands) exists only under
`all(og, laravel)`. OG environment names, route, commands, cache
files, spec JSON, and `cache_key()` are byte-compatible with
`rupirate-og-image` 0.3 (golden-fixture tested). No `base64`
dependency. Full migration tables for all three predecessor
crates are in DOCUMENTATION.md.

### Breaking

- **Alias vocabulary removed (~47 methods).** `load*`/`read*`
  (use `open*`/`from_bytes*`, bytes now `impl AsRef<[u8]>`),
  stateful `quality`/`format`/`background` and their getters
  (name the format/quality at `encode`/`save_as`; pad colour is a
  `pad` argument), `to_bytes`/`base64`/`data_uri`/`base64_raw`
  (use `encode`/`encode_base64`/`data_url` with a named format),
  manager `encode(Option<Format>)` (use `encode_default`/
  `encode_as`), `exif_orientation`/`orientation_of`/
  `apply_orientation` (use `Orientation::from_bytes`/`orient`),
  `format_of` (use `Format::detect`), config `default_format()`/
  `jpeg_quality()` aliases.
- **`Fit` removed.** `fit`/`fit_mode` and the `Fit` enum
  (including its `Display`/`FromStr` config-string parsing) are
  gone; each mode is a named verb: `resize` (contain),
  `thumbnail` (max), `resize_exact` (stretch), `cover` (crop),
  `cover_down` (crop-max), `pad(w, h, rgb)` (fill, new),
  `pad_down(w, h, rgb)` (fill-max, new). Also removed:
  `scale_down`, `dpr` (use `scale`), `width_to`/`height_to` (use
  `resize_width`/`resize_height`), `manual_crop` (use strict
  `crop(x, y, w, h)` or `crop_clamped`).
- **Rotate/flip/effects/watermark/border:** strict `rotate(u16)`
  and `rotate_quarter(i16)` removed (validation capability lost;
  use `rotate90/180/270` or `rotate(f32)`), `rotate_degrees` →
  `rotate`, `rotate_by` → `rotate_on`, `flip_both` removed,
  `greyscale` → `grayscale`, `sharpen_amount(n)` removed (use
  `sharpen(n / 20.0, 0)`), three of five watermark spellings
  removed (`watermark(mark, WatermarkOptions)` and
  `watermark_at` survive), `border_with_type` → `border(size,
  kind, rgb)`, type aliases `WatermarkPosition`/`CropPosition`/
  `AlignPosition` removed (use `Position`).
- **`Format` is a superset and `#[non_exhaustive]`:** new `Svg`
  and `Avif` variants; `from_name("avif")`/`from_name("svg")` now
  parse; `Format::detect` now detects SVG/AVIF bytes (`Some`
  where 0.4 said `None`) and validates BMP headers;
  `encode(Svg | Avif)` is `UnsupportedFormat`. New predicates
  `is_encodable()`/`is_optimizable()`/`is_vector()`, `extensions()`,
  and `Format::detect_path`.
- **`ImageError` is `#[non_exhaustive]`** and gained the optimizer
  variants (`BinaryNotFound`, `OptimizerFailed`,
  `OptimizerTimeout`, `InvalidQuality`) and OG variants
  (`InvalidColor`, `FontNotFound`, `InvalidFont`,
  `FontUnreadable`, `FontTooLarge`, `TextTooLong`, `InvalidPath`,
  `InvalidCacheEntry`, `Io`), none feature-gated.
  `Unreadable`/`Unwritable`/`Encoding` sources changed from
  `image::ImageError` to `Box<dyn Error + Send + Sync>` so the
  enum needs no codec dependency in an optimize-only install.
- **`save` is extension-only:** no usable extension, or
  `.svg`/`.avif`, is `UnsupportedFormat` (no chain-format
  fallback); JPEG saves at quality 90. `IMAGE_DEFAULT_FORMAT=svg`
  or `avif` falls back to PNG.
- **From `rupirate-image-optimizer`:** `ImageFormat` → `Format`
  (`Webp` → `WebP`, `Jpeg` → `Jpeg { quality: 90 }`),
  `detect_format` → `Format::detect_path`, `mime()` →
  `mime_type()`, `ImageOptimizerError` → `ImageError`
  (`UnsupportedType` → `UnsupportedFormat`, `Timeout` →
  `OptimizerTimeout`). Chain, tools, defaults, and report shape
  unchanged.
- **From `rupirate-og-image`:** `OutputFormat` → `Format`,
  `Align` → `TextAlign`, `OgImageError` → `ImageError`;
  `make()`/`description()`/`format_name()`/`align_name()`/
  `quality()`/`get_quality()`/`render_png`/`render_jpeg`/
  `render_webp` removed; public helpers (`validate_user_path`,
  `parse_hex_color`, `rgb_to_hex`, `escape_xml`,
  `default_font_candidates`) are crate-private (`Font::
  system_candidates()` replaces the last). Behaviour deltas:
  transparent backgrounds flatten over black; background decode
  cap is 16,777,216 pixels (some 16.7–21Mpx backgrounds now
  `TooLarge`); cover rounding may shift background pixels by a
  1px crop; a non-JPEG spec with quality ≠ 90 re-emits quality
  90 and orphans its cache entry; `og-image:generate --quality`
  without `--format jpg` no longer affects a `.jpg` output path.

### Added

- `optimize` feature: `rupirate_image::optimize::{OptimizerChain,
  Optimizer, Tool, OptimizationReport, OptimizerFailure,
  OutputStatus, ErrorHandler}`.
- `text` feature: `Font` (`load`/`from_bytes`/`system`/
  `system_candidates`/`measure`/`wrap`/`line_height`/`ascent`),
  `TextAlign`, `Image::draw_text`.
- `og` feature: `rupirate_image::og::{OgImage, OgImageSpec,
  OgImageConfig}` and, with `laravel`, `OgImageServiceProvider`,
  the cache route, and the commands.
- `pad`/`pad_down`, `ImageManager::from_bytes_with_limits`,
  `Format::detect_path`/`extensions`/predicates.

## 0.4.0 — 2026-12-17

`rupirate-image-manipulation` merged into this crate. One `Image`
type now carries both vocabularies — Intervention-style
`read`/`open`/`resize`/`cover`/`encode` and Spatie-style
`load`/`from_bytes`/`width_to`/`fit_mode`/`quality`/`format`/`save`
— and they mix in a single chain. The framework integration moved
behind a feature, so the merged crate is also the framework-free
one. Major-for-0.x bump: several signatures changed where the two
crates disagreed, listed under Breaking with migration snippets.

- **Framework-free by default.** Features are `default = []` and
  `laravel = ["dep:laravel-rust"]`; `laravel-rust` is optional. A
  plain install has no framework in its dependency tree: the whole
  `Image` API, `ImageManager`, and a plain `ImageConfig` struct
  (with a manual `Default` carrying the same defaults). The
  provider needs `features = ["laravel"]`, which also turns
  `ImageConfig` into the environment-backed section. Existing
  Laravel Rust apps add the feature:

  ```toml
  # Before (0.3): framework always included
  rupirate-image = "0.3"
  # After (0.4): provider/config section behind the feature
  rupirate-image = { version = "0.4", features = ["laravel"] }
  # Framework-free use needs nothing:
  rupirate-image = "0.4"
  ```

- **New from image-manipulation:** `load`/`load_with_limits`/
  `load_unlimited`/`load_oriented`, `from_bytes` and friends,
  `width_to`/`height_to`, `fit`/`fit_mode` with the six `Fit`
  modes, `background`, `crop_position`, `manual_crop`,
  `focal_crop_zoom`, `border_with_type` with `BorderType`,
  `greyscale`, `quality`/`format` chain settings with
  `to_bytes`/`base64`/`data_uri`/`base64_raw`,
  `watermark_position`/`watermark_with_options` with
  `WatermarkOptions`, `rotate`/`rotate_by`/`flip_both`, and the
  typed `ImageError`. `ImageManager` gained `load`,
  `load_oriented`, and `from_bytes` aliases.
- **Position is canonical again.** `Position` is un-deprecated and
  is the one anchor type (crops and watermarks);
  `WatermarkPosition` is an alias for it, and `CropPosition` /
  `AlignPosition` remain deprecated aliases.
- **No `base64` dependency.** Base64 output uses the hand-written
  encoder this crate already had. `thiserror` is a dependency now,
  for `ImageError`.

### Breaking

- **Error type.** Every fallible operation returns the typed
  `ImageError` (from image-manipulation) instead of
  `image::ImageError`: `Unreadable { path, source }`,
  `Unwritable { path, source }`, `UnsupportedFormat(path)`,
  `Encoding { source }`, `InvalidArgument(message)`,
  `TooLarge { width, height }`. `Limits::check_dimensions` returns
  it too, and `image::ImageError` converts into it with `From`.
  Code matching on `image::ImageError::Limits(_)` matches
  `ImageError::TooLarge { .. }` now; `save`/`save_as` failures are
  `Unwritable`, an unknown save extension is `UnsupportedFormat`,
  and `save_in_place` with no source file is `InvalidArgument`.
- **`crop` is strict and returns a `Result`.** A rectangle past an
  edge or with a zero side is `ImageError::InvalidArgument`
  (image-manipulation's behaviour). The 0.3 clamping crop kept its
  behaviour as `crop_clamped`:

  ```rust
  // Before (0.3): clamped, infallible
  let image = image.crop(90, 90, 100, 100);
  // After (0.4): strict
  let image = image.crop(90, 90, 100, 100)?;
  // After (0.4): clamping, under its own name
  let image = image.crop_clamped(90, 90, 100, 100);
  ```

- **`resize` keeps the aspect ratio.** That was already 0.3's
  behaviour; image-manipulation's `resize` stretched to the exact
  size, which is `resize_exact` here (also `fit_mode(Fit::Stretch,
  ..)`). Migrated image-manipulation code that relied on the
  stretch renames the call:

  ```rust
  // image-manipulation: exact 800x600, stretched
  let image = image.resize(800, 600);
  // After: same stretch, clear name (resize now fits inside)
  let image = image.resize_exact(800, 600);
  ```

- **`sharpen` takes two arguments.** The canonical form is
  `sharpen(sigma, threshold)`; image-manipulation's 0-100 amount
  form is `sharpen_amount(amount)`:

  ```rust
  // image-manipulation
  let image = image.sharpen(40);
  // After
  let image = image.sharpen_amount(40);
  ```

- **`watermark` is the anchored form.** `watermark(mark, position,
  opacity)` is canonical; image-manipulation's coordinate form is
  `watermark_at(mark, x, y, opacity)` (pass `1.0` for the old
  full-opacity call). Note `watermark_at` also scales an oversized
  mark down to fit first, where the old coordinate form clipped it:

  ```rust
  // image-manipulation
  let image = image.watermark(&logo, 10, 10);
  // After
  let image = image.watermark_at(&logo, 10, 10, 1.0);
  ```

- **`rotate_degrees` takes any angle.** It is now
  `rotate_degrees(degrees: f32) -> Self` (canvas grows, corners
  transparent), with `rotate_degrees_on`/`rotate_by` for a
  background colour. image-manipulation's strict
  `rotate_degrees(i16) -> Result` is `rotate_quarter`, beside the
  strict `rotate(u16) -> Result`:

  ```rust
  // image-manipulation: quarter turns only, fallible
  let image = image.rotate_degrees(-90)?;
  // After: strict form under its own name
  let image = image.rotate_quarter(-90)?;
  // After: any angle, infallible
  let image = image.rotate_degrees(-90.0);
  ```

- **`Format::WebP` spelling.** image-manipulation spelled the
  variant `Format::Webp`; that name does not exist here. Rename it
  to `Format::WebP`.
- **One default JPEG quality: 90.** `Format::from_name`/`detect`
  already reported 90; now `jpeg_quality()` also reports 90 when
  no quality was set (image-manipulation reported 85), and saving
  a `.jpg` with no `quality` call encodes at 90
  (image-manipulation saved at 85). Call `.quality(85)` to keep
  the old save quality. An explicit quality in
  `format(Format::Jpeg { quality })` now stands as given unless
  `quality` was also called — previously image-manipulation
  silently replaced it with the chain quality (85 by default), so
  `format(Format::Jpeg { quality: 80 }).to_bytes()` encoded at 85;
  it encodes at 80 now, as documented.
- **`save` falls back to the set format.** With no usable file
  extension, `save` uses the format set with `format` instead of
  failing (image-manipulation's behaviour); with neither it is
  `ImageError::UnsupportedFormat` instead of an I/O error.

## 0.3.0 — 2026-12-15

Phase A quality sweep. Minor bump: new API and behaviour fixes;
deprecated aliases keep the old names working.

- **Fixed: cover/focal intermediate allocation.** `cover` and
  `focal_crop` upscaled the whole image before cropping, so a wide
  strip covered to a square allocated an intermediate far larger
  than the source or the target. They now crop the source first
  and resize the crop.
- **Fixed: `open_oriented` read the whole file into memory** before
  the limit check. It now decodes through `open` and reads only
  the first megabyte for the EXIF tag.
- **Fixed: `open_unlimited` trusted the file extension**
  (`image::open`), unlike every other open path. It now sniffs the
  content, like `open`.
- **Fixed: pixel cap could be bypassed** when a header could not be
  read or understated the size. The decoded size is now checked
  again after decoding.
- **Fixed: `ImageManager::create`/`solid` ignored the configured
  limits** and used the crate defaults. They now clamp to the
  config, like reads do.
- **Fixed: inconsistent zero caps.** A `Limits` cap of `0` now
  means no cap everywhere (hand-built, config, environment);
  previously a hand-built `0` rejected everything in
  `check_dimensions` and clamped to 1 in `clamp_dimensions`.
  `Limits::no_limits()` therefore holds zeroes instead of
  `u32::MAX`/`u64::MAX`, and an absent cap is passed to the decoder
  as absent instead of as a strict `Some(u32::MAX)`.
- **Behaviour: `scale`/`dpr`** with a non-finite or non-positive
  factor now leave the image unchanged (previously NaN and
  negative factors produced a 1x1 image, infinity a clamped giant),
  matching `rupirate-spatie-image`. `resize_width`,
  `resize_height`, and `scale` now land on the exact requested
  size (subject to the limits) instead of fitting inside a box.
  A NaN focal point means the centre instead of the edge. A border
  that would pass the limits shrinks to the largest fitting size
  instead of the old halving loop's smaller size. `blur(0)` and
  `sharpen(0, _)` are no-ops instead of reaching the `image`
  crate, which panics on unsharpen sigma 0. `brightness` clamps to
  -255..255 and the sharpen threshold to 0..255.
- **Atomic saves.** `save` encodes first, writes a temporary file
  in the same directory, and renames it over the target, keeping
  an existing target's permissions. A symlink at the target is
  replaced, not followed. New `save_as`, `source_path`, and
  `save_in_place` (images opened from a file remember where).
- **New operations:** `rotate_degrees` / `rotate_degrees_on`
  (arbitrary angles, grown canvas), `cover_down`, `scale_down`,
  `gamma`, `colorize`, `hue`, `saturation`, `opacity`, `flatten`,
  `trim`, `fill`, `draw_rectangle`, `draw_circle`, `draw_line`,
  `draw_pixel`, `encode_base64`, `data_url`, `try_new`,
  `try_solid`, `new_with_limits`, `solid_with_limits`,
  `aspect_ratio`, `is_landscape`, `is_portrait`, `is_square`,
  `inner`, `into_inner`, `orient`, `orientation_of`.
- **Concept types:** `WatermarkPosition` with all nine positions
  (the old five-position `Position` is a deprecated alias),
  `Orientation` for the EXIF tag values, `Format::mime_type`,
  `Display`/`FromStr` for `Format` and `WatermarkPosition`, and
  `Limits::new` with `with_max_*` builders. `Format::from_name`
  tolerates a leading dot, whitespace, and `jpe`/`jfif`.
- **Config DX:** `parsed_default_format`, `try_default_format`,
  and `clamped_jpeg_quality` replace the confusing
  `default_format()` / `jpeg_quality()` methods, which shared
  names with the raw fields; the old names are deprecated
  aliases. `ImageManager` gains `encode_default`, `encode_as`,
  `save`, and `save_as`.
- **Structure:** the 1062-line `src/image.rs` god-file is split
  into `core.rs`, `transform.rs`, `effects.rs`,
  `watermark.rs`, `encode.rs`, and `position.rs`. No public API
  moved.
- Docs state the overlap with `rupirate-spatie-image` honestly:
  same limits and EXIF handling, different API shape, provider
  and config only here. Re-encoding strips EXIF/ICC metadata;
  that is now documented and tested as a privacy feature. Text
  rendering and AVIF remain unbuilt (font rasterizer and encoder
  dependencies), documented in Limitations.

- **Fixed: `Limits::clamp_dimensions` denial of service.** The
  pixel-cap correction decremented one pixel at a time, so an
  extreme aspect ratio (`u32::MAX` x 1) iterated hundreds of
  millions of times. It now shrinks the longer side analytically.
  Extreme `draw_rectangle`/`draw_circle` coordinates saturate
  instead of overflowing.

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
