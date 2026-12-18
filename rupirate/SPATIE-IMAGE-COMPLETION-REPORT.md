# rupirate-spatie-image — completion report (Phase A batch D, 2026-12-15)

Version 0.1.5 -> 0.2.0 (local only, not published/pushed). Facade
constraint updated 0.1 -> 0.2 in `rupirate/Cargo.toml`. Partial work
from two earlier attempts was found in the tree, re-read line by
line, verified, and completed; it was not trusted blind.

## API before/after

- Before: one 2145-line `src/lib.rs` god-file; identical
  `CropPosition` and `AlignPosition` enums; encode failures
  flattened into `InvalidArgument` strings; `DOCUMENTATION.md`
  missing from the publish include list.
- After: concept modules (`core`, `transform`, `effects`,
  `watermark`, `encode`, `format`, `position`, `error`, `limits`,
  `orientation`), no public path moved. One `Position` concept
  (`CropPosition`/`AlignPosition` deprecated aliases), `Orientation`,
  `Fit`/`Position`/`BorderType`/`Format` Display+FromStr,
  `Format::quality`/`with_quality`/`Default`, `Limits::new` +
  `with_max_*` builders, `WatermarkOptions::width`/`height`
  builders. New operations: `rotate_by`, `hue`, `saturation`,
  `opacity`, `flatten`, `trim`, `fill`, `draw_rectangle`,
  `draw_circle`, `draw_line`, `draw_pixel`, `data_uri`,
  `base64_raw`, `try_new`, `try_solid`, `aspect_ratio`,
  `is_landscape`/`is_portrait`/`is_square`, `jpeg_quality`,
  `output_format`, `background_color`, `inner`, `orient`,
  `orientation_of`, `source_path`, `save_in_place`. Every public
  transform/effect/watermark method now has a doc comment.
- Breaking: `ImageError` is `#[non_exhaustive]` and encode failures
  are the new `ImageError::Encoding { source }`; a zero-sided
  `crop` is now an `InvalidArgument` error; a `Limits` cap of `0`
  means no cap everywhere (previously a hand-built `0` rejected
  everything or clamped to 1), so `Limits::no_limits()` holds
  zeroes. Deprecated aliases keep the old type names working.

## Defects fixed

- Cover/focal intermediate allocation: `Fit::Crop` and
  `focal_crop` upscaled the whole image before cropping (a wide
  strip to a square allocated far more than source or target).
  They now crop the source first and resize the crop.
- `load_unlimited` trusted the file extension (`image::open`);
  it now sniffs content like `load`.
- Pixel cap bypass when a header could not be read or understated
  the size: decoded size is checked again after decoding.
- Watermark width-only/height-only resize computed the other side
  without clamping; both sides are clamped now.
- `Format::detect` false positives: the `image` crate's guesser
  trusts the two-byte BMP magic, so text starting with `BM`
  detected as BMP (proved by a failing test in this pass). BMP
  detection now validates reserved bytes, DIB header size, and
  data offset.
- `Limits::clamp_dimensions` denial of service: the pixel-cap
  correction decremented one pixel at a time, so
  `clamp_dimensions(u32::MAX, 1)` iterated ~555M times. It now
  shrinks the longer side analytically (regression test).
- Extreme `draw_rectangle`/`draw_circle` coordinates overflowed
  `i64` arithmetic; they saturate, and circle distance is
  computed in `i128`. `draw_line` clipping moved from `f64`
  Liang-Barsky (which lost segments at extreme coordinates to
  rounding) to exact `i128` rationals.
- Saves are atomic: encode first, temp file in the same
  directory (`create_new`), rename over the target, existing
  permissions kept, a symlink at the target is replaced not
  followed.
- NaN focal point means centre (was the edge); oversized border
  shrinks to the largest fitting size; oversized watermark
  padding clamps inside the image.

## Features

- Rich-featured against upstream `spatie/image` v3 shape: six
  fits, crop by position/coordinates/focal point with zoom,
  watermark options, effects, arbitrary-angle rotation.
- Blocked, documented in Limitations: text rendering (font
  rasterizer dependency), `optimize()` (belongs to
  `rupirate-image-optimizer`), AVIF (heavy encoder dependency),
  animation frames beyond the first. Re-encoding strips
  EXIF/ICC metadata; documented and tested as a privacy feature.

## Overlap with rupirate-image

Same limits and EXIF handling, different API shape; provider,
config, and manager exist only in `rupirate-image`. Both docs
state this honestly. Recommendation: keep both (user decision;
not merged or deleted). The duplication of limits/EXIF code is
the cost of both publishing standalone without the framework-free
crate depending on the framework one. If that ever changes, a
shared internal core crate is the clean merge path, not deleting
either public API.

## Tests

Verified in an isolated crate copy with a private target
(workspace build lock was starved by other batches, then the VM
hit its disk quota): 66 lib + 6 integration + 1 doctest passed,
0 failed. `cargo clippy --all-targets` clean in the same copy.
`cargo fmt` applied.

## Caveats

- Audit was my own, not independent; crate not run in a real app.
- Facade check `cargo check -p rupirate --features
  image,spatie_image` passes in the workspace.
  `cargo publish --dry-run` was not run (VM disk quota and build
  lock contention); include list and standalone
  version/edition/license were verified by reading Cargo.toml.
