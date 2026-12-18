# Changelog

## 0.2.0 — 2026-12-17

- Deprecated: this name was frozen at 0.1.5 when the crate renamed
  to `rupirate-image-manipulation` at 0.2.0; that crate has now
  merged into `rupirate-image` 0.4.0, whose
  one `Image` type carries both the Spatie-style load/chain/save
  vocabulary and the Intervention-style read/encode vocabulary. A
  plain `rupirate-image` install is framework-free (the Laravel
  Rust provider sits behind its `laravel` feature), so migrating
  pulls in no framework. This release is a re-export shim over
  `rupirate_image::*` so existing code keeps compiling as far as
  the merged API allows; it will not receive new features or
  fixes. Migrate by depending on `rupirate-image = "0.4"` and
  changing `rupirate_spatie_image::` to `rupirate_image::`.
- Breaking, where the merged crates disagreed (the shim cannot
  hide these; the README has the full table): `Format::Webp` is
  `Format::WebP`; `resize(w, h)` fits inside the box keeping the
  aspect ratio and the old exact-stretch behaviour is
  `resize_exact(w, h)`; `sharpen(amount)` is
  `sharpen_amount(amount)` and `sharpen` takes `(sigma,
  threshold)`; `watermark(mark, x, y)` is
  `watermark_at(mark, x, y, 1.0)` (which also scales an oversized
  mark down to fit, where the old form clipped it) and `watermark`
  takes `(mark, position, opacity)`; strict
  `rotate_degrees(i16) -> Result` is `rotate_quarter`, and
  `rotate_degrees` takes any finite `f32` angle returning `Self`.
  `crop(x, y, w, h) -> Result` and the `ImageError` variants are
  unchanged.
- Behaviour: the default JPEG quality is 90, not 85
  (`jpeg_quality()`, `Format::from_name`/detection, and saving a
  `.jpg` with no `quality` call); call `.quality(85)` to keep the
  old save quality. An explicit `format(Format::Jpeg { quality })`
  now stands as given instead of being replaced by the chain
  quality. Base64 output no longer uses the `base64` crate; the
  output is identical.

## 0.2.0 as rupirate-image-manipulation — 2026-12-15

Published under the new name only; this name stayed frozen at 0.1.5 until the deprecation release above.

- **Renamed:** this crate was `rupirate-spatie-image` up to 0.1.5. From 0.2.0 it publishes under the new name `rupirate-image-manipulation` (facade feature and module `image_manipulation`, direct crate `rupirate_image_manipulation`). The version carries over at 0.2.0 rather than restarting at 0.1.0, because the API changes below break the 0.1.x line and a fresh 0.1.0 would hide that. The old name stays frozen on crates.io at 0.1.5; it is not yanked and gets no further releases.

Phase A quality sweep. Minor bump: new API and behaviour fixes;
deprecated aliases keep the old names working.

- **Fixed: cover/focal intermediate allocation.** `Fit::Crop` and
  `focal_crop` upscaled the whole image before cropping, so a wide
  strip fitted to a square allocated an intermediate far larger
  than the source or the target. They now crop the source first
  and resize the crop.
- **Fixed: `load_unlimited` trusted the file extension**
  (`image::open`), unlike every other load path. It now sniffs the
  content, like `load`. `from_bytes_unlimited` takes the same
  limits path, so the allocation cap applies uniformly.
- **Fixed: pixel cap could be bypassed** when a header could not
  be read or understated the size. The decoded size is now
  checked again after decoding.
- **Fixed: watermark size options could exceed the limits.** A
  width-only or height-only watermark resize computed the other
  side without clamping it; both sides are now clamped.
- **Fixed: `Format::detect` false positives.** Hand-rolled magic
  prefixes called any text file starting with `BM` a BMP. Detection
  now uses the `image` crate's format guesser, like
  `rupirate-image`.
- **Fixed: inconsistent zero caps.** A `Limits` cap of `0` now
  means no cap everywhere; previously a hand-built `0` rejected
  everything in `check_dimensions` and clamped to 1 in
  `clamp_dimensions`. `Limits::no_limits()` therefore holds zeroes
  instead of `u32::MAX`/`u64::MAX`, and an absent cap is passed to
  the decoder as absent instead of as a strict `Some(u32::MAX)`.
