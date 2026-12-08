# rupirate-spatie-image — Features Report

Upstream: Spatie `spatie/image` v3 for Laravel PHP, verified against the
live docs at spatie.be (resizing, watermark, basic usage) and the
DeepWiki manipulation index on 2026-12-08. The comparison below is
against the v3 manipulation list: `width`, `height`, `resize`, `fit`
(Contain, Max, Fill, FillMax, Stretch, Crop), `crop`, `focalCrop`,
`manualCrop`, `background`, `border`, `watermark`, `blur`, `sharpen`,
`pixelate`, `greyscale`, `sepia`, `brightness`, `contrast`, `gamma`,
`colorize`, `flip`, `orientation`, `optimize`, `text`, `quality`,
`format`, `save`, `base64`, `dpr`.

## Gaps found in the first re-read, all built

| Upstream feature | Status before | What was built |
|---|---|---|
| `fit` modes | Only Max (`fit` never enlarges) | `Fit` enum (Contain, Max, Fill, FillMax, Stretch, Crop) + `fit_mode`; `background(rgb)` for the Fill modes, white by default |
| `crop` by position | Missing (only exact coordinates, strict error) | `crop_position(w, h, CropPosition)` with all nine positions, window clamped to the image |
| `manualCrop` | Missing as such (`crop` used a different argument order) | `manual_crop(w, h, x, y)` in upstream argument order; existing `crop(x, y, w, h)` kept for back-compat |
| `focalCrop` | Missing | `focal_crop(w, h, fx, fy)` 0.0-1.0 per axis, clamped, scale-up-first; `focal_crop_zoom` with zoom clamped 1.0-100.0 |
| `background` | Missing | `background(rgb)` setter, used by Fill and FillMax |
| `border` | Missing | `border(size, rgb)` (Expand) + `border_with_type` with `BorderType::{Expand, Overlay, Shrink}` |
| `sharpen` | Missing | `sharpen(amount)` 0-100, mapped to unsharpen sigma 0-5; 0 is a no-op (the image crate panics on sigma 0) |
| `pixelate` | Missing | `pixelate(block)`, downscale + nearest-neighbour upscale |
| `sepia` | Missing | `sepia()`, standard sepia matrix, exact values tested |
| `greyscale` | Missing (only `grayscale`) | `greyscale()` alias |
| `invert` | Missing | `invert()` |
| `gamma` | Missing | `gamma()` 0.1-10.0, non-finite and non-positive values ignored |
| `colorize` | Missing | `colorize(r, g, b)` each -100..100, saturating |
| `flip` both | Missing | `flip_both()` |
| `orientation` / auto-orient | Missing | `load_oriented` / `from_bytes_oriented`, `apply_orientation` (all 8 values, exact pixel layouts tested), `exif_orientation`; hand-rolled minimal EXIF parser in `src/orientation.rs` (JPEG APP1 + bare TIFF, both byte orders, SHORT and LONG tags, fully bounds-checked, truncated input returns `None`). No new dependency |
| `orientation(-90)` | Missing | `rotate_degrees(i16)` accepts -90; existing `rotate(u16)` kept |
| `watermark` positions, padding, size, opacity | Only fixed x/y, full opacity, no positions | `AlignPosition` (9 positions), `WatermarkOptions` builder (position, padding, padding_xy, opacity, size), `watermark_position`, `watermark_with_options`; mark scaled down to fit first, opacity applied to alpha, coordinates clipped |
| `format` | Missing (extension only) | `Format` enum (Png, Jpeg, Gif, Webp, Bmp, Tiff, Ico) + `from_name`, `from_path`, `extension`, `mime_type`, `detect` (magic bytes); `Image::format`, `encode`, `to_bytes` |
| `base64` | Missing | `base64()` data URI in the set format or PNG |
| `dpr` / scale | Missing | `scale(factor)`, `dpr(factor)`; non-finite or non-positive factor leaves the image unchanged |
| `new` / `solid` constructors | Missing | `Image::new`, `Image::solid`, both clamped to the limits |
| `dimensions_of` / `format_of` | Missing | Header-only `dimensions_of`, content-based `format_of` |
| `try_pixel` | Missing (`pixel` panics out of bounds) | `try_pixel` returns `Option`; `pixel` documents the panic; `dimensions()` and `rgba8_bytes()` added |
| TIFF / ICO output | Missing (`save` rejected them) | Both encode through the `image` crate defaults, verified by round-trip tests; ICO over 256x256 fails |
| `save` with no extension | Error | Uses the format set with `format()` as a fallback |

## Security gaps found in the first re-read, all fixed

