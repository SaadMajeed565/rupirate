# rupirate-spatie-image

Image manipulation with a Spatie-style fluent API.

Load an image, chain transformations on it, and save it back. It is inspired by Spatie `spatie/image` v3 for Laravel PHP, rebuilt natively in Rust on the `image` crate. It is not affiliated with Spatie or Laravel. You use it to resize photos, crop thumbnails, add watermarks, and convert formats, without a framework dependency.

## Features

- Fluent chainable API: load, transform, save, with one call per manipulation.
- Resizing with all six upstream fits: Contain, Max, Fill, FillMax, Stretch, and Crop.
- Cropping by position, by exact coordinates, and around a focal point with zoom.
- Watermarks with position, padding, size, and opacity.
- Effects: blur, sharpen, pixelate, grayscale, sepia, invert, brightness, contrast, gamma, and colorize.
- Format control: PNG, JPEG, GIF, WebP, BMP, TIFF, and ICO, with quality and base64 output.
- EXIF orientation: phone photos load the way up with `load_oriented`.
- Decompression-bomb limits: oversized images fail from their header before any decode.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["spatie_image"] }
```

```bash
# Or with cargo:
cargo add rupirate --features spatie_image
```

Examples use the facade paths (`rupirate::spatie_image::`). If you installed the crate directly, use `rupirate_spatie_image::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-spatie-image = "0.1.5"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-spatie-image = { path = "../rupirate-spatie-image" }
```

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::spatie_image::{AlignPosition, Image};

let logo = Image::load("logo.png").unwrap();
Image::load("photo.jpg")
    .unwrap()
    .fit_mode(rupirate::spatie_image::Fit::Crop, 800, 600)
    .watermark_position(&logo, AlignPosition::BottomRight)
    .quality(85)
    .save("photo-web.jpg")
    .unwrap();
```

The photo is cropped to 800 by 600, the logo is stamped in the
bottom right corner, and the result is saved as a JPEG.

You can also work fully in memory, with bytes in and bytes out:

```rust
use rupirate::spatie_image::{Format, Image};

let bytes: &[u8] = &std::fs::read("photo.jpg").unwrap();
let thumb = Image::from_bytes(bytes)
    .unwrap()
    .width_to(200)
    .format(Format::Jpeg { quality: 80 })
    .to_bytes()
    .unwrap();
assert_eq!(Image::format_of(&thumb), Some(Format::Jpeg { quality: 85 }));
```

`format_of` reports the detected format from the bytes themselves.
The quality it reports is 85 because detection cannot read the
quality a JPEG was encoded with; the bytes were still encoded at 80.

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything on the `Image` chain: `quality`, `format`, and `background` are methods, and size limits are passed per call with `load_with_limits` or `from_bytes_with_limits`.
See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-spatie-image/DOCUMENTATION.md) for the defaults.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-spatie-image/DOCUMENTATION.md) for the full guide.

## Limitations

- Rotation is quarter turns only (90, 180, 270, and -90). Arbitrary angles need an affine transform this crate does not have.
- No text overlay: rendering text needs a font file, and this crate bundles none.
- No `optimize()`: lossless shrinking belongs to `rupirate-image-optimizer`, which shells out to `jpegoptim` and `pngquant`.
- AVIF is not supported: it needs the `avif` feature of the `image` crate, a heavy dependency this crate does not enable.
- Only the first frame of an animated GIF or WebP is decoded.
- EXIF and ICC data are not preserved through a decode and encode round trip. Only the orientation tag is read.

## License

MIT