- **Behaviour:** a NaN focal point means the centre instead of the
  edge. A border that would pass the limits shrinks to the largest
  fitting size instead of the old halving loop's smaller size.
  Oversized watermark padding clamps inside the image instead of
  sliding the mark partly off-canvas.
- **Atomic saves.** `save` encodes first, writes a temporary file
  in the same directory, and renames it over the target, keeping
  an existing target's permissions. A symlink at the target is
  replaced, not followed. New `source_path` and `save_in_place`
  (upstream's argument-less `save()`).
- **New operations:** `rotate_by` (arbitrary angles, grown
  canvas), `hue`, `saturation`, `opacity`, `flatten`, `trim`,
  `fill`, `draw_rectangle`, `draw_circle`, `draw_line`,
  `draw_pixel`, `data_uri`, `base64_raw`, `try_new`, `try_solid`,
  `aspect_ratio`, `is_landscape`, `is_portrait`, `is_square`,
  `jpeg_quality`, `output_format`, `background_color`, `inner`,
  `orient`, `orientation_of`, and `width`/`height` builders on
  `WatermarkOptions`.
- **Concept types:** one `Position` replaces the identical
  `CropPosition` and `AlignPosition` enums (both remain as
  deprecated aliases), `Orientation` names the EXIF tag values,
  `Format` gains `quality`, `with_quality`, `Default`, and
  `Display`/`FromStr`, `Fit`/`Position`/`BorderType` gain
  `Display`/`FromStr`, and `Limits::new` with `with_max_*`
  builders constructs limits without struct literals.
  `Format::from_name` tolerates a leading dot, whitespace, and
  `jpe`/`jfif`.
- **Errors:** encode failures are the new
  `ImageError::Encoding { source }`, keeping the codec error as
  the source instead of flattening it into `InvalidArgument`
  strings; `ImageError` is now `#[non_exhaustive]`.
- **Structure:** the 2145-line `src/lib.rs` god-file is split
  into `core.rs`, `transform.rs`, `effects.rs`,
  `watermark.rs`, `encode.rs`, `format.rs`, `position.rs`, and
  `error.rs`. No public API moved. `DOCUMENTATION.md` is now in
  the publish include list; it was missing, so the published
  crate shipped without the guide its README links to.
- Docs state the overlap with `rupirate-image` honestly: same
  limits and EXIF handling, different API shape, provider and
  config only there. Re-encoding strips EXIF/ICC metadata; that
  is now documented and tested as a privacy feature. Text
  rendering, `optimize()`, and AVIF remain unbuilt (font
  rasterizer and encoder dependencies; optimization belongs to
  `rupirate-image-optimizer`), documented in Limitations.

- **Fixed: `Limits::clamp_dimensions` denial of service.** The
  pixel-cap correction decremented one pixel at a time, so an
  extreme aspect ratio (`u32::MAX` x 1) iterated hundreds of
  millions of times. It now shrinks the longer side analytically.
  Extreme `draw_rectangle`/`draw_circle` coordinates saturate
  instead of overflowing, a zero-sided `crop` is an
  `InvalidArgument` error, and every public transform/effect/
  watermark method now carries a doc comment.

## 0.1.5 — 2026-12-09

- Docs only: README.md and DOCUMENTATION.md links to DOCUMENTATION.md and LICENSE now use absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.1.4 — 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

## 0.1.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::spatie_image::`); the import-path note now says direct installs use `rupirate_spatie_image::`.

All notable changes to `rupirate-image-manipulation` will be documented in this file.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, with the direct install as the alternative.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-08

- Initial release: Spatie-style fluent image manipulation (spatie/image v3 shape) on the `image` crate. All six `Fit` modes, crop by position, exact coordinates, and focal point with zoom, watermarks with position, padding, size, and opacity, borders in three types, blur, sharpen, pixelate, grayscale, sepia, invert, brightness, contrast, gamma, and colorize, EXIF auto-orientation, format control with TIFF and ICO, base64 data URIs, and decompression-bomb limits on every load.
