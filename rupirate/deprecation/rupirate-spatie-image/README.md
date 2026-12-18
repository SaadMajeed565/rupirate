# rupirate-spatie-image (deprecated)

**This crate is deprecated.** This name was frozen at 0.1.5 when the crate renamed to `rupirate-image-manipulation`; that crate has now merged into [rupirate-image](https://crates.io/crates/rupirate-image) 0.4.0, whose one `Image` type carries both vocabularies: the load/chain/save API from here and the Intervention-style read/encode API. A plain `rupirate-image` install is framework-free — the Laravel Rust provider and environment-backed config sit behind its `laravel` feature — so migrating does not pull a framework into your dependency tree. This 0.2.0 release is only a re-export shim over `rupirate_image::*` so existing code keeps compiling as far as the merged API allows; it will not receive new features or fixes.

The current survivor is `rupirate-image` 0.5.0, which unified the dual vocabulary (aliases removed) and absorbed the optimizer and Open Graph rendering as `optimize`/`og` features; migrate there, not to 0.4. No new release of this shim is prepared. After a ~90-day grace window from the unified publish (facade 0.5.0), all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor.

## Migration

Change the dependency:

```toml
# Before
[dependencies]
rupirate-spatie-image = "0.2"

# After — a plain install is framework-free. Add
# `features = ["laravel"]` only if you want the Laravel Rust
# provider and environment-backed config.
[dependencies]
rupirate-image = "0.5"
```

Change the import path:

```rust
// Before
use rupirate_spatie_image::{Fit, Image, Position};

// After
use rupirate_image::{Fit, Image, Position};
```

Most signatures are unchanged: `load` / `load_with_limits` / `load_unlimited` / `load_oriented`, `from_bytes` and friends, `width_to` / `height_to`, `fit` / `fit_mode`, `crop` (still strict, still a `Result`), `manual_crop`, `crop_position`, `focal_crop` / `focal_crop_zoom`, `border` / `border_with_type`, `quality` / `format` / `background`, `save` / `save_in_place`, `to_bytes` / `base64` / `data_uri` / `base64_raw`, `watermark_position` / `watermark_with_options`, `rotate` / `rotate_by` / `flip_both`, `greyscale`, and the `ImageError`, `Limits`, `Fit`, `Position`, `BorderType`, `WatermarkOptions`, and `Orientation` types.

## What changed

Where the two merged crates disagreed on a name, one signature had to win. The shim re-exports the merged crate as-is, so these calls need renaming — the compiler will point at each one:

| Before | After | Why |
|---|---|---|
| `Format::Webp` | `Format::WebP` | The `image` crate's spelling is canonical. |
| `image.resize(w, h)` (exact, stretched) | `image.resize_exact(w, h)` | `resize` now fits inside the box keeping the aspect ratio. |
| `image.sharpen(amount)` (0-100) | `image.sharpen_amount(amount)` | `sharpen` now takes `(sigma, threshold)`. |
| `image.watermark(&mark, x, y)` | `image.watermark_at(&mark, x, y, 1.0)` | `watermark` now takes `(mark, position, opacity)`. Note `watermark_at` also scales an oversized mark down to fit first, where the old coordinate form clipped it. |
| `image.rotate_degrees(-90)?` (quarter turns, fallible) | `image.rotate_quarter(-90)?` | `rotate_degrees` now takes any finite `f32` angle and returns `Self`. |

Behaviour differences with no signature change:

- **Default JPEG quality is 90, not 85.** `jpeg_quality()` reports 90 when no quality was set, `Format::from_name` and format detection report 90 for JPEG, and saving a `.jpg` with no `quality` call encodes at 90. Call `.quality(85)` to keep the old save quality.
- **An explicit format quality stands.** `format(Format::Jpeg { quality: 80 }).to_bytes()` encodes at 80 now. Before, the chain quality (85 by default) silently replaced the quality named in `format`, so that call encoded at 85. If you call `quality`, that still wins over the format's quality.
- **`Position` is canonical**, with `WatermarkPosition` as an alias; `CropPosition` and `AlignPosition` remain deprecated aliases, as before.
- **No `base64` dependency.** Base64 output uses a hand-written encoder; the output is identical.

Everything else is the same: the six `Fit` modes, cropping by position, coordinates, and focal point with zoom, watermarks with position, padding, size, and opacity, the effects, atomic saves, EXIF orientation, and the decompression-bomb limits that reject oversized images from their header. You also gain the other vocabulary on the same type — `read`/`open`, `cover`, `thumbnail`, `pad`, `crop_clamped`, `encode`, `data_url` — plus `ImageManager` and a plain `ImageConfig`, still with no framework unless you enable the `laravel` feature.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/DOCUMENTATION.md) in `rupirate-image` for the full guide.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-spatie-image/LICENSE).