| Issue | Proof | Fix |
|---|---|---|
| Decompression bomb: `load` / `from_bytes` decoded with no dimension or pixel limit | Code proof: plain `image::open` / `load_from_memory`; the `image` crate caps allocations at 512 MiB only | New `Limits` type (`src/limits.rs`, same defaults as rupirate-image: 16384 px per side, 100,000,000 pixels). Header checked before any decoder allocates; `load_with_limits` / `from_bytes_with_limits` for per-call limits; `load_unlimited` / `from_bytes_unlimited` for trusted input only; new `ImageError::TooLarge`. Proven live with a hand-built 64 KB PNG claiming 16000x8000 |
| `load_with_limits` read the whole file into memory before checking limits | Code proof: `std::fs::read` first, then the header check | Rewritten to stream: `ImageReader::open` + `into_dimensions` check, then decode with `reader.limits`. A multi-GB hostile file now fails from its header instead of OOMing the read |
| `crop` u32 overflow: `x + width` panics in debug (wraps in release) | Live probe in the first re-read: `crop(u32::MAX, 0, 10, 10)` | All comparisons use `u64` math |
| `blur(NaN)` / `contrast(NaN)` passed NaN into the image crate | Code proof: values passed through unguarded | `clamp_sigma` maps NaN to 0 (blur is a no-op at 0); `contrast` ignores non-finite values; `brightness` clamped to -255..255; `sharpen(0)` returns unchanged (unsharpen panics on sigma 0) |
| `save` truncated the output file before encoding | Code proof: JPEG path called `File::create` before `encode_image` | Every format now encodes to bytes first, then writes with one `fs::write`. Proven: a failed ICO encode leaves an existing file byte-identical |
| Zero-dimension images (via `from_dynamic`) could panic in resize, fit, crop, pixelate, border, watermark | Code proof: `resize_exact` / `crop_imm` / `thumbnail` on a 0-wide buffer | Guards on `resize`, `fit_mode`, `crop_position`, `pixelate`, `border_with_type`, `watermark`, `watermark_with_options`; tested with a 0x10 image through every op |
| `load_oriented` read the whole file to find EXIF | Code proof: `std::fs::read` of the full file | Reads only the first 1 MiB for the tag; pixels decode through `load` |

## Deliberately not built

| Upstream feature | Reason |
|---|---|
| Arbitrary-angle `rotate` | The `image` crate only turns in quarter steps; arbitrary angles need an affine transform (`imageproc` or hand-rolled). Documented in Limitations. `rotate` / `rotate_degrees` cover 90/180/270/-90 |
| `text()` | Upstream v3.4 renders text, but it needs a font file and this crate bundles none. No font is in the local registry cache to embed. Documented in Limitations |
| `optimize()` | Belongs to `rupirate-image-optimizer`, which shells out to `jpegoptim` / `pngquant` / `gifsicle` / `svgo`. Duplicating it here would couple the crates. Documented in Limitations with a pointer to that crate |
| AVIF format | Needs the `avif` feature of the `image` crate (ravif encoder, heavy dependency). `from_name("avif")` and `detect` return `None`. Documented in Limitations |
| Animated GIF / WebP frames | The `image` crate decodes the first frame only through the path this crate uses. Documented in Limitations |
| ICC profiles and EXIF preservation on re-encode | The `image` crate does not carry EXIF/ICC through a decode/encode round trip. Only the orientation tag is read. Documented in Limitations |
| `width()` / `height()` as setters | Impossible without breaking the existing `width()` / `height()` getters that return `u32`. `width_to` / `height_to` are the setters, documented as upstream's `width()` / `height()` |

## Workspace overlap, stated honestly

- `rupirate-image` is the fuller sibling (framework integration, provider, config, manager, same limits, same EXIF parser, same ops, plus `encode` per-format quality and a `Format` with quality). This crate is the thin Spatie-shaped sibling: framework-free, no provider, no config, no database, and it now has the same bomb limits and the same EXIF handling, because a library that decodes untrusted images without limits is unsafe no matter how thin it is. Neither crate depends on the other; the `Limits` and EXIF parser code is duplicated across the two crates (about 300 lines) because both crates publish standalone and neither may depend on the other without pulling the framework in.
- `rupirate-medialibrary` does not depend on this crate. It builds its own conversion chains directly on the `image` crate. This crate is the general-purpose manipulation API; medialibrary is the media-library pipeline. Folding medialibrary onto this crate would change its conversion behaviour, so it was left alone.
- `rupirate-image-optimizer` is complementary, not overlapping: it shrinks finished files with external binaries. This crate never shells out.

## New dependencies

One: `base64 = "0.22"`, for `Image::base64` data URIs (upstream Spatie's `base64()`). Version 0.22.1 was already in the workspace lockfile via medialibrary, so no new crate entered the tree. The EXIF parser is hand-written in `src/orientation.rs` specifically to avoid adding a dependency for one tag. TIFF and ICO come from the `image` crate's default features, already in the tree. The `image` crate stays at 0.25.

## Design decisions (mine, not the user's)

- Limits default to 16384 px per side and 100,000,000 pixels, copied from rupirate-image so the two siblings agree on what "too big" means.
- `resize()` keeps its original stretch semantics (upstream `Fit::Stretch`); the aspect-preserving behaviour lives in `fit_mode(Fit::Contain)`. Changing `resize` would have broken the crate's existing tests and callers.
- `crop()` keeps its original strict behaviour (error past the edge); `crop_position()` clamps instead, matching the two upstream methods' different contracts.
- `sharpen(amount)` maps 0-100 to unsharpen sigma 0-5 (amount / 20). The mapping is arbitrary but documented; upstream's 0-100 has no direct equivalent in the `image` crate.
- `focal_crop` takes focal points as 0.0-1.0 (matching rupirate-image), not upstream's 0-100 percent, and `focal_crop_zoom` takes zoom as a factor (2.0 = 200 percent) rather than upstream's 1-100 integer.
- `background` defaults to white. Upstream's default fill colour is driver-dependent and undocumented; white is the documented default here.
- `format_of` reports JPEG quality as 85 always, because detection cannot read the quality a JPEG was encoded with. Documented in Limitations.
- `load_oriented` reads only the first 1 MiB of a file to find the EXIF tag. Documented in Limitations.
