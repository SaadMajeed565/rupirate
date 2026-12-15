# rupirate-image

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Reading images](#reading-images)
- [Creating images](#creating-images)
- [Resizing](#resizing)
  - [Fit inside a box](#fit-inside-a-box)
  - [Exact size](#exact-size)
  - [Cover](#cover)
  - [Thumbnails](#thumbnails)
  - [Scaling](#scaling)
  - [One side only](#one-side-only)
- [Cropping](#cropping)
  - [A rectangle](#a-rectangle)
  - [A focal point](#a-focal-point)
- [Padding and borders](#padding-and-borders)
  - [Padding](#padding)
  - [Borders](#borders)
- [Rotating and flipping](#rotating-and-flipping)
  - [Quarter turns and mirrors](#quarter-turns-and-mirrors)
  - [EXIF orientation](#exif-orientation)
- [Colour and tone](#colour-and-tone)
- [Focus effects](#focus-effects)
- [Watermarks](#watermarks)
- [Encoding and saving](#encoding-and-saving)
  - [Formats](#formats)
  - [Saving to a file](#saving-to-a-file)
- [The manager](#the-manager)
- [Limits and untrusted input](#limits-and-untrusted-input)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to manipulate images in a Laravel Rust app, or on its own with no app at all. You read an image, chain operations on it by value, and encode the result. Every operation returns the image, so a whole pipeline reads as one chain.

The core pieces are:

- `Image` in `src/image.rs`: the image and every operation on it.
- `Format` in `src/format.rs`: the seven encodings, parsed from names, paths, and file content.
- `Limits` in `src/limits.rs`: the decompression-bomb guards applied to every read.
- `ImageManager` in `src/manager.rs`: the service that reads and encodes with the app's configured defaults.
- `ImageConfig` in `src/config.rs`: the configuration section, read from the environment.
- `ImageServiceProvider` in `src/provider.rs`: the provider that registers the manager.
- `orientation_from_bytes` in `src/orientation.rs`: the minimal EXIF orientation reader.

The running example in this guide prepares a product photo. You start from `photo.jpg`, a 1200x900 product shot, and produce an 800x800 cover image, a 400x400 thumbnail, and a watermarked copy for the shop page.

A thinner framework-free sibling, `rupirate-spatie-image`, covers the same ground with a smaller API and no limits or provider. You use this crate when you want the configured manager and the safety limits.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["image"] }
```

```bash
# Or with cargo:
cargo add rupirate --features image
```

Examples use the facade paths (`rupirate::image::`). If you installed the crate directly, use `rupirate_image::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-image = "0.2.1"
```

Or you use a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-image = { path = "../rupirate-image" }
```

You register the provider when you want the manager in your app:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::image::ImageServiceProvider);
})
```

The provider registers an `ImageManager` singleton. You can also use `Image` directly with no setup at all, because the whole editing API is framework-free.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

You read the product photo, cover it to a square, and encode it as JPEG:

```rust
use rupirate::image::{Format, Image};

let bytes = Image::open("photo.jpg")?
    .cover(800, 800)
    .encode(Format::Jpeg { quality: 85 })?;
```

The chain reads left to right: open the file, cover it to 800x800, encode it. Each step returns a new `Image`, so you can keep chaining or stop anywhere and encode. Errors are `image::ImageError` values, so a missing file or a corrupt image comes back as `Err` and never panics.

## Reading images

You find the read methods on `Image` in `src/image.rs`.

```rust
use rupirate::image::Image;

let from_bytes = Image::read(&bytes)?;
let from_file = Image::open("photo.jpg")?;
```

`read` decodes from bytes and `open` decodes from a file. Both sniff the format from the file content, not from the extension, so a PNG renamed to `.jpg` still decodes as a PNG. Both apply the default limits first: an image over 16384 px on a side, or over 100 megapixels, fails with a limits error before any pixel buffer is allocated. You read about the limits in [Limits and untrusted input](#limits-and-untrusted-input).

You can inspect a file before you decide to decode it:

```rust
let (width, height) = Image::dimensions_of(&bytes)?;
let format = Image::format_of(&bytes);
```

`dimensions_of` reads only the header, so it stays cheap on huge files. `format_of` returns `Some(Format)` for the seven encodings this crate writes, and `None` for anything else. A JPEG with no EXIF orientation keeps its stored orientation: `read` does not rotate pixels. You use `read_oriented` when the stored orientation should be honoured, as described in [EXIF orientation](#exif-orientation).

Only the first frame of an animated GIF or WebP is decoded. The later frames are ignored.

## Creating images

You find the constructors on `Image` in `src/image.rs`.

```rust
use rupirate::image::Image;

let blank = Image::new(800, 600);
let red = Image::solid(800, 600, [255, 0, 0]);
```

`new` makes a blank black image and `solid` makes a solid-colour one. Both clamp dimensions over the default limits down to fit, keeping the aspect ratio, so `Image::new(100_000, 100_000)` gives you a 10000x10000 image instead of trying to allocate 30 GB.

You can also wrap an image you already decoded with the `image` crate:

```rust
use rupirate::image::Image;

let image = Image::from_dynamic(dynamic);
```

`from_dynamic` bypasses the limits, because you already hold the decoded pixels. You use it when the image comes from your own code rather than from untrusted input.

## Resizing

You find the resize methods on `Image` in `src/image.rs`. Every target over the default limits is clamped down first, so a resize can never grow an image past the limits.

### Fit inside a box

```rust
let fitted = Image::open("photo.jpg")?.resize(800, 800);
```

`resize` fits the image inside the box and keeps the aspect ratio. The 1200x900 photo becomes 800x600. It never stretches and never crops.

### Exact size

```rust
let stretched = Image::open("photo.jpg")?.resize_exact(800, 800);
```

`resize_exact` stretches the image to exactly the size you ask for. You use it when the output dimensions matter more than the aspect ratio.

### Cover

```rust
let cover = Image::open("photo.jpg")?.cover(800, 800);
```

`cover` fills the box and crops the centre, so the 1200x900 photo becomes 800x800 with no letterbox and no stretching. You use it for square product shots and avatars.

### Thumbnails

```rust
let thumbnail = Image::open("photo.jpg")?.thumbnail(400, 400);
```

`thumbnail` works like `resize`, but it never enlarges. A 300x200 photo asked for a 400x400 thumbnail stays 300x200.

### Scaling

```rust
let half = Image::open("photo.jpg")?.scale(0.5);
let retina = Image::open("photo.jpg")?.dpr(2.0);
```

`scale` multiplies each side by a factor: `0.5` halves the photo, `2.0` doubles it. `dpr` is the same operation, named for device pixel ratios: `dpr(2.0)` builds the retina version of an image.

Resizing uses Lanczos3 resampling in every case.

### One side only

```rust
let by_width = Image::open("photo.jpg")?.resize_width(800);
let by_height = Image::open("photo.jpg")?.resize_height(600);
```

`resize_width` sets the width and works out the height from the aspect ratio. `resize_height` does the other side. The 1200x900 photo resized to a width of 800 becomes 800x600.

## Cropping

You find the crop methods on `Image` in `src/image.rs`.

### A rectangle

```rust
let cropped = Image::open("photo.jpg")?.crop(100, 50, 400, 400);
```

`crop` takes a rectangle starting at (`x`, `y`) with the given width and height. The rectangle is clamped to the image, so cropping past an edge crops to the edge instead of failing. You pass `0, 0` to crop from the top-left corner.

### A focal point

```rust
let cropped = Image::open("photo.jpg")?.focal_crop(800, 800, 0.8, 0.3);
```

`focal_crop` crops a window of the given size centred on a focal point, so the subject stays in frame. The focal point runs 0.0 (left or top edge) to 1.0 (right or bottom edge) on each axis, and values outside that range clamp to the edges. The example keeps the point at 80 percent across and 30 percent down, which is where the product sits in the photo. The image is scaled up first when it is smaller than the window, like `cover`.

## Padding and borders

You find these methods on `Image` in `src/image.rs`.

### Padding

```rust
let padded = Image::open("photo.jpg")?.pad(800, 800, [255, 255, 255]);
```

`pad` resizes the image to fit inside the size and fills the rest with the colour you give, centred. The 1200x900 photo padded to 800x800 becomes 800x600 of photo on a white 800x800 canvas. You use it when you need exact output dimensions without cropping anything away. This is the "fill" fit.

### Borders

```rust
let framed = Image::open("photo.jpg")?.border(10, [0, 0, 0]);
```

`border` adds a frame of the given size and colour on every side. The 1200x900 photo with a 10 px black border becomes 1220x920. When the bordered image would pass the default limits, the border shrinks until it fits. An image already over the limits comes back unchanged rather than growing further.

## Rotating and flipping

You find these methods on `Image` in `src/image.rs`.

### Quarter turns and mirrors

```rust
let turned = Image::open("photo.jpg")?.rotate90();
let mirrored = Image::open("photo.jpg")?.flip_horizontal();
```

`rotate90` turns the image 90 degrees clockwise, `rotate270` turns it 90 degrees counter-clockwise, and `rotate180` turns it upside down. `flip_horizontal` mirrors left to right and `flip_vertical` mirrors top to bottom. There is no arbitrary-angle rotation: the `image` crate only turns in quarter steps, and this crate does not add an affine transform.

### EXIF orientation

```rust
let upright = Image::read_oriented(&bytes)?;
let upright = Image::open_oriented("photo.jpg")?;
```

Phone photos are often stored sideways with an EXIF tag saying which way is up. `read_oriented` and `open_oriented` decode the image and apply that tag, so the photo displays the right way up. The same limits apply as for a plain read. Images without an orientation tag come back unchanged.

You can read the tag without decoding the pixels:

```rust
let orientation = Image::exif_orientation(&bytes);
```

It returns `Some(1)` to `Some(8)` for JPEG and TIFF bytes that carry a tag, and `None` otherwise. You can also apply a tag value yourself:

```rust
let upright = Image::open("photo.jpg")?.apply_orientation(6);
```

`apply_orientation` follows the EXIF table: 1 is a no-op, 2 mirrors horizontally, 3 rotates 180 degrees, 4 mirrors vertically, 5 transposes, 6 rotates 90 degrees clockwise, 7 flips transversely, and 8 rotates 90 degrees counter-clockwise. Any other value is a no-op. The tag is read by a small parser in `src/orientation.rs` that only looks for the orientation tag and returns `None` on truncated or hostile metadata instead of panicking.

> [!WARNING]
> A plain `read` or `open` does not apply EXIF orientation. When you display user uploads, use `read_oriented` or the photos come out sideways.

## Colour and tone

You find these methods on `Image` in `src/image.rs`.

```rust
let grey = Image::open("photo.jpg")?.grayscale();
let warm = Image::open("photo.jpg")?.sepia();
let bright = Image::open("photo.jpg")?.brightness(20);
let punchy = Image::open("photo.jpg")?.contrast(15.0);
let negative = Image::open("photo.jpg")?.invert();
```

`grayscale` converts to grey and `invert` flips every colour. `sepia` warms the colours with the standard sepia matrix: white becomes a warm cream, red becomes a brownish tone. `brightness` takes -255 to 255, where positive values brighten. `contrast` takes -100 to 100, where 0.0 is no change and negative values lower the contrast. Non-finite contrast values are ignored, and the range is clamped.

## Focus effects

You find these methods on `Image` in `src/image.rs`.

```rust
let soft = Image::open("photo.jpg")?.blur(2.0);
let crisp = Image::open("photo.jpg")?.sharpen(1.0, 5);
let retro = Image::open("photo.jpg")?.pixelate(8);
```

`blur` applies a Gaussian blur with the given radius in pixels. `sharpen` unsharpens: a larger `sigma` sharpens more coarsely, and `threshold` (0-255) leaves near-flat areas alone. Both clamp `sigma` to 0-100. `pixelate` shrinks the image into `block` by `block` squares and blows it back up with nearest-neighbour sampling, so each block becomes one flat colour. A block of 1 is a no-op.

## Watermarks

You find the watermark methods on `Image` in `src/image.rs`.

```rust
use rupirate::image::{Image, Position};

let logo = Image::open("logo.png")?;
let stamped = Image::open("photo.jpg")?
    .watermark(&logo, Position::BottomRight, 0.8);
```

`watermark` overlays another image at a corner or the centre, 10 px from the edges, at the given opacity from 0.0 (transparent) to 1.0 (opaque). A watermark larger than the image is scaled down to fit first. The opacity multiplies the mark's alpha channel, so a semi-transparent logo stays semi-transparent.

You can set the padding and the exact position:

```rust
let stamped = Image::open("photo.jpg")?
    .watermark_with_padding(&logo, Position::TopLeft, 0.9, 20);
let placed = Image::open("photo.jpg")?
    .watermark_at(&logo, 120, 40, 1.0);
```

`watermark_with_padding` takes the padding in pixels instead of the fixed 10. `watermark_at` places the top-left corner of the mark at exact coordinates. Coordinates outside the image are clipped, never a panic, so a negative offset just slides the mark partly off the edge.

## Encoding and saving

You find the encoding methods on `Image` in `src/image.rs` and the format type in `src/format.rs`.

```rust
use rupirate::image::Format;

let png = image.encode(Format::Png)?;
let jpeg = image.encode(Format::Jpeg { quality: 85 })?;
let webp = image.encode(Format::WebP)?;
```

`encode` writes the image to bytes in the given format. JPEG takes a quality from 1 to 100; the other formats ignore it. Encoding to JPEG drops the alpha channel, because JPEG has no alpha. WebP encodes losslessly: the `image` crate's WebP encoder has no quality setting, so a quality value would do nothing.

### Formats

| Format | Extension | Notes |
|---|---|---|
| `Format::Png` | `png` | Default format |
| `Format::Jpeg { quality }` | `jpg` | Lossy; quality 1-100, default 90 |
| `Format::Gif` | `gif` | First frame only |
| `Format::WebP` | `webp` | Lossless only |
| `Format::Bmp` | `bmp` | Uncompressed |
| `Format::Tiff` | `tiff` | No compression options |
| `Format::Ico` | `ico` | Only up to 256x256 |

You parse formats from names and paths:

```rust
let from_name = Format::from_name("jpg");
let from_path = Format::from_path("photo.jpeg");
let detected = Format::detect(&bytes);
```

`from_name` accepts `png`, `jpg` and `jpeg`, `gif`, `webp`, `bmp`, `tif` and `tiff`, and `ico`, case-insensitively, and returns `None` for anything else. A JPEG parsed without a quality uses 90. `from_path` reads the file extension. `detect` reads the magic bytes of the content, so it is not fooled by a wrong extension. `Format::extension` gives the canonical extension back, and `with_quality` changes the JPEG quality of a format value, clamped to 1-100.

### Saving to a file

```rust
image.save("output.png")?;
```

`save` infers the format from the file extension and fails on an unknown one. The format comes from the extension, not from the image's original format, so saving a PNG as `.jpg` re-encodes it as JPEG with quality 90. The image keeps its pixels in memory either way: `save` does not change the `Image`.

## The manager

You find the manager in `src/manager.rs` and its provider in `src/provider.rs`.

```rust
use rupirate::image::ImageManager;

let manager = ImageManager::new(Default::default());
let thumbnail = manager.solid(800, 600, [200, 100, 50]).thumbnail(400, 400);
let bytes = manager.encode(&thumbnail, None)?;
```

`ImageManager` is the entry point inside an app. You resolve it from the container and it reads and encodes with the app's configured defaults. `read`, `open`, `create`, and `solid` match the `Image` methods, and `encode` takes an optional format: `None` means the configured default format, with the configured JPEG quality when that default is JPEG.

The manager also offers the same extras as `Image`, under the configured limits:

```rust
let limited = manager.read_with_limits(&bytes, limits)?;
let upright = manager.read_oriented(&bytes)?;
let from_file = manager.open_oriented("photo.jpg")?;
```

`config` returns the config the manager was built with, and `limits` returns the decode limits from that config.

## Limits and untrusted input

You find the limits in `src/limits.rs`.

Images from users are untrusted input. A tiny compressed file can claim huge dimensions: a 64 KB PNG can decode to 512 MB of pixels. The `image` crate on its own only caps total allocations at 512 MiB and sets no width, height, or pixel limit, so this crate adds its own:

```rust
use rupirate::image::{Limits, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXELS};

let limits = Limits::default();
assert_eq!(limits.max_width, MAX_IMAGE_DIMENSION);
assert_eq!(limits.max_pixels, MAX_IMAGE_PIXELS);
```

The defaults are 16384 px per side and 100,000,000 pixels. Every `read` and `open` checks the image header against the limits before any decoder allocates a pixel buffer, so an over-limit image fails fast with an `image::ImageError::Limits` error. Every operation that grows an image clamps its result to the same limits instead of allocating past them. The `image` crate's 512 MiB allocation cap stays on as a second layer underneath.

You override the limits per call:

```rust
let wide = Limits {
    max_width: 20_000,
    max_height: 20_000,
    max_pixels: 200_000_000,
};
let image = Image::read_with_limits(&bytes, wide)?;
```

You can also turn a cap off with `Limits::no_limits`, or decode with no dimension or pixel caps at all:

```rust
let image = Image::read_unlimited(&bytes)?;
```

> [!WARNING]
> Only use `read_unlimited` or `no_limits` for trusted input. A hostile file can force an allocation as large as its header claims, up to the `image` crate's 512 MiB allocation cap.

`Limits::check_dimensions` fails when a size is over any cap, and `clamp_dimensions` shrinks a size to fit, keeping the aspect ratio. The manager reads its limits from the config, so you set them per app with the `IMAGE_MAX_WIDTH`, `IMAGE_MAX_HEIGHT`, and `IMAGE_MAX_PIXELS` variables in [Configuration](#configuration). Setting a variable to `0` turns that cap off.

## Configuration

You configure the crate with environment variables. The provider reads them into `ImageConfig` in `src/config.rs`.

| Env var | Default | What it does |
|---|---|---|
| `IMAGE_DEFAULT_FORMAT` | `png` | Format `ImageManager::encode` uses when none is given |
| `IMAGE_JPEG_QUALITY` | `90` | JPEG quality (1-100) for that default |
| `IMAGE_MAX_WIDTH` | `16384` | Largest width, in pixels, the manager reads |
| `IMAGE_MAX_HEIGHT` | `16384` | Largest height, in pixels, the manager reads |
| `IMAGE_MAX_PIXELS` | `100000000` | Largest pixel count the manager reads |

A bad `IMAGE_DEFAULT_FORMAT` value falls back to PNG. A JPEG quality outside 1-100 is clamped. The config struct also exposes `default_format`, `jpeg_quality`, and `limits` methods, so you can build a manager by hand with any values.

## Limitations

- Only the first frame of an animated GIF or WebP is decoded. There is no animation support.
- WebP encodes losslessly; the quality setting only affects JPEG.
- ICO encodes only images up to 256x256. Larger images fail with an error.
- AVIF is not supported: encoding it needs the `avif` feature of the `image` crate and its heavy encoder dependency, so `Format::detect` and `from_name` return `None` for it.
- There is no arbitrary-angle rotation. Quarter turns and mirrors are the only rotations, because the `image` crate has no affine transform.
- Re-encoding drops EXIF and colour-profile metadata. The crate reads the orientation tag and nothing else from EXIF.
- `Image::from_dynamic` bypasses the limits, because the caller already holds the decoded pixels.
- Optimisation (lossless file shrinking with tools like `jpegoptim` and `pngquant`) is not part of this crate. You use `rupirate-image-optimizer` for that, after saving.
- The crate has never run in a real app, and its audit was its author's own, not independent. Database proofs do not apply: this crate has no database. Redis is never tested live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image/LICENSE).
