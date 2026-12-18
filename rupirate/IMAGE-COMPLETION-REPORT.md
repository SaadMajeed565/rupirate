# rupirate-image — completion report (Phase A batch D, 2026-12-15)

Version 0.2.1 -> 0.3.0 (local only, not published/pushed). Facade
constraint updated 0.2 -> 0.3 in `rupirate/Cargo.toml`. Partial work
from two earlier attempts was found in the tree, re-read line by
line, verified, and completed; it was not trusted blind. Framework
APIs (provider, config section, registrar singleton) verified
against the installed laravel-rust 0.3.0 source and by compiling
the integration tests against it.

## API before/after

- Before: one 1062-line `src/image.rs` god-file; five-position
  `Position`; config methods `default_format()`/`jpeg_quality()`
  sharing names with the raw fields they parsed/clamped.
- After: concept modules (`core`, `transform`, `effects`,
  `watermark`, `encode`, `position`, `format`, `limits`,
  `orientation`, `config`, `manager`, `provider`), no public path
  moved. `WatermarkPosition` with all nine positions (`Position`
  deprecated alias), `Orientation`, `Format::mime_type`,
  Display/FromStr for `Format` and `WatermarkPosition`,
  `Limits::new` + `with_max_*` builders. Config DX:
  `parsed_default_format`, `try_default_format`,
  `clamped_jpeg_quality` (old names deprecated aliases).
  `ImageManager` gains `encode_default`, `encode_as`, `save`,
  `save_as`. New operations: `rotate_degrees`/`rotate_degrees_on`,
  `cover_down`, `scale_down`, `gamma`, `colorize`, `hue`,
  `saturation`, `opacity`, `flatten`, `trim`, `fill`,
  `draw_rectangle`, `draw_circle`, `draw_line`, `draw_pixel`,
  `encode_base64`, `data_url`, `try_new`, `try_solid`,
  `new_with_limits`, `solid_with_limits`, `aspect_ratio`,
  `is_landscape`/`is_portrait`/`is_square`, `inner`, `into_inner`,
  `orient`, `orientation_of`, `save_as`, `source_path`,
  `save_in_place`.
- Behaviour changes called out in the changelog: `scale`/`dpr`
  with a non-finite or non-positive factor leave the image
  unchanged (was 1x1 or a clamped giant); `resize_width`,
  `resize_height`, and `scale` land on the exact requested size;
  NaN focal point means centre; oversized border shrinks to the
  largest fitting size; `blur(0)`/`sharpen(0, _)` are no-ops
  (the `image` crate panics on unsharpen sigma 0); a `Limits`
  cap of `0` means no cap everywhere, so `Limits::no_limits()`
  holds zeroes.

## Defects fixed

- Cover/focal intermediate allocation: `cover` and `focal_crop`
  upscaled the whole image before cropping. They now crop the
  source first and resize the crop.
- `open_oriented` read the whole file into memory before the
  limit check; it now decodes through `open` and reads only the
  first megabyte for the EXIF tag.
- `open_unlimited` trusted the file extension (`image::open`);
  it now sniffs content like every other open path.
- Pixel cap bypass when a header could not be read or understated
  the size: decoded size is checked again after decoding.
- `ImageManager::create`/`solid` ignored the configured limits
  and used crate defaults; they now clamp to the config.
- `Format::detect` BMP false positive: the `image` crate's
  guesser trusts the two-byte BMP magic, so text starting with
  `BM` detected as BMP. BMP detection now validates reserved
  bytes, DIB header size, and data offset.
- `Limits::clamp_dimensions` denial of service: the pixel-cap
  correction decremented one pixel at a time, so
  `clamp_dimensions(u32::MAX, 1)` iterated ~555M times. It now
  shrinks the longer side analytically (regression test).
- Extreme `draw_rectangle`/`draw_circle` coordinates overflowed
  `i64` arithmetic; they saturate, and circle distance is
  computed in `i128`. `draw_line` clipping moved from `f64`
  Liang-Barsky (which lost segments at extreme coordinates) to
  exact `i128` rationals.
- Saves are atomic: encode first, temp file in the same
  directory (`create_new`), rename over the target, existing
  permissions kept, a symlink at the target is replaced not
  followed. Save paths are caller-supplied by design; the docs
  do not present them as safe for untrusted input.

## Features

- Rich-featured against Intervention Image's shape: resize fits,
  focal crop, nine-position watermarks, arbitrary-angle rotation,
  colour/tone effects, shape drawing, seven encodings, EXIF
  orientation, manager + config + provider.
- Blocked, documented in Limitations: text rendering (font
  rasterizer dependency), AVIF (heavy encoder dependency),
  animation frames beyond the first, optimisation (belongs to
  `rupirate-image-optimizer`). Re-encoding strips EXIF/ICC
  metadata; documented and tested as a privacy feature.

## Overlap with rupirate-spatie-image

Same limits and EXIF handling, different API shape; provider,
config, and manager exist only here. Both docs state this
honestly. Recommendation: keep both (user decision; not merged
or deleted). The duplicated limits/EXIF code is the cost of both
publishing standalone without the framework-free sibling
depending on this framework crate. If that ever changes, a
shared internal core crate is the clean merge path.

## Tests

Workspace: 68 lib + 10 integration + 3 doctests passed
(1 doctest ignored), 0 failed. `cargo clippy --all-targets`
clean, `cargo fmt` applied. Facade check
`cargo check -p rupirate --features image,spatie_image` passes,
which also covers the sibling's facade feature. One inherited
test asserted hue rotation in HSV terms (green > 200); the
`image` crate rotates in YIQ space (green ~113), so the
assertion now checks green-dominance.

## Caveats

- Audit was my own, not independent; crate not run in a real app.
- `cargo publish --dry-run` was not run (VM disk quota and build
  lock contention during this pass); include list and standalone
  version/edition/license were verified by reading Cargo.toml.
