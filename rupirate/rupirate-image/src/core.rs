//! The [`Image`] type: opening, decoding, creating, and inspecting
//! images. Geometric operations live in `src/transform.rs`, colour
//! and drawing in `src/effects.rs`, watermarks in
//! `src/watermark.rs`, and encoding in `src/encode.rs`.

use std::path::{Path, PathBuf};

use image::{DynamicImage, GenericImageView, Rgba};

use crate::{ImageError, Limits, Orientation};

/// An image being edited. Operations chain by value, in one
/// vocabulary: `open`/`from_bytes`, `resize`/`cover`/`thumbnail`,
/// `encode`/`save`.
///
/// ```rust
/// use rupirate_image::{Format, Image};
///
/// let png = Image::solid(800, 600, [200, 100, 50])
///     .resize(400, 400)
///     .grayscale()
///     .encode(Format::Jpeg { quality: 85 })
///     .unwrap();
/// assert!(!png.is_empty());
/// ```
///
/// There is no chain-state output configuration: JPEG quality
/// lives only in `Format::Jpeg { quality }`, the output format is named at
/// encode/save time, and padding colours are explicit arguments
/// ([`Image::pad`], [`Image::pad_down`]).
///
/// Images decoded from bytes or files go through [`Limits`] first:
/// the header is checked before any decoder allocates a pixel
/// buffer, so a decompression bomb (a tiny file claiming huge
/// dimensions) fails fast with [`ImageError::TooLarge`] instead of
/// forcing a ~500 MB decode. The decoded size is checked again, in
/// case a header lied or could not be read. See
/// [`Image::from_bytes_with_limits`] / [`Image::open_with_limits`]
/// and the `*_unlimited` opt-outs. Sizes produced by operations
/// are clamped to the same limits; [`Image::from_dynamic`] is the
/// only way in that bypasses them, because the caller already
/// holds the decoded pixels.
#[derive(Clone, Debug)]
pub struct Image {
    pub(crate) inner: DynamicImage,
    pub(crate) source_path: Option<PathBuf>,
}

impl Image {
    pub(crate) fn from_inner(inner: DynamicImage, source_path: Option<PathBuf>) -> Self {
        Self { inner, source_path }
    }

    /// Decode an image from bytes (PNG, JPEG, GIF, WebP, BMP, TIFF,
    /// ICO, ...). Images over the default [`Limits`] are rejected
    /// with [`ImageError::TooLarge`]; undecodable bytes fail with
    /// [`ImageError::Unreadable`].
    ///
    /// The pixels come back exactly as stored: EXIF orientation is
    /// *not* applied, so a phone photo stored sideways stays sideways.
    /// Use [`Image::from_bytes_oriented`] when the stored orientation should
    /// be honoured. Only the first frame of an animated GIF or WebP is
    /// decoded.
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Result<Self, ImageError> {
        Self::from_bytes_with_limits(bytes, Limits::default())
    }

