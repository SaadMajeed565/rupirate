# rupirate-spatie-image

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Loading images](#loading-images)
  - [From a file](#from-a-file)
  - [From bytes](#from-bytes)
  - [Blank and solid images](#blank-and-solid-images)
- [Size limits](#size-limits)
  - [The default limits](#the-default-limits)
  - [Per-call limits](#per-call-limits)
  - [No limits](#no-limits)
- [Resizing](#resizing)
  - [One side](#one-side)
  - [Both sides](#both-sides)
  - [Scaling](#scaling)
- [Fitting into a box](#fitting-into-a-box)
  - [The Fit modes](#the-fit-modes)
  - [The background colour](#the-background-colour)
- [Cropping](#cropping)
  - [By position](#by-position)
  - [By exact coordinates](#by-exact-coordinates)
  - [Around a focal point](#around-a-focal-point)
- [Borders](#borders)
- [Effects](#effects)
  - [Blur, sharpen, and pixelate](#blur-sharpen-and-pixelate)
  - [Colour effects](#colour-effects)
  - [Brightness, contrast, gamma, and colorize](#brightness-contrast-gamma-and-colorize)
- [Orientation](#orientation)
  - [Quarter turns](#quarter-turns)
  - [EXIF orientation](#exif-orientation)
- [Watermarks](#watermarks)
  - [At exact coordinates](#at-exact-coordinates)
  - [At a position](#at-a-position)
  - [With options](#with-options)
- [Format and saving](#format-and-saving)
  - [Choosing the format](#choosing-the-format)
  - [Saving to a file](#saving-to-a-file)
  - [Encoding to bytes](#encoding-to-bytes)
  - [Base64](#base64)
- [Inspecting an image](#inspecting-an-image)
- [Errors](#errors)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to manipulate images with a Spatie-style fluent API. You load an image, chain transformations on it, and save it back. Every manipulation returns a new `Image`, so you can keep chaining.

The core pieces are:

- `Image` in `src/lib.rs`: the image and every manipulation.
- `Format` in `src/lib.rs`: the output formats, with content-based detection.
- `Fit` in `src/lib.rs`: the six ways to fit an image into a box.
- `Limits` in `src/limits.rs`: the decompression-bomb limits.
- `orientation_from_bytes` in `src/orientation.rs`: the EXIF orientation reader.

The running example through this guide is a shop product photo. You load `photo.jpg`, crop it to 800 by 600, stamp the shop `logo.png` in the bottom right corner, and save the result as `photo-web.jpg`.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.2", features = ["spatie_image"] }
```

```bash
# Or with cargo:
cargo add rupirate --features spatie_image
```

Examples use the facade paths (`rupirate::spatie_image::`). If you installed the crate directly, use `rupirate_spatie_image::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-spatie-image = "0.1.3"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-spatie-image = { path = "../rupirate-spatie-image" }
```

The crate has no framework dependency, no service provider, and no config file. It depends only on the `image` crate, `base64`, and `thiserror`.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::spatie_image::{AlignPosition, Fit, Image};

let logo = Image::load("logo.png").unwrap();
Image::load("photo.jpg")
    .unwrap()
    .fit_mode(Fit::Crop, 800, 600)
    .watermark_position(&logo, AlignPosition::BottomRight)
    .quality(85)
    .save("photo-web.jpg")
    .unwrap();
```

You load the photo and the logo, crop the photo to 800 by 600, stamp the logo in the bottom right corner, and save the result as a JPEG at quality 85. Each method returns the image, so the chain reads top to bottom.

## Loading images

### From a file

`Image::load` in `src/lib.rs` reads a file. The format is detected from the file contents, not from its extension, so a PNG renamed to `.jpg` still loads as a PNG.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg").unwrap();
let _ = image.dimensions();
```

A missing file or an unreadable file returns `ImageError::Unreadable` with the path. A file over the size limits returns `ImageError::TooLarge`.

### From bytes

`Image::from_bytes` in `src/lib.rs` decodes bytes you already hold, for example an uploaded file. It applies the same limits as `load`.

```rust
use rupirate::spatie_image::Image;

let bytes: &[u8] = &std::fs::read("photo.jpg").unwrap();
let image = Image::from_bytes(bytes).unwrap();
assert_eq!(image.width(), 800);
```

Garbage bytes return an error, never a panic. Empty input, truncated headers, and truncated EXIF segments all return errors.

### Blank and solid images

`Image::new` and `Image::solid` in `src/lib.rs` create images from nothing. You use them for tests, placeholders, and watermarks built in code.

```rust
use rupirate::spatie_image::Image;

let blank = Image::new(100, 100);
assert_eq!(blank.dimensions(), (100, 100));
let red = Image::solid(100, 100, [255, 0, 0]);
assert_eq!(red.pixel(0, 0)[0], 255);
```

Dimensions over the default limits are clamped down, keeping the aspect ratio, so `Image::new(100_000, 100_000)` returns a 10000 by 10000 image instead of asking for 30 GB.

## Size limits

### The default limits

`Limits` in `src/limits.rs` guards against decompression bombs: a tiny file that decodes to a huge image. The `image` crate on its own only caps total allocations at 512 MiB and sets no width, height, or pixel limit, so a small compressed file can force a 500 MB decode. This crate checks the image header before any decoder allocates a pixel buffer.

| Limit | Default | Covers |
|---|---|---|
| `max_width` | 16384 px | The widest side a camera sensor produces |
| `max_height` | 16384 px | The tallest side a camera sensor produces |
| `max_pixels` | 100,000,000 | Medium format cameras; a 16000 by 8000 bomb is 128 megapixels and is rejected |

Every `load` and `from_bytes` call applies these limits. Every operation that grows an image clamps its result to them.

### Per-call limits

`Image::load_with_limits` and `Image::from_bytes_with_limits` in `src/lib.rs` take explicit limits for one call.

```rust
use rupirate::spatie_image::{Image, Limits};

let tight = Limits {
    max_width: 4000,
    max_height: 4000,
    max_pixels: 16_000_000,
};
let image = Image::load_with_limits("photo.jpg", tight).unwrap();
```

A tighter limit rejects a photo that the defaults would accept. You use this when you know the largest image your app should ever see.

### No limits

`Image::load_unlimited` and `Image::from_bytes_unlimited` in `src/lib.rs` remove the caps entirely. `Limits::no_limits` does the same for a `Limits` value.

```rust
use rupirate::spatie_image::Image;

let image = Image::load_unlimited("huge-scan.tiff").unwrap();
```

Use these only for trusted input. A hostile file can force an allocation as large as its header claims, up to the `image` crate's own 512 MiB allocation cap, which still applies.

## Resizing

### One side

`Image::width_to` and `Image::height_to` in `src/lib.rs` resize one side and keep the aspect ratio. These are upstream Spatie's `width()` and `height()`. This crate names them `width_to` and `height_to` because `width()` and `height()` already report the current size.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg").unwrap().width_to(800);
assert_eq!(image.width(), 800);
let image = Image::load("photo.jpg").unwrap().height_to(600);
assert_eq!(image.height(), 600);
```

A target over the limits is clamped down. Resampling uses Lanczos3.

### Both sides

`Image::resize` in `src/lib.rs` resizes to exactly the given size, stretching when the aspect ratio differs. This is the `Fit::Stretch` behaviour.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg").unwrap().resize(800, 600);
assert_eq!(image.dimensions(), (800, 600));
```

Use `fit_mode` when you want the aspect ratio kept.

### Scaling

`Image::scale` in `src/lib.rs` scales by a factor. `Image::dpr` does the same thing, for device pixel ratios.

```rust
use rupirate::spatie_image::Image;

let half = Image::load("photo.jpg").unwrap().scale(0.5);
let retina = Image::load("photo.jpg").unwrap().dpr(2.0);
```

A non-finite or non-positive factor leaves the image unchanged. A result over the limits is clamped down.

## Fitting into a box

### The Fit modes

`Image::fit_mode` in `src/lib.rs` fits the photo into a box using a `Fit` mode. `Image::fit` is the same call with `Fit::Max`.

```rust
use rupirate::spatie_image::{Fit, Image};

let image = Image::load("photo.jpg")
    .unwrap()
    .fit_mode(Fit::Crop, 800, 600);
assert_eq!(image.dimensions(), (800, 600));
```

| Mode | Behaviour |
|---|---|
| `Fit::Contain` | Scale to fit inside the box, keeping the aspect ratio. The result can be smaller than the box. |
| `Fit::Max` | Like Contain, but never enlarges a smaller image. |
| `Fit::Fill` | Scale to fit inside the box, then fill the rest with the background colour. The result is exactly the box size. |
| `Fit::FillMax` | Like Fill, but enlarges a smaller image too. |
| `Fit::Stretch` | Stretch to exactly the box size, changing the aspect ratio. |
| `Fit::Crop` | Scale to fill the box, then crop the excess from the centre. The result is exactly the box size. |

The running example uses `Fit::Crop`, so the product photo fills 800 by 600 with no letterboxing and no stretching.

### The background colour

`Image::background` in `src/lib.rs` sets the colour `Fit::Fill` and `Fit::FillMax` use for the remaining space. White is the default.

```rust
use rupirate::spatie_image::{Fit, Image};

let image = Image::load("photo.jpg")
    .unwrap()
    .background([0, 0, 0])
    .fit_mode(Fit::Fill, 800, 600);
assert_eq!(image.dimensions(), (800, 600));
```

The fill is black here, and the photo sits centred on it.

## Cropping

### By position

`Image::crop_position` in `src/lib.rs` crops a window from a `CropPosition`. This is upstream Spatie's `crop()`.

```rust
use rupirate::spatie_image::{CropPosition, Image};

let image = Image::load("photo.jpg")
    .unwrap()
    .crop_position(400, 400, CropPosition::TopRight);
assert_eq!(image.dimensions(), (400, 400));
```

The nine positions are `TopLeft`, `Top`, `TopRight`, `Left`, `Center`, `Right`, `BottomLeft`, `Bottom`, and `BottomRight`. A window larger than the image returns the whole image instead of failing.

### By exact coordinates

`Image::crop` in `src/lib.rs` crops a rectangle starting at (`x`, `y`). `Image::manual_crop` is the same call in upstream Spatie's argument order: width, height, then `x` and `y`.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg")
    .unwrap()
    .manual_crop(400, 400, 20, 30)
    .unwrap();
assert_eq!(image.dimensions(), (400, 400));
```

A rectangle that runs past an edge is an error, not a silent clamp. Coordinates that would overflow a 32-bit addition are rejected the same way.

### Around a focal point

`Image::focal_crop` in `src/lib.rs` crops a window centred on a focal point, so the subject stays in frame. The focal point runs 0.0 (left or top edge) to 1.0 (right or bottom edge) on each axis, and out-of-range values clamp to the edges. The image is scaled up first when it is smaller than the window.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg")
    .unwrap()
    .focal_crop(400, 400, 0.8, 0.3);
assert_eq!(image.dimensions(), (400, 400));
```

`Image::focal_crop_zoom` adds a zoom: 2.0 views the image at 200 percent, so the cropped window is half the size before it is resized back to the target. Zoom is clamped to 1.0-100.0.

## Borders

`Image::border` in `src/lib.rs` adds a border outside the image. `Image::border_with_type` picks how the border is applied.

```rust
use rupirate::spatie_image::{BorderType, Fit, Image};

let image = Image::load("photo.jpg")
    .unwrap()
    .fit_mode(Fit::Crop, 800, 600)
    .border(10, [255, 255, 255]);
assert_eq!(image.dimensions(), (820, 620));
```

| Type | Behaviour |
|---|---|
| `BorderType::Expand` | The border is added outside the image. The canvas grows by twice the border size on each side. |
| `BorderType::Overlay` | The border is drawn on top of the image edges. The canvas size does not change. |
| `BorderType::Shrink` | The image is shrunk to fit inside the border. The canvas size does not change. |

An expanding border that would pass the size limits shrinks until it fits instead of failing.

## Effects

### Blur, sharpen, and pixelate

`Image::blur`, `Image::sharpen`, and `Image::pixelate` in `src/lib.rs` soften, sharpen, and mosaic the photo.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg")
    .unwrap()
    .blur(1.5)
    .sharpen(40)
    .pixelate(4);
```

Blur takes a sigma, clamped to 0-100; NaN becomes 0, and 0 is a no-op. Sharpen takes an amount from 0 to 100, where 0 is no sharpening and 100 is the strongest. Pixelate takes a block size in pixels, at least 1: the image is shrunk into blocks and blown back up with nearest-neighbour sampling.

### Colour effects

`Image::grayscale`, `Image::greyscale`, `Image::sepia`, and `Image::invert` in `src/lib.rs` change the colours without changing the size.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg").unwrap().sepia();
let pixel = image.pixel(0, 0);
```

`greyscale` is an alias for `grayscale`, matching upstream Spatie's spelling. Sepia uses the standard sepia matrix. Invert flips every colour channel.

### Brightness, contrast, gamma, and colorize

`Image::brightness`, `Image::contrast`, `Image::gamma`, and `Image::colorize` in `src/lib.rs` adjust the tones.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg")
    .unwrap()
    .brightness(-20)
    .contrast(10.0)
    .gamma(1.2)
    .colorize(10, 0, -10);
```

Brightness runs -255 to 255 and is clamped. Contrast runs -100 to 100, where 0 is unchanged. Gamma runs 0.1 to 10.0: over 1.0 brightens the mid-tones, under 1.0 darkens them. Colorize shifts each channel by -100 to 100 and saturates at the ends. Non-finite brightness inputs are ignored, so a NaN contrast never reaches the pixel code.

## Orientation

### Quarter turns

`Image::rotate` in `src/lib.rs` rotates by 90, 180, or 270 degrees clockwise. `Image::rotate_degrees` also accepts -90 for a counter-clockwise turn. Anything else is an error.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg").unwrap().rotate(90).unwrap();
let image = Image::load("photo.jpg")
    .unwrap()
    .rotate_degrees(-90)
    .unwrap();
```

`Image::flip_horizontal`, `Image::flip_vertical`, and `Image::flip_both` mirror the image. Flipping both ways is the same as a 180 degree rotation.

### EXIF orientation

`Image::load_oriented` and `Image::from_bytes_oriented` in `src/lib.rs` read the EXIF orientation tag and rotate or flip the photo so it displays the way up. Phone photos stored sideways come back upright.

```rust
use rupirate::spatie_image::Image;

let image = Image::load_oriented("photo.jpg").unwrap();
```

Only the orientation tag is read, from a JPEG APP1 segment or a bare TIFF file, by a small bounds-checked parser in `src/orientation.rs`. Truncated or hostile metadata returns no tag instead of panicking. `Image::exif_orientation` returns the tag (1-8) or `None`, and `Image::apply_orientation` applies a tag value by hand. `load_oriented` reads only the first megabyte of the file to find the tag; the pixels are decoded through `load`.

> [!NOTE]
> The orientation tag is read, but no other EXIF data survives. The `image` crate does not carry EXIF through a decode and encode round trip, so a saved image has no orientation tag left.

## Watermarks

### At exact coordinates

`Image::watermark` in `src/lib.rs` overlays another image at (`x`, `y`), at full opacity. Coordinates outside the image are clipped, never a panic.

```rust
use rupirate::spatie_image::Image;

let logo = Image::load("logo.png").unwrap();
let image = Image::load("photo.jpg").unwrap().watermark(&logo, 10, 10);
```

### At a position

`Image::watermark_position` in `src/lib.rs` overlays at an `AlignPosition`, 10 px from the edges. This is the call the running example uses.

```rust
use rupirate::spatie_image::{AlignPosition, Image};

let logo = Image::load("logo.png").unwrap();
let image = Image::load("photo.jpg")
    .unwrap()
    .watermark_position(&logo, AlignPosition::BottomRight);
```

The nine positions are the same as `CropPosition`: `TopLeft`, `Top`, `TopRight`, `Left`, `Center`, `Right`, `BottomLeft`, `Bottom`, and `BottomRight`.

### With options

`Image::watermark_with_options` in `src/lib.rs` takes a `WatermarkOptions` value for full control: position, padding, size, and opacity.

```rust
use rupirate::spatie_image::{AlignPosition, Image, WatermarkOptions};

let logo = Image::load("logo.png").unwrap();
let image = Image::load("photo.jpg").unwrap().watermark_with_options(
    &logo,
    WatermarkOptions::new()
        .position(AlignPosition::BottomRight)
        .padding(20)
        .opacity(0.5)
        .size(200, 100),
);
```

Opacity runs 0.0 (transparent) to 1.0 (opaque); NaN becomes 0.0. Size resizes the watermark inside the given box, keeping its aspect ratio. A watermark larger than the image is scaled down to fit first.

## Format and saving

### Choosing the format

`Image::format` in `src/lib.rs` sets the output format, and `Format` lists the formats this crate encodes: PNG, JPEG, GIF, WebP, BMP, TIFF, and ICO.

```rust
use rupirate::spatie_image::{Format, Image};

let image = Image::load("photo.jpg")
    .unwrap()
    .format(Format::Jpeg { quality: 80 });
```

`Image::quality` sets the JPEG quality (1-100, default 85) and also updates a JPEG format set with `format`. `Format::from_name` maps a name such as `"png"` or `"jpg"` to a format, or `None`. `Format::detect` detects a format from bytes by magic bytes, not by file name.

### Saving to a file

`Image::save` in `src/lib.rs` writes the image. The format comes from the file extension: `.png`, `.jpg` or `.jpeg`, `.gif`, `.webp`, `.bmp`, `.tiff` or `.tif`, and `.ico`. When the path has no usable extension, the format set with `format` is used instead.

```rust
use rupirate::spatie_image::Image;

Image::load("photo.jpg")
    .unwrap()
    .save("photo-web.jpg")
    .unwrap();
```

The image is encoded to bytes first, so a failed encode never leaves a truncated file behind. Saving a PNG as `.jpg` re-encodes it as JPEG. An unknown extension with no format set returns `ImageError::UnsupportedFormat`.

### Encoding to bytes

`Image::encode` in `src/lib.rs` encodes to bytes in a given format. `Image::to_bytes` encodes in the format set with `format`, or PNG when none was set.

```rust
use rupirate::spatie_image::{Format, Image};

let bytes = Image::load("photo.jpg")
    .unwrap()
    .encode(Format::Webp)
    .unwrap();
assert_eq!(Image::format_of(&bytes), Some(Format::Webp));
```

JPEG encodes from RGB, so alpha is dropped. WebP encodes losslessly: the `image` crate's WebP encoder has no quality setting. ICO fails when the image is larger than 256 by 256.

### Base64

`Image::base64` in `src/lib.rs` returns a data URI for the image, in the format set with `format` or PNG when none was set. This is upstream Spatie's `base64()`.

```rust
use rupirate::spatie_image::Image;

let uri = Image::load("photo.jpg").unwrap().base64().unwrap();
assert!(uri.starts_with("data:image/png;base64,"));
```

You embed the string directly in an `<img>` tag or a JSON response.

## Inspecting an image

`Image::width`, `Image::height`, and `Image::dimensions` in `src/lib.rs` report the size. `Image::pixel` reads one pixel and panics outside the image; `Image::try_pixel` returns `None` instead. `Image::rgba8_bytes` returns the raw RGBA8 bytes, row-major.

```rust
use rupirate::spatie_image::Image;

let image = Image::load("photo.jpg").unwrap().width_to(800);
assert_eq!(image.dimensions().0, 800);
assert!(image.try_pixel(800, 0).is_none());
```

`Image::dimensions_of` reads the size from bytes without decoding any pixels, and `Image::format_of` detects the format from bytes. Both are cheap enough to call before deciding whether to decode at all. `Image::into_inner` returns the underlying `DynamicImage` for operations this crate does not cover.

## Errors

`ImageError` in `src/lib.rs` covers every failure. It implements `std::error::Error` through `thiserror`, so it works with `?` and with error-reporting crates.

| Variant | When it happens |
|---|---|
| `Unreadable { path, source }` | The input file or bytes cannot be read or decoded. |
| `Unwritable { path, source }` | The output file cannot be written, or the encode fails. |
| `UnsupportedFormat(path)` | The save path has no usable extension and no format was set. |
| `InvalidArgument(message)` | A crop runs past an edge, a rotation is not a quarter turn, or an encode fails. |
| `TooLarge { width, height }` | The image is over the size limits. |

## Configuration

This crate has no environment variables, no config file, and no service provider. Everything is configured on the `Image` chain or per call.

| Setting | How you set it | Default |
|---|---|---|
| JPEG quality | `Image::quality` | 85 |
| Output format | `Image::format` | PNG for `to_bytes` and `base64`; the file extension for `save` |
| Background colour | `Image::background` | White `[255, 255, 255]` |
| Size limits | `Image::load_with_limits`, `Image::from_bytes_with_limits` | 16384 px per side, 100,000,000 pixels |

## Limitations

- Rotation is quarter turns only (90, 180, 270, and -90). Arbitrary angles need an affine transform the `image` crate does not provide.
- No text overlay: rendering text needs a font file, and this crate bundles none.
- No `optimize()`: lossless shrinking belongs to `rupirate-image-optimizer`, which shells out to `jpegoptim` and `pngquant`. Duplicating it here would couple the crates.
- AVIF is not supported: it needs the `avif` feature of the `image` crate, a heavy dependency this crate does not enable.
- Only the first frame of an animated GIF or WebP is decoded.
- EXIF and ICC data are not preserved through a decode and encode round trip. Only the orientation tag is read.
- Format detection cannot read the quality a JPEG was encoded with, so `format_of` always reports 85 for JPEG.
- `load_oriented` reads only the first megabyte of a file to find the EXIF tag. An APP1 segment past that point is missed.

## License

MIT
