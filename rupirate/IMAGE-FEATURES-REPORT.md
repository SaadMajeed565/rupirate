# rupirate-image — Features Report

Upstream: Spatie `spatie/image` for Laravel PHP (with the fluent shape of
Intervention Image v3, which the crate's README names). The comparison
below is against the spatie/image manipulation list: `width`, `height`,
`fit` (Contain, Max, Fill, Stretch, Crop), `crop`, `focalCrop`,
`manualCrop`, `watermark`, `format`, `quality`, `sharpen`, `blur`,
`pixelate`, `greyscale`, `sepia`, `border`, `background`, `orient`,
`optimize`, `dpr`. This crate is the Intervention-shaped API the
workspace already had, extended to cover that list.

## Gaps found in the first re-read, all built

| Upstream feature | Status before | What was built |
|---|---|---|
| `orient` (EXIF auto-rotation) | Missing. `read` returned pixels exactly as stored, so phone photos stayed sideways | `read_oriented` / `open_oriented`, `apply_orientation` (all 8 values, exact pixel layouts tested), `exif_orientation`. Hand-rolled minimal EXIF parser in `src/orientation.rs` (JPEG APP1 + bare TIFF, both byte orders, SHORT and LONG tags, fully bounds-checked, truncated input returns `None`). No new dependency: the `exif` crate is not in the local registry cache |
| `pixelate` | Missing | `pixelate(block)`, downscale + nearest-neighbour upscale |
| `sepia` | Missing | `sepia()`, standard sepia matrix, exact values tested |
| `border` | Missing | `border(size, rgb)`, shrinks instead of failing when the result would pass the limits |
| `background` / `fit(Fill)` | Missing | `pad(width, height, rgb)`, fit inside then centre on a colour canvas |
| `fit(Contain/Max/Stretch/Crop)` | Partly there (`resize`, `thumbnail`, `resize_exact`, `cover`) | All five now named and covered; `resize` is Contain, `thumbnail` is Max, `resize_exact` is Stretch, `cover` is Crop, `pad` is Fill |
| `width` / `height` (one side) | Missing | `resize_width`, `resize_height` |
| `focalCrop` | Missing | `focal_crop(width, height, fx, fy)`, focal point 0.0-1.0 per axis, clamped, window clamped to the image |
| `dpr` | Missing | `dpr(factor)`, same as `scale` |
| Watermark sizing and placement | Only fixed 10 px padding and five positions | `watermark_with_padding` (padding in px), `watermark_at` (exact x/y, clipped, never panics) |
| `format` coverage | PNG, JPEG, GIF, WebP, BMP only | `Format::Tiff` and `Format::Ico` added (both encode through the `image` crate's default features, verified by round-trip tests). `Format::detect` added: content-based detection via magic bytes, not the file name |
| `quality` for other formats | Undocumented | Documented: quality only affects JPEG; WebP encodes losslessly |
| Header inspection | Missing | `dimensions_of` (header-only read) and `format_of` (content detection) |
| Safe pixel read | `pixel` panics out of bounds | `try_pixel` returns `Option`; `pixel` now documents the panic |

## Security gaps found in the first re-read, all fixed

| Issue | Proof | Fix |
|---|---|---|
| Decompression bomb: `read` had no dimension or pixel limit. The `image` crate's `Limits::default()` caps allocations at 512 MiB and sets no width, height, or pixel limit | Live probe: a 1.88 MB solid-colour 16000x8000 PNG decoded to 512,000,000 bytes; peak RSS rose ~383 MB during the read. A hand-built 64 KB PNG claiming 16000x8000 RGBA was also decoded without any limit check | New `Limits` type (`src/limits.rs`): 16384 px per side, 100,000,000 pixels by default. Every `read`/`open` reads the header first (`into_dimensions`) and rejects over-limit images before any decoder allocates. The `image` crate's 512 MiB allocation cap stays on as a second layer. `read_with_limits` / `open_with_limits` for per-call limits, `read_unlimited` / `open_unlimited` for trusted input only |
| `Image::new` / `solid` / `resize` / `scale` could allocate without bound (`new(100000, 100000)` asks for 30 GB) | Code proof: `DynamicImage::new_rgb8` allocates `w * h * 3` unconditionally; `scale(f32::INFINITY)` saturates to `u32::MAX` targets | Every size-producing operation clamps through `Limits::clamp_dimensions` (aspect kept, float-error guards, exact invariants). `border` shrinks instead of growing past the limits |
| `pixel` panics out of bounds | Code proof: `get_pixel` panics | `try_pixel` added; `pixel` documents the panic |
| Non-finite floats: `contrast(NaN)`, `blur(NaN)`, `sharpen(NaN)`, watermark opacity NaN | Code proof: `f32::clamp` passes NaN through | `contrast` ignores non-finite values; `clamp_sigma` maps NaN to 0; watermark opacity NaN maps to 0. All tested |
| `cover` could underflow on float rounding | Code proof: `ceil` of a float product can land one below the target | `.max(width)` / `.max(height)` guards on the scaled dimensions |
| ICO encode failed for ordinary RGB images | Live: `PngNotRgba` decoding error on round trip | ICO now always encodes from RGBA8 |

## Deliberately not built

| Upstream feature | Reason |
|---|---|
| AVIF format | Needs the `avif` feature of the `image` crate (ravif encoder, heavy dependency). Not a framework block, a dependency-weight decision. `from_name("avif")` and `detect` return `None`. Documented in Limitations |
| Arbitrary-angle `rotate` | The `image` crate only turns in quarter steps; arbitrary angles need an affine transform (`imageproc` or hand-rolled). Spatie's driver does it, this crate does not. Documented in Limitations. `rotate90/180/270` cover the common case, and `rupirate-spatie-image` has the same quarter-step limit |
| `optimize` (lossless shrinking) | Belongs to `rupirate-image-optimizer`, which shells out to `jpegoptim`/`pngquant`/`gifsicle`/`svgo`. Duplicating it here would couple the crates. Documented in Limitations with a pointer to that crate |
| Animated GIF / WebP frames | The `image` crate decodes the first frame only through the path this crate uses. Documented in Limitations |
| ICC profiles and EXIF preservation on re-encode | The `image` crate does not carry EXIF/ICC through a decode/encode round trip. Only the orientation tag is read. Documented in Limitations |

## Workspace overlap, stated honestly

- `rupirate-spatie-image` is the thinner sibling: same problem space,
  framework-free, no provider, no config, no limits, no EXIF, no
  TIFF/ICO, no pixelate/sepia/border/pad/focal/dpr, strict crop that
  errors instead of clamping, watermark without opacity or positions.
  It also has no decompression-bomb limits (its `load`/`from_bytes`
  decode without any cap). This crate is the fuller one: framework
  integration plus the safety limits plus the wider operation set.
  Neither crate depends on the other, and neither was changed here.
- `rupirate-medialibrary` does not depend on this crate. It builds its
  own conversion chains directly on the `image` crate (crop, resize,
  format, quality, watermark) for media conversions. This crate is the
  general-purpose manipulation API; medialibrary is the media-library
  pipeline. There is real duplication of individual operations between
  the two, but they serve different callers, and folding medialibrary
  onto this crate would change its conversion behaviour, so it was left
  alone.
- `rupirate-image-optimizer` is complementary, not overlapping: it
  shrinks finished files with external binaries. This crate never
  shells out.

## New dependencies

None. The EXIF parser is hand-written in `src/orientation.rs` (about
130 lines plus tests) specifically to avoid adding a dependency for one
tag. TIFF and ICO come from the `image` crate's default features,
already in the tree. The `image` crate stays at 0.25 and `laravel-rust`
stays at 0.2.