    /// Decode an image from bytes with explicit [`Limits`]. The header
    /// is read first and checked against the limits, so an over-limit
    /// image fails before any pixel buffer is allocated.
    pub fn from_bytes_with_limits(
        bytes: impl AsRef<[u8]>,
        limits: Limits,
    ) -> Result<Self, ImageError> {
        let bytes = bytes.as_ref();
        if let Ok((width, height)) = Self::dimensions_of(bytes) {
            limits.check_dimensions(width, height)?;
        }
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|source| ImageError::Unreadable {
                path: "<bytes>".to_string(),
                source: Box::new(image::ImageError::IoError(source)),
            })?;
        reader.limits(limits.to_image_limits());
        let inner = reader.decode().map_err(|source| ImageError::Unreadable {
            path: "<bytes>".to_string(),
            source: Box::new(source),
        })?;
        // A header that could not be read, or that understated the
        // size, must not smuggle an over-limit image past the pixel
        // cap (the image crate's own limits have no pixel count).
        limits.check_dimensions(inner.width(), inner.height())?;
        Ok(Self::from_inner(inner, None))
    }

    /// Decode an image from bytes with the dimension and pixel caps
    /// removed. Use only for trusted input: a hostile file can force an
    /// allocation as large as its header claims, up to the `image`
    /// crate's own 512 MiB allocation cap, which still applies.
    pub fn from_bytes_unlimited(bytes: impl AsRef<[u8]>) -> Result<Self, ImageError> {
        Self::from_bytes_with_limits(bytes, Limits::no_limits())
    }

    /// Decode an image from a file. Images over the default [`Limits`]
    /// are rejected. The format is sniffed from the file's content,
    /// not from its extension.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        Self::open_with_limits(path, Limits::default())
    }

    /// Decode an image from a file with explicit [`Limits`]. The
    /// header is read first and checked, so an over-limit file fails
    /// before any pixel buffer is allocated, and the file is never
    /// read fully into memory first.
    pub fn open_with_limits(path: impl AsRef<Path>, limits: Limits) -> Result<Self, ImageError> {
        let path = path.as_ref();
        if let Ok(reader) = image::ImageReader::open(path) {
            if let Ok(reader) = reader.with_guessed_format() {
                if let Ok((width, height)) = reader.into_dimensions() {
                    limits.check_dimensions(width, height)?;
                }
            }
        }
        let unreadable = |source: image::ImageError| ImageError::Unreadable {
            path: path.display().to_string(),
            source: Box::new(source),
        };
        let mut reader = image::ImageReader::open(path)
            .map_err(|source| unreadable(image::ImageError::IoError(source)))?
            .with_guessed_format()
            .map_err(|source| unreadable(image::ImageError::IoError(source)))?;
        reader.limits(limits.to_image_limits());
        let inner = reader.decode().map_err(unreadable)?;
        limits.check_dimensions(inner.width(), inner.height())?;
        Ok(Self::from_inner(inner, Some(path.to_path_buf())))
    }

    /// Decode an image from a file with the dimension and pixel caps
    /// removed. The format is still sniffed from the file's content,
    /// not its extension. Use only for trusted input.
    pub fn open_unlimited(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        Self::open_with_limits(path, Limits::no_limits())
    }

    /// Decode an image from bytes and rotate/flip it according to
    /// its EXIF orientation tag, so a phone photo displays the way
    /// up. The same [`Limits`] as [`Image::from_bytes`] apply.
    /// Images without an orientation tag come back unchanged.
    pub fn from_bytes_oriented(bytes: impl AsRef<[u8]>) -> Result<Self, ImageError> {
        let bytes = bytes.as_ref();
        let image = Self::from_bytes(bytes)?;
        Ok(match Orientation::from_bytes(bytes) {
            Some(orientation) => image.orient(orientation),
            None => image,
        })
    }

    /// Decode an image from a file and apply its EXIF orientation,
    /// like [`Image::from_bytes_oriented`]. Only the first megabyte
    /// of the file
    /// is read to find the tag; the pixels decode through
    /// [`Image::open`], so a huge file is never read whole into
    /// memory.
    pub fn open_oriented(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        let path = path.as_ref();
        let image = Self::open(path)?;
        let orientation = std::fs::File::open(path)
            .and_then(|file| {
                use std::io::Read as _;
                let mut prefix = Vec::new();
                file.take(1_048_576).read_to_end(&mut prefix)?;
                Ok(prefix)
            })
            .ok()
            .and_then(|prefix| Orientation::from_bytes(&prefix));
        Ok(match orientation {
            Some(orientation) => image.orient(orientation),
            None => image,
        })
    }

    /// The `(width, height)` of image bytes, read from the header
    /// without decoding any pixels. Cheap enough to call before
    /// deciding whether to decode at all.
    pub fn dimensions_of(bytes: impl AsRef<[u8]>) -> Result<(u32, u32), ImageError> {
        image::ImageReader::new(std::io::Cursor::new(bytes.as_ref()))
            .with_guessed_format()
            .map_err(|source| ImageError::Unreadable {
                path: "<bytes>".to_string(),
                source: Box::new(image::ImageError::IoError(source)),
            })?
            .into_dimensions()
            .map_err(|source| ImageError::Unreadable {
                path: "<bytes>".to_string(),
                source: Box::new(source),
            })
    }

    /// Rotate/flip the image the way an [`Orientation`] says it
    /// should be displayed.
    pub fn orient(mut self, orientation: Orientation) -> Self {
        self.inner = match orientation {
            Orientation::Normal => return self,
            Orientation::FlipHorizontal => self.inner.fliph(),
            Orientation::Rotate180 => self.inner.rotate180(),
            Orientation::FlipVertical => self.inner.flipv(),
            Orientation::Transpose => self.inner.fliph().rotate270(),
            Orientation::Rotate90 => self.inner.rotate90(),
            Orientation::Transverse => self.inner.flipv().rotate270(),
            Orientation::Rotate270 => self.inner.rotate270(),
        };
        self
    }

    /// Wrap a [`DynamicImage`] from the `image` crate. This bypasses
    /// the [`Limits`]: the caller already holds the decoded pixels.
    pub fn from_dynamic(image: DynamicImage) -> Self {
        Self::from_inner(image, None)
    }

    /// The underlying [`DynamicImage`], for operations this crate
    /// does not cover.
    pub fn into_inner(self) -> DynamicImage {
        self.inner
    }

    /// A reference to the underlying [`DynamicImage`].
    pub fn inner(&self) -> &DynamicImage {
        &self.inner
    }

    /// A blank black image. Dimensions over the default [`Limits`] are
    /// clamped down, keeping the aspect ratio. Use [`Image::try_new`]
    /// when an over-limit size should be an error instead.
    pub fn new(width: u32, height: u32) -> Self {
        Self::new_with_limits(width, height, Limits::default())
    }

    /// A blank black image, clamped to `limits`.
    pub fn new_with_limits(width: u32, height: u32, limits: Limits) -> Self {
        let (width, height) = limits.clamp_dimensions(width, height);
        Self::from_inner(DynamicImage::new_rgb8(width, height), None)
    }

    /// A blank black image of exactly `width` x `height`, or
    /// [`ImageError::TooLarge`] when that size is over the default
    /// [`Limits`], instead of silently clamping like [`Image::new`].
    pub fn try_new(width: u32, height: u32) -> Result<Self, ImageError> {
        Limits::default().check_dimensions(width, height)?;
        Ok(Self::from_inner(
            DynamicImage::new_rgb8(width.max(1), height.max(1)),
            None,
        ))
    }

    /// A solid-colour image. Dimensions over the default [`Limits`] are
    /// clamped down, keeping the aspect ratio. Use
    /// [`Image::try_solid`] when an over-limit size should be an
    /// error instead.
    pub fn solid(width: u32, height: u32, rgb: [u8; 3]) -> Self {
        Self::solid_with_limits(width, height, rgb, Limits::default())
    }

    /// A solid-colour image, clamped to `limits`.
    pub fn solid_with_limits(width: u32, height: u32, rgb: [u8; 3], limits: Limits) -> Self {
        let (width, height) = limits.clamp_dimensions(width, height);
        let mut buffer = image::RgbImage::new(width, height);
        for pixel in buffer.pixels_mut() {
            *pixel = image::Rgb(rgb);
        }
        Self::from_inner(DynamicImage::ImageRgb8(buffer), None)
    }

    /// A solid-colour image of exactly `width` x `height`, or
    /// [`ImageError::TooLarge`] when that size is over the default
    /// [`Limits`].
    pub fn try_solid(width: u32, height: u32, rgb: [u8; 3]) -> Result<Self, ImageError> {
        Limits::default().check_dimensions(width, height)?;
        Ok(Self::solid_with_limits(
            width,
            height,
            rgb,
            Limits::no_limits(),
        ))
    }

    /// The width, in pixels.
    pub fn width(&self) -> u32 {
        self.inner.width()
    }

    /// The height, in pixels.
    pub fn height(&self) -> u32 {
        self.inner.height()
    }

    /// `(width, height)`.
    pub fn dimensions(&self) -> (u32, u32) {
        self.inner.dimensions()
    }

    /// Width divided by height (`1.0` is square, `1.78` is 16:9).
    /// A zero-height image reports `0.0`.
    pub fn aspect_ratio(&self) -> f64 {
        if self.height() == 0 {
            0.0
        } else {
            self.width() as f64 / self.height() as f64
        }
    }

    /// True when the image is wider than it is tall.
    pub fn is_landscape(&self) -> bool {
        self.width() > self.height()
    }

    /// True when the image is taller than it is wide.
    pub fn is_portrait(&self) -> bool {
        self.height() > self.width()
    }

    /// True when the image is exactly square.
    pub fn is_square(&self) -> bool {
        self.width() == self.height()
    }

    /// The colour of one pixel. Panics when `x` or `y` is outside the
    /// image; use [`Image::try_pixel`] for a checked read.
    pub fn pixel(&self, x: u32, y: u32) -> Rgba<u8> {
        self.inner.get_pixel(x, y)
    }

    /// The colour of one pixel, or `None` when `x` or `y` is outside
    /// the image.
    pub fn try_pixel(&self, x: u32, y: u32) -> Option<Rgba<u8>> {
        if x < self.width() && y < self.height() {
            Some(self.inner.get_pixel(x, y))
        } else {
            None
        }
    }

    /// The raw RGBA8 bytes, row-major.
    pub fn rgba8_bytes(&self) -> Vec<u8> {
        self.inner.to_rgba8().into_raw()
    }
}

