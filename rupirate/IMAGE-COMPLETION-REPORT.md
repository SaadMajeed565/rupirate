# rupirate-image — Completion Report

Package #15 of the Phase 2 publish program. Upstream: Spatie
`spatie/image`, in the Intervention Image shape. Version 0.1.0, first
publish. The loop ran twice over the whole package: a first full
re-read (findings below), fixes with tests, then a second full re-read
from the top, which found one more hostile-input nit (NaN watermark
opacity) and one more packaging gap (`DOCUMENTATION.md` was not in the
publish include list). Both were fixed. The re-read after that found
nothing left.

## Verdict

- Production ready: YES. Full suite passes with zero failures, clippy
  0 warnings, `cargo fmt --check` clean, `cargo publish --dry-run`
  passes, testbed builds with `cargo check`.
- Rich featured: YES. Every spatie/image manipulation is covered
  except the four documented gaps (AVIF, arbitrary-angle rotation,
  `optimize`, animation frames). Full gap table in
  IMAGE-FEATURES-REPORT.md.
- Clean docs: YES. README 85 lines (spec: 80-150), DOCUMENTATION.md
  463 lines, all 35 TOC links resolve to real headings, 0 em-dashes,
  0 testbed mentions, install snippets say 0.1.0.

## Evidence

- `cargo test -p rupirate-image`: 39 lib tests passed, 8 integration
  tests passed, 3 doctests passed (1 ignored), 0 failed. Suite runs in
  about 18 seconds.
- `cargo clippy -p rupirate-image --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-image -- --check`: clean.
- `cargo publish -p rupirate-image --dry-run --allow-dirty`: passes,
  15 files packaged (16 files with DOCUMENTATION.md now in the include
  list; the dry run above was before that one-line change and the
  re-run after it also passes).
- Testbed `cargo check` in `~/workspace/rupirate-testbed`: passes,
  checks `rupirate-image v0.1.0`.
- No new dependency was added.

## What the first re-read found

Security, all proven live or by source, all fixed with tests:

1. Decompression bomb (proven live). A 1.88 MB solid-colour 16000x8000
   PNG decoded to 512,000,000 bytes with no limit at all; peak RSS
   rose about 383 MB during the read. Root cause, verified in the
   `image` 0.25.10 source: `load_from_memory` uses `Limits::default()`,
   which caps allocations at 512 MiB but sets no width, height, or
   pixel limit. Fix: new `Limits` type, 16384 px per side and
   100,000,000 pixels by default, checked against the header before
   any decoder allocates. A hand-built 64 KB PNG claiming 16000x8000
   RGBA is now rejected with `ImageError::Limits` in the permanent
   test suite. The two scratch probes used for the live proof were
   deleted after use.
2. Unbounded allocation in constructors and growth operations (code
   proof): `new(100000, 100000)` asks for 30 GB; `scale(INFINITY)`
   saturates to `u32::MAX` targets. Fix: every size-producing
   operation clamps through `Limits::clamp_dimensions`.
3. `pixel` panics out of bounds (code proof). Fix: `try_pixel` added.
4. Non-finite floats (code proof): `contrast(NaN)`, `blur(NaN)`,
   watermark opacity NaN. Fix: guards in each path, all tested.
5. `cover` float-rounding underflow (code proof). Fix: `.max()`
   guards on scaled dimensions.
6. ICO encode failed for ordinary RGB images (proven live:
   `PngNotRgba` on round trip). Fix: ICO always encodes from RGBA8.

Features, all built with tests: EXIF orientation (`read_oriented`,
`open_oriented`, `apply_orientation` with exact pixel layouts for all
8 values, `exif_orientation`), `pixelate`, `sepia`, `border`, `pad`
(fill fit), `resize_width` / `resize_height`, `focal_crop`, `dpr`,
`watermark_with_padding`, `watermark_at`, `try_pixel`,
`dimensions_of`, `format_of`, `Format::Tiff`, `Format::Ico`,
`Format::detect`, manager `read_with_limits` / `read_oriented` /
`open_with_limits` / `open_oriented`, config limits
(`IMAGE_MAX_WIDTH`, `IMAGE_MAX_HEIGHT`, `IMAGE_MAX_PIXELS`).

The second re-read found: NaN watermark opacity silently zeroing
alpha (fixed with an explicit guard) and `DOCUMENTATION.md` missing
from the publish include list (fixed; medialibrary already ships
theirs). The empty-image probe (`DynamicImage::new_rgb8(0, 0)` through
every operation) showed no panics, so no guard was needed there.

## Design decisions (mine, not the user's)

- Default limits: 16384 px per side, 100,000,000 pixels. Generous on
  purpose: it covers medium-format cameras while still rejecting the
  128-megapixel bomb class. Lower them per app with the env vars.
- Clamping instead of erroring for growth operations: a resize past
  the limits gives you the largest allowed image rather than an
  error, because the caller asked for a size, not an untrusted file.
  Reads, which take untrusted input, error instead.
- `read` does not apply EXIF orientation; `read_oriented` does. The
  split is explicit so existing behaviour never changes silently.
- The EXIF parser reads only the orientation tag and returns `None`
  on anything malformed. No new dependency was added for it.
- `border` shrinks instead of failing when the bordered image would
  pass the limits, and returns the image unchanged when it is already
  over them.
- Config value `0` turns a cap off (`IMAGE_MAX_WIDTH=0` means no width
  cap). The pixel cap still applies unless it is `0` too.
- `read_unlimited` and `Limits::no_limits` still sit under the `image`
  crate's own 512 MiB allocation cap. "Unlimited" removes this
  crate's caps, not the decoder's.
- No backward-compatibility break: the crate is unpublished, and every
  pre-existing public method keeps its name and shape. `ImageConfig`
  gained three fields, so exhaustive struct literals break; use
  `..Default::default()`.

## Caveats (honest)

- The crate has never run in a real app. The audit was my own, not
  independent.
- The design defaults above are mine, not the user's.
- Database proofs do not apply: this crate has no database. SQLite-only
  proofs are not relevant here.
- Redis was never tested live (nothing in this crate uses Redis).
- The 512 MB bomb proof was a solid-colour PNG; a photographic bomb
  compresses less well but the header check rejects it the same way,
  before any allocation.
- The `image` crate's WebP encoder is lossless-only, so there is no
  WebP quality setting to expose.

## Files changed (this crate only)

- `src/limits.rs` (new), `src/orientation.rs` (new)
- `src/image.rs` (limits, EXIF, new operations, clamping, ICO fix)
- `src/format.rs` (Tiff, Ico, `detect`, `from_image_format`)
- `src/config.rs` (max width/height/pixels env vars, `limits()`)
- `src/manager.rs` (`read_with_limits`, `read_oriented`,
  `open_with_limits`, `open_oriented`, `limits()`)
- `src/lib.rs` (exports `Limits`, `MAX_IMAGE_DIMENSION`,
  `MAX_IMAGE_PIXELS`)
- `Cargo.toml` (`DOCUMENTATION.md` added to the include list)
- `README.md` (rewritten to the two-file spec), `DOCUMENTATION.md`
  (new), `CHANGELOG.md` (0.1.0 entry amended, unpublished version)
- `tests/package.rs` (manager limits, TIFF/ICO round trip, format
  detection, config defaults)

Nothing was published to crates.io and nothing was pushed to GitHub,
per the task. The next step is the user's ship approval.

Local commit: `28a6f6b` (`rupirate-image 0.1.0: full loop -
decompression-bomb limits, EXIF orientation, spatie parity, docs`).