/// Shared fixtures for the unit tests redistributed from
/// `rupirate-image-manipulation`'s crate-root test module.
#[cfg(test)]
pub(crate) mod test_helpers {
    use crate::Image;

    /// A 20x10 image: left half red, right half blue.
    pub(crate) fn test_image() -> Image {
        let mut buf: image::ImageBuffer<image::Rgb<u8>, Vec<u8>> = image::ImageBuffer::new(20, 10);
        for (x, _y, pixel) in buf.enumerate_pixels_mut() {
            *pixel = if x < 10 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            };
        }
        Image::from_dynamic(image::DynamicImage::ImageRgb8(buf))
    }

    /// A two-tone image: left half black, right half white.
    pub(crate) fn halves(width: u32, height: u32) -> Image {
        let mut buffer = image::RgbImage::new(width, height);
        for (x, _, pixel) in buffer.enumerate_pixels_mut() {
            let value = if x < width / 2 { 0 } else { 255 };
            *pixel = image::Rgb([value, value, value]);
        }
        Image::from_dynamic(image::DynamicImage::ImageRgb8(buffer))
    }

    /// A 3x2 image whose red channel holds 1-6, left to right, top to
    /// bottom, for checking exact rotations and flips.
    pub(crate) fn numbered() -> Image {
        let mut buffer = image::RgbImage::new(3, 2);
        for (x, y, pixel) in buffer.enumerate_pixels_mut() {
            *pixel = image::Rgb([(y * 3 + x + 1) as u8, 0, 0]);
        }
        Image::from_dynamic(image::DynamicImage::ImageRgb8(buffer))
    }

    /// The red channel of an image as rows.
    pub(crate) fn red_rows(image: &Image) -> Vec<Vec<u8>> {
        (0..image.height())
            .map(|y| (0..image.width()).map(|x| image.pixel(x, y)[0]).collect())
            .collect()
    }

    pub(crate) fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rupirate-image-{}-{name}", std::process::id()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_helpers::{temp_path, test_image};
    use crate::orientation::exif_app1;
    use crate::Format;
    use crate::{BorderType, Position, WatermarkOptions};

    fn red_square() -> Image {
        Image::solid(100, 100, [255, 0, 0])
    }

    /// A 3x2 image whose red channel holds 1-6, left to right, top to
    /// bottom, for checking exact rotations and flips.
    fn numbered() -> Image {
        let mut buffer = image::RgbImage::new(3, 2);
        for (x, y, pixel) in buffer.enumerate_pixels_mut() {
            *pixel = image::Rgb([(y * 3 + x + 1) as u8, 0, 0]);
        }
        Image::from_dynamic(DynamicImage::ImageRgb8(buffer))
    }

    /// The red channel of an image as rows.
    fn red_rows(image: &Image) -> Vec<Vec<u8>> {
        (0..image.height())
            .map(|y| (0..image.width()).map(|x| image.pixel(x, y)[0]).collect())
            .collect()
    }

    /// A two-tone image: left half black, right half white.
    fn halves(width: u32, height: u32) -> Image {
        let mut buffer = image::RgbImage::new(width, height);
        for (x, _, pixel) in buffer.enumerate_pixels_mut() {
            let value = if x < width / 2 { 0 } else { 255 };
            *pixel = image::Rgb([value, value, value]);
        }
        Image::from_dynamic(DynamicImage::ImageRgb8(buffer))
    }

    #[test]
    fn resize_keeps_aspect_ratio() {
        let image = Image::solid(200, 100, [10, 20, 30]).resize(100, 100);
        assert_eq!(image.dimensions(), (100, 50));
    }

    #[test]
    fn resize_exact_stretches() {
        let image = Image::solid(200, 100, [10, 20, 30]).resize_exact(50, 50);
        assert_eq!(image.dimensions(), (50, 50));
    }

    #[test]
    fn cover_fills_without_letterbox() {
        let image = Image::solid(200, 100, [10, 20, 30]).cover(50, 50);
        assert_eq!(image.dimensions(), (50, 50));
    }

    #[test]
    fn crop_clamped_clamps_to_the_image() {
        // The clamping crop kept its behaviour under a clear name;
        // the canonical crop is strict and rejects this rectangle.
        let image = red_square().crop_clamped(90, 90, 100, 100);
        assert_eq!(image.dimensions(), (10, 10));
        assert!(matches!(
            red_square().crop(90, 90, 100, 100).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
    }

    #[test]
    fn rotations_swap_dimensions() {
        assert_eq!(red_square().rotate90().dimensions(), (100, 100));
        let wide = Image::solid(200, 100, [1, 2, 3]).rotate90();
        assert_eq!(wide.dimensions(), (100, 200));
    }

    #[test]
    fn grayscale_makes_equal_channels() {
        let pixel = red_square().grayscale().pixel(0, 0);
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
    }

    #[test]
    fn invert_flips_colours() {
        let pixel = red_square().invert().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [0, 255, 255]);
    }

    #[test]
    fn watermark_paints_over_the_corner() {
        let mark = Image::solid(20, 20, [0, 0, 255]);
        let image = red_square().watermark(&mark, WatermarkOptions::new());
        // The 20px mark sits 10px from the corner, so (75, 75) is inside it.
        let pixel = image.pixel(75, 75);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [0, 0, 255]);
    }

    #[test]
    fn png_round_trips() {
        let bytes = red_square().encode(Format::Png).unwrap();
        let decoded = Image::from_bytes(bytes).unwrap();
        assert_eq!(decoded.dimensions(), (100, 100));
        assert_eq!(decoded.pixel(0, 0)[0], 255);
    }

    #[test]
    fn jpeg_round_trips_within_tolerance() {
        let bytes = red_square()
            .encode(crate::Format::Jpeg { quality: 95 })
            .unwrap();
        let decoded = Image::from_bytes(bytes).unwrap();
        assert_eq!(decoded.dimensions(), (100, 100));
        // JPEG is lossy; red must survive, roughly.
        assert!(decoded.pixel(50, 50)[0] > 200);
    }

    #[test]
    fn reading_garbage_fails() {
        assert!(Image::from_bytes(b"this is not an image").is_err());
    }

    #[test]
    fn huge_dimensions_are_clamped_not_allocated() {
        // Allocation-only paths: the clamp keeps these small in memory.
        let image = Image::new(100_000, 100_000);
        assert_eq!(image.dimensions(), (10_000, 10_000));
        let image = Image::solid(100_000, 100, [1, 2, 3]);
        assert_eq!(image.dimensions(), (16_384, 16));
        // Resampling paths use thin shapes, so the clamped result stays
        // small and the test stays fast; the 10000x10000 pixel-cap case
        // is covered by the pure-math test in limits.rs.
        let image = Image::solid(200, 10, [1, 2, 3]).resize_exact(50_000, 10);
        assert_eq!(image.dimensions(), (16_384, 3));
        // scale() clamps the exact target to the limits, keeping the
        // aspect: 200000x200 lands at the 16384 width cap.
        let image = Image::solid(2000, 2, [1, 2, 3]).scale(100.0);
        assert_eq!(image.dimensions(), (16_384, 16));
        // A non-finite factor leaves the image unchanged.
        let image = Image::solid(100, 100, [1, 2, 3]).scale(f32::NAN);
        assert_eq!(image.dimensions(), (100, 100));
    }

    /// A PNG that claims 16000x8000 RGBA but carries one scanline of
    /// data. Hand-built, byte by byte, so no constructor clamps it: the
    /// file is ~64 KB and decodes to 512,000,000 bytes.
    fn png_bomb() -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc: u32 = 0xFFFF_FFFF;
            for &byte in data {
                crc ^= byte as u32;
                for _ in 0..8 {
                    crc = if crc & 1 != 0 {
                        (crc >> 1) ^ 0xEDB8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            !crc
        }
        fn chunk(kind: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            let mut crc_data = kind.to_vec();
            crc_data.extend_from_slice(data);
            out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
        }
        let width: u32 = 16_000;
        let height: u32 = 8_000;
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        chunk(b"IHDR", &ihdr, &mut png);
        // One stored zlib block: one scanline (filter 0 + 64000 zeros).
        let row = vec![0u8; 1 + 4 * width as usize];
        let mut zlib = vec![0x78, 0x01, 0x01];
        zlib.extend_from_slice(&(row.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(row.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(&row);
        zlib.extend_from_slice(&1u32.to_be_bytes()); // adler32 of zeros
        chunk(b"IDAT", &zlib, &mut png);
        chunk(b"IEND", &[], &mut png);
        png
    }

    #[test]
    fn decompression_bomb_is_rejected_fast() {
        let bomb = png_bomb();
        assert!(bomb.len() < 100_000, "bomb is {} bytes", bomb.len());
        // The default limits (100M pixels) reject it from the header,
        // before any pixel buffer is allocated.
        let error = Image::from_bytes(&bomb).unwrap_err();
        assert!(matches!(error, ImageError::TooLarge { .. }), "{error:?}");
        // With limits that allow it, the header check passes and the
        // failure moves to the truncated pixel data instead.
        let wide = Limits {
            max_width: 20_000,
            max_height: 20_000,
            max_pixels: 200_000_000,
        };
        let error = Image::from_bytes_with_limits(&bomb, wide).unwrap_err();
        assert!(!matches!(error, ImageError::TooLarge { .. }), "{error:?}");
    }

    #[test]
    fn custom_limits_gate_small_images_too() {
        let bytes = red_square().encode(Format::Png).unwrap();
        let tight = Limits {
            max_width: 50,
            max_height: 50,
            max_pixels: 2_500,
        };
        assert!(Image::from_bytes_with_limits(&bytes, tight).is_err());
        assert!(Image::from_bytes_with_limits(&bytes, Limits::default()).is_ok());
        assert!(Image::from_bytes_unlimited(&bytes).is_ok());
    }

    #[test]
    fn dimensions_of_reads_only_the_header() {
        let bytes = red_square().encode(Format::Png).unwrap();
        assert_eq!(Image::dimensions_of(&bytes).unwrap(), (100, 100));
        assert_eq!(Format::detect(&bytes), Some(Format::Png));
        assert!(Image::dimensions_of(b"garbage").is_err());
        assert_eq!(Format::detect(b"garbage"), None);
    }

    #[test]
    fn try_pixel_is_checked() {
        let image = red_square();
        assert!(image.try_pixel(99, 99).is_some());
        assert_eq!(image.try_pixel(100, 0), None);
        assert_eq!(image.try_pixel(0, 100), None);
    }

    #[test]
    fn orient_matches_the_exif_table() {
        // Rows of the source: [1, 2, 3] / [4, 5, 6].
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(1).unwrap())),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(2).unwrap())),
            vec![vec![3, 2, 1], vec![6, 5, 4]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(3).unwrap())),
            vec![vec![6, 5, 4], vec![3, 2, 1]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(4).unwrap())),
            vec![vec![4, 5, 6], vec![1, 2, 3]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(5).unwrap())),
            vec![vec![1, 4], vec![2, 5], vec![3, 6]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(6).unwrap())),
            vec![vec![4, 1], vec![5, 2], vec![6, 3]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(7).unwrap())),
            vec![vec![6, 3], vec![5, 2], vec![4, 1]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(8).unwrap())),
            vec![vec![3, 6], vec![2, 5], vec![1, 4]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(0).unwrap_or(Orientation::Normal))),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(9).unwrap_or(Orientation::Normal))),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
    }

    #[test]
    fn from_bytes_oriented_applies_exif() {
        // A real JPEG (100x50) with an EXIF orientation 6 tag spliced
        // in right after the SOI marker.
        let mut jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(crate::Format::Jpeg { quality: 90 })
            .unwrap();
        assert_eq!(Orientation::from_bytes(&jpeg), None);
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&exif_app1(6, true));
        with_exif.extend_from_slice(&jpeg[2..]);
        assert_eq!(
            Orientation::from_bytes(&with_exif),
            Some(Orientation::Rotate90)
        );
        assert_eq!(
            Image::from_bytes(&with_exif).unwrap().dimensions(),
            (100, 50)
        );
        assert_eq!(
            Image::from_bytes_oriented(&with_exif).unwrap().dimensions(),
            (50, 100)
        );
        // Without EXIF, from_bytes_oriented is a plain decode.
        jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(crate::Format::Jpeg { quality: 90 })
            .unwrap();
        assert_eq!(
            Image::from_bytes_oriented(&jpeg).unwrap().dimensions(),
            (100, 50)
        );
    }

    #[test]
    fn resize_width_and_height_keep_aspect() {
        let image = Image::solid(200, 100, [1, 2, 3]).resize_width(100);
        assert_eq!(image.dimensions(), (100, 50));
        let image = Image::solid(200, 100, [1, 2, 3]).resize_height(50);
        assert_eq!(image.dimensions(), (100, 50));
    }

    #[test]
    fn pad_fills_with_colour() {
        let image = Image::solid(200, 100, [255, 0, 0]).pad(100, 100, [0, 0, 255]);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(5, 5)[2], 255); // padding
        assert_eq!(image.pixel(50, 50)[0], 255); // centred image
    }

    #[test]
    fn border_adds_a_frame() {
        let image = Image::solid(100, 100, [255, 0, 0]).border(10, BorderType::Expand, [0, 0, 255]);
        assert_eq!(image.dimensions(), (120, 120));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(60, 60)[0], 255);
        // A border that would blow the limits shrinks to the largest
        // size that fits: (16384 - 16000) / 2 = 192.
        let image =
            Image::solid(16_000, 100, [1, 2, 3]).border(10_000, BorderType::Expand, [0, 0, 0]);
        assert_eq!(image.dimensions(), (16_384, 484));
    }

    #[test]
    fn pixelate_flattens_blocks() {
        let image = halves(4, 4).pixelate(2);
        assert_eq!(image.dimensions(), (4, 4));
        assert_eq!(image.pixel(0, 0)[0], 0);
        assert_eq!(image.pixel(3, 0)[0], 255);
        assert_eq!(image.pixel(0, 3)[0], 0);
        // A solid image survives pixelation unchanged.
        let image = Image::solid(100, 100, [9, 8, 7]).pixelate(10);
        assert_eq!(image.pixel(50, 50), image::Rgba([9, 8, 7, 255]));
    }

    #[test]
    fn sepia_warms_colours() {
        let pixel = Image::solid(10, 10, [255, 255, 255]).sepia().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [255, 255, 238]);
        let pixel = Image::solid(10, 10, [255, 0, 0]).sepia().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [100, 88, 69]);
    }

    #[test]
    fn focal_crop_keeps_the_subject() {
        let left = halves(200, 100).focal_crop(50, 50, 0.1, 0.5);
        assert_eq!(left.dimensions(), (50, 50));
        assert_eq!(left.pixel(25, 25)[0], 0);
        let right = halves(200, 100).focal_crop(50, 50, 0.9, 0.5);
        assert_eq!(right.pixel(25, 25)[0], 255);
        // Out-of-range focal points clamp to the edges.
        let clamped = halves(200, 100).focal_crop(50, 50, -5.0, 5.0);
        assert_eq!(clamped.dimensions(), (50, 50));
    }

    #[test]
    fn watermark_at_clips_instead_of_panicking() {
        let mark = Image::solid(20, 20, [0, 0, 255]);
        let image = red_square().watermark_at(&mark, -10, -10, 1.0);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(0, 0)[2], 255);
        let image = red_square().watermark_at(&mark, 90, 90, 1.0);
        assert_eq!(image.pixel(95, 95)[2], 255);
        assert_eq!(image.pixel(50, 50)[0], 255);
        // Zero opacity leaves the image untouched.
        let image = red_square().watermark(
            &mark,
            WatermarkOptions::new()
                .position(Position::Center)
                .opacity(0.0),
        );
        assert_eq!(image.pixel(50, 50)[0], 255);
    }

    #[test]
    fn tiff_and_ico_round_trip() {
        let bytes = Image::solid(40, 30, [9, 8, 7])
            .encode(crate::Format::Tiff)
            .unwrap();
        let decoded = Image::from_bytes(bytes).unwrap();
        assert_eq!(decoded.dimensions(), (40, 30));
        assert_eq!(decoded.pixel(0, 0)[0], 9);
        let bytes = Image::solid(32, 32, [9, 8, 7])
            .encode(crate::Format::Ico)
            .unwrap();
        assert_eq!(Image::from_bytes(bytes).unwrap().dimensions(), (32, 32));
        // ICO cannot hold images over 256x256.
        assert!(Image::solid(300, 300, [1, 2, 3])
            .encode(crate::Format::Ico)
            .is_err());
    }

    #[test]
    fn try_constructors_error_instead_of_clamping() {
        assert!(Image::try_new(100_000, 100_000).is_err());
        assert_eq!(Image::try_new(800, 600).unwrap().dimensions(), (800, 600));
        assert!(Image::try_solid(16_000, 8_000, [0, 0, 0]).is_err());
        assert_eq!(
            Image::try_solid(10, 10, [1, 2, 3]).unwrap().dimensions(),
            (10, 10)
        );
    }

    #[test]
    fn aspect_and_orientation_helpers() {
        let image = Image::solid(160, 90, [0, 0, 0]);
        assert!(image.is_landscape());
        assert!(!image.is_portrait());
        assert!(!image.is_square());
        assert!((image.aspect_ratio() - 16.0 / 9.0).abs() < 0.01);
        assert!(Image::solid(90, 160, [0, 0, 0]).is_portrait());
        assert!(Image::solid(50, 50, [0, 0, 0]).is_square());
        let turned = Image::solid(100, 50, [0, 0, 0]).orient(crate::Orientation::Rotate90);
        assert_eq!(turned.dimensions(), (50, 100));
        assert_eq!(Orientation::from_bytes(b"garbage"), None);
        // into_inner / inner expose the DynamicImage.
        let image = Image::solid(10, 10, [1, 2, 3]);
        assert_eq!(image.inner().width(), 10);
        assert_eq!(image.into_inner().height(), 10);
    }

    #[test]
    fn contrast_ignores_non_finite_values() {
        let image = red_square().contrast(f32::NAN);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(0, 0)[0], 255);
        let image = red_square().contrast(f32::INFINITY);
        assert_eq!(image.pixel(0, 0)[0], 255);
    }

    #[test]
    fn chained_operations_and_png_round_trip() {
        let path = temp_path("chain.png");
        test_image().resize(10, 5).grayscale().save(&path).unwrap();
        let loaded = Image::open(&path).unwrap();
        assert_eq!(loaded.width(), 10);
        assert_eq!(loaded.height(), 5);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn jpeg_save_respects_extension_and_quality() {
        let path = temp_path("quality.jpg");
        // Extension inference saves JPEG at quality 90; an explicit
        // quality goes through save_as.
        test_image()
            .save_as(&path, Format::Jpeg { quality: 50 })
            .unwrap();
        assert!(path.exists());
        let loaded = Image::open(&path).unwrap();
        assert_eq!(loaded.width(), 20);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn unsupported_output_format_is_an_error() {
        assert!(matches!(
            test_image().save("/tmp/out.avif").unwrap_err(),
            ImageError::UnsupportedFormat(_)
        ));
    }

    #[test]
    fn missing_input_file_is_an_error() {
        assert!(matches!(
            Image::open("/tmp/definitely-not-an-image-xyz.png").unwrap_err(),
            ImageError::Unreadable { .. }
        ));
    }

    #[test]
    fn try_pixel_bounds_are_checked() {
        let image = test_image();
        assert!(image.try_pixel(19, 9).is_some());
        assert_eq!(image.try_pixel(20, 0), None);
        assert_eq!(image.try_pixel(0, 10), None);
    }

    #[test]
    fn new_and_solid_are_clamped_not_allocated() {
        let image = Image::new(100_000, 100_000);
        assert_eq!(image.dimensions(), (10_000, 10_000));
        let image = Image::solid(100_000, 100, [1, 2, 3]);
        assert_eq!(image.dimensions(), (16_384, 16));
        let image = Image::solid(200, 10, [1, 2, 3]).resize_exact(50_000, 10);
        assert_eq!(image.dimensions(), (16_384, 3));
    }

    #[test]
    fn format_encode_and_base64_round_trip() {
        let png = test_image().encode(Format::Png).unwrap();
        assert_eq!(Format::detect(&png), Some(Format::Png));
        assert_eq!(Image::dimensions_of(&png).unwrap(), (20, 10));
        let decoded = Image::from_bytes(&png).unwrap();
        assert_eq!(decoded.dimensions(), (20, 10));
        let jpeg = test_image().encode(Format::Jpeg { quality: 90 }).unwrap();
        assert_eq!(Format::detect(&jpeg), Some(Format::Jpeg { quality: 90 }));
        // data_url is a data URI that decodes back to the image.
        let uri = test_image().data_url(Format::Png).unwrap();
        assert!(uri.starts_with("data:image/png;base64,"));
        // The hand-written encoder behind data_url agrees with
        // encode_base64 (no base64 crate is involved), and the PNG
        // bytes it wraps decode back to the image.
        assert_eq!(
            uri.strip_prefix("data:image/png;base64,").unwrap(),
            test_image().encode_base64(Format::Png).unwrap()
        );
        assert_eq!(Image::from_bytes(&png).unwrap().dimensions(), (20, 10));
        // TIFF and ICO round-trip through encode.
        let tiff = Image::solid(40, 30, [9, 8, 7])
            .encode(Format::Tiff)
            .unwrap();
        assert_eq!(Image::from_bytes(&tiff).unwrap().dimensions(), (40, 30));
        let ico = Image::solid(32, 32, [9, 8, 7]).encode(Format::Ico).unwrap();
        assert_eq!(Image::from_bytes(&ico).unwrap().dimensions(), (32, 32));
        // ICO cannot hold images over 256x256.
        assert!(Image::solid(300, 300, [1, 2, 3])
            .encode(Format::Ico)
            .is_err());
        // Format detection is content-based, not name-based.
        assert_eq!(Format::from_name("avif"), Some(Format::Avif));
        assert_eq!(Format::from_name("JPG"), Some(Format::Jpeg { quality: 90 }));
        assert_eq!(Format::detect(b"garbage"), None);
        assert!(Image::dimensions_of(b"garbage").is_err());
    }

    #[test]
    fn save_with_format_fallback_and_no_truncation() {
        // A path with no extension cannot infer a format: save
        // errors, save_as names it explicitly.
        let path = temp_path("noext");
        assert!(matches!(
            test_image().save(&path).unwrap_err(),
            ImageError::UnsupportedFormat(_)
        ));
        test_image().save_as(&path, Format::Png).unwrap();
        assert_eq!(Image::open(&path).unwrap().dimensions(), (20, 10));
        let _ = std::fs::remove_file(&path);
        // A failed encode (ICO over 256x256) leaves an existing file alone.
        let path = temp_path("keep.ico");
        std::fs::write(&path, b"keep me").unwrap();
        assert!(Image::solid(300, 300, [1, 2, 3]).save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn orient_table_round_trip() {
        // Rows of the source: [1, 2, 3] / [4, 5, 6].
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(1).unwrap())),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(2).unwrap())),
            vec![vec![3, 2, 1], vec![6, 5, 4]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(3).unwrap())),
            vec![vec![6, 5, 4], vec![3, 2, 1]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(4).unwrap())),
            vec![vec![4, 5, 6], vec![1, 2, 3]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(5).unwrap())),
            vec![vec![1, 4], vec![2, 5], vec![3, 6]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(6).unwrap())),
            vec![vec![4, 1], vec![5, 2], vec![6, 3]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(7).unwrap())),
            vec![vec![6, 3], vec![5, 2], vec![4, 1]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(8).unwrap())),
            vec![vec![3, 6], vec![2, 5], vec![1, 4]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(0).unwrap_or(Orientation::Normal))),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
        assert_eq!(
            red_rows(&numbered().orient(Orientation::from_exif(9).unwrap_or(Orientation::Normal))),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
    }

    #[test]
    fn zero_dimension_images_never_panic() {
        // Only reachable through from_dynamic, since every other
        // constructor clamps to at least 1x1.
        let empty =
            Image::from_dynamic(image::DynamicImage::ImageRgb8(image::RgbImage::new(0, 10)));
        assert_eq!(empty.dimensions(), (0, 10));
        let _ = empty.clone().resize(10, 10);
        let _ = empty.clone().cover(10, 10);
        let _ = empty.clone().pad_down(10, 10, [0, 0, 0]);
        let _ = empty.clone().crop_position(5, 5, Position::Center);
        let _ = empty.clone().pixelate(2);
        let _ = empty.clone().border(5, BorderType::Expand, [0, 0, 0]);
        let _ = empty.clone().scale(2.0);
        let _ = empty
            .clone()
            .watermark_at(&Image::solid(5, 5, [0, 0, 0]), 0, 0, 1.0);
        let _ = empty
            .clone()
            .watermark(&Image::solid(5, 5, [0, 0, 0]), WatermarkOptions::new());
        // And an empty watermark never panics on a real image.
        let empty_mark =
            Image::from_dynamic(image::DynamicImage::ImageRgb8(image::RgbImage::new(0, 0)));
        let image = Image::solid(10, 10, [1, 2, 3])
            .watermark_at(&empty_mark, 0, 0, 1.0)
            .watermark(&empty_mark, WatermarkOptions::new());
        assert_eq!(image.dimensions(), (10, 10));
    }

    #[test]
    fn open_oriented_reads_exif_from_a_file() {
        let path = temp_path("oriented.jpg");
        let jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&crate::orientation::exif_app1(6, true));
        with_exif.extend_from_slice(&jpeg[2..]);
        std::fs::write(&path, &with_exif).unwrap();
        assert_eq!(Image::open(&path).unwrap().dimensions(), (100, 50));
        assert_eq!(Image::open_oriented(&path).unwrap().dimensions(), (50, 100));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn decompression_bomb_is_rejected_from_bytes() {
        let bomb = png_bomb();
        assert!(bomb.len() < 100_000, "bomb is {} bytes", bomb.len());
        // The default limits (100M pixels) reject it from the header,
        // before any pixel buffer is allocated.
        let error = Image::from_bytes(&bomb).unwrap_err();
        assert!(matches!(error, ImageError::TooLarge { .. }), "{error:?}");
        // With limits that allow it, the header check passes and the
        // failure moves to the truncated pixel data instead.
        let wide = Limits {
            max_width: 20_000,
            max_height: 20_000,
            max_pixels: 200_000_000,
        };
        let error = Image::from_bytes_with_limits(&bomb, wide).unwrap_err();
        assert!(!matches!(error, ImageError::TooLarge { .. }), "{error:?}");
        // Custom tight limits gate small images too.
        let bytes = Image::solid(100, 100, [1, 2, 3])
            .encode(Format::Png)
            .unwrap();
        let tight = Limits {
            max_width: 50,
            max_height: 50,
            max_pixels: 2_500,
        };
        assert!(Image::from_bytes_with_limits(&bytes, tight).is_err());
        assert!(Image::from_bytes_with_limits(&bytes, Limits::default()).is_ok());
        assert!(Image::from_bytes_unlimited(&bytes).is_ok());
    }

    #[test]
    fn dimensions_and_format_read_the_header() {
        let bytes = Image::solid(100, 100, [1, 2, 3])
            .encode(Format::Png)
            .unwrap();
        assert_eq!(Image::dimensions_of(&bytes).unwrap(), (100, 100));
        assert_eq!(Format::detect(&bytes), Some(Format::Png));
    }

    #[test]
    fn new_effects_and_inspectors() {
        let image = Image::solid(160, 90, [200, 100, 50]);
        assert!(image.is_landscape());
        assert!((image.aspect_ratio() - 16.0 / 9.0).abs() < 0.01);
        let image = image
            .hue(90)
            .saturation(0.0)
            .opacity(0.5)
            .flatten([255, 255, 255])
            .draw_rectangle(0, 0, 10, 10, [0, 0, 0])
            .trim(0);
        assert_eq!(image.pixel(5, 5)[0], 0);
        assert!(Image::try_new(100_000, 100_000).is_err());
        assert_eq!(
            Image::try_solid(10, 10, [1, 2, 3]).unwrap().dimensions(),
            (10, 10)
        );
        assert_eq!(
            Image::solid(100, 50, [0, 0, 0])
                .orient(crate::Orientation::Rotate90)
                .dimensions(),
            (50, 100)
        );
    }

    #[test]
    fn unlimited_open_sniffs_content_not_the_extension() {
        let path = temp_path("actually-a-png.jpg");
        // Write PNG bytes under a .jpg name: open sniffs content.
        let png = Image::solid(30, 20, [1, 2, 3]).encode(Format::Png).unwrap();
        std::fs::write(&path, &png).unwrap();
        assert_eq!(Image::open(&path).unwrap().dimensions(), (30, 20));
        assert_eq!(Image::open_unlimited(&path).unwrap().dimensions(), (30, 20));
        let _ = std::fs::remove_file(&path);
    }
}
