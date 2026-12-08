use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ExtendedColorType, GenericImageView, ImageResult, Rgba};

use crate::{Format, Limits};

/// Where a watermark sits on the image (`padding` px from the edges,
/// except [`Position::Center`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

/// An image being edited. Operations chain by value, Intervention-style:
///
/// ```rust
/// use rupirate_image::{Format, Image};
///
/// let png = Image::solid(800, 600, [200, 100, 50])
///     .resize(800, 600)
///     .grayscale()
///     .encode(Format::Jpeg { quality: 85 })
///     .unwrap();
/// ```
///
/// Images decoded from bytes or files go through [`Limits`] first: the
/// header is checked before any decoder allocates a pixel buffer, so a
/// decompression bomb (a tiny file claiming huge dimensions) fails fast
/// with an [`image::ImageError::Limits`] error instead of forcing a
/// ~500 MB decode. See [`Image::read_with_limits`] and
/// [`Image::read_unlimited`] for the opt-outs. Sizes produced by
/// operations are clamped to the same limits; [`Image::from_dynamic`]
/// is the only way in that bypasses them, because the caller already
/// holds the decoded pixels.
#[derive(Clone, Debug)]
pub struct Image {
    inner: DynamicImage,
}

impl Image {
    /// Decode an image from bytes (PNG, JPEG, GIF, WebP, BMP, TIFF,
    /// ICO, ...). Images over the default [`Limits`] are rejected.
    ///
    /// The pixels come back exactly as stored: EXIF orientation is
    /// *not* applied, so a phone photo stored sideways stays sideways.
    /// Use [`Image::read_oriented`] when the stored orientation should
    /// be honoured. Only the first frame of an animated GIF or WebP is
    /// decoded.
    pub fn read(bytes: impl AsRef<[u8]>) -> ImageResult<Self> {
        Self::read_with_limits(bytes, Limits::default())
    }

    /// Decode an image from bytes with explicit [`Limits`]. The header
    /// is read first and checked against the limits, so an over-limit
    /// image fails before any pixel buffer is allocated.
    pub fn read_with_limits(bytes: impl AsRef<[u8]>, limits: Limits) -> ImageResult<Self> {
        let bytes = bytes.as_ref();
        if let Ok((width, height)) = Self::dimensions_of(bytes) {
            limits.check_dimensions(width, height)?;
        }
        let mut reader =
            image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
        reader.limits(limits.to_image_limits());
        Ok(Self {
            inner: reader.decode()?,
        })
    }

    /// Decode an image from bytes with the dimension and pixel caps
    /// removed. Use only for trusted input: a hostile file can force an
    /// allocation as large as its header claims, up to the `image`
    /// crate's own 512 MiB allocation cap, which still applies.
    pub fn read_unlimited(bytes: impl AsRef<[u8]>) -> ImageResult<Self> {
        Ok(Self {
            inner: image::load_from_memory(bytes.as_ref())?,
        })
    }

    /// Decode an image from a file. Images over the default [`Limits`]
    /// are rejected. The format is sniffed from the file's content,
    /// not from its extension.
    pub fn open(path: impl AsRef<std::path::Path>) -> ImageResult<Self> {
        Self::open_with_limits(path, Limits::default())
    }

    /// Decode an image from a file with explicit [`Limits`].
    pub fn open_with_limits(
        path: impl AsRef<std::path::Path>,
        limits: Limits,
    ) -> ImageResult<Self> {
        let path = path.as_ref();
        if let Ok(reader) = image::ImageReader::open(path) {
            if let Ok(reader) = reader.with_guessed_format() {
                if let Ok((width, height)) = reader.into_dimensions() {
                    limits.check_dimensions(width, height)?;
                }
            }
        }
        let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
        reader.limits(limits.to_image_limits());
        Ok(Self {
            inner: reader.decode()?,
        })
    }

    /// Decode an image from a file with the dimension and pixel caps
    /// removed. Use only for trusted input.
    pub fn open_unlimited(path: impl AsRef<std::path::Path>) -> ImageResult<Self> {
        Ok(Self {
            inner: image::open(path)?,
        })
    }

    /// Decode an image from bytes and rotate/flip it according to its
    /// EXIF orientation tag, so a phone photo displays the way up. The
    /// same [`Limits`] as [`Image::read`] apply. Images without an
    /// orientation tag come back unchanged.
    pub fn read_oriented(bytes: impl AsRef<[u8]>) -> ImageResult<Self> {
        let bytes = bytes.as_ref();
        let image = Self::read(bytes)?;
        Ok(image.apply_orientation(Self::exif_orientation(bytes).unwrap_or(1)))
    }

    /// Decode an image from a file and apply its EXIF orientation, like
    /// [`Image::read_oriented`].
    pub fn open_oriented(path: impl AsRef<std::path::Path>) -> ImageResult<Self> {
        let bytes = std::fs::read(path.as_ref()).map_err(image::ImageError::IoError)?;
        Self::read_oriented(bytes)
    }

    /// The EXIF orientation tag (1-8) of JPEG or TIFF bytes, or `None`
    /// when the bytes carry no orientation. Other formats always return
    /// `None`.
    pub fn exif_orientation(bytes: impl AsRef<[u8]>) -> Option<u8> {
        crate::orientation::orientation_from_bytes(bytes.as_ref())
    }

    /// The format of image bytes, detected from their content, or
    /// `None` when the bytes are not a format this crate encodes.
    /// Detection looks at magic bytes, not at any file name, so a PNG
    /// renamed to `.jpg` still detects as PNG.
    pub fn format_of(bytes: impl AsRef<[u8]>) -> Option<Format> {
        Format::detect(bytes)
    }

    /// The `(width, height)` of image bytes, read from the header
    /// without decoding any pixels. Cheap enough to call before
    /// deciding whether to decode at all.
    pub fn dimensions_of(bytes: impl AsRef<[u8]>) -> ImageResult<(u32, u32)> {
        image::ImageReader::new(std::io::Cursor::new(bytes.as_ref()))
            .with_guessed_format()?
            .into_dimensions()
    }

    /// Rotate/flip the image the way an EXIF orientation tag says it
    /// should be displayed: 1 is a no-op, 2 mirrors horizontally, 3
    /// rotates 180, 4 mirrors vertically, 5 transposes, 6 rotates 90
    /// clockwise, 7 flips transversely, 8 rotates 90 counter-clockwise.
    /// Any other value is a no-op.
    pub fn apply_orientation(mut self, orientation: u8) -> Self {
        self.inner = match orientation {
            2 => self.inner.fliph(),
            3 => self.inner.rotate180(),
            4 => self.inner.flipv(),
            5 => self.inner.fliph().rotate270(),
            6 => self.inner.rotate90(),
            7 => self.inner.flipv().rotate270(),
            8 => self.inner.rotate270(),
            _ => return self,
        };
        self
    }

    /// Wrap a [`DynamicImage`] from the `image` crate. This bypasses
    /// the [`Limits`]: the caller already holds the decoded pixels.
    pub fn from_dynamic(image: DynamicImage) -> Self {
        Self { inner: image }
    }

    /// A blank black image. Dimensions over the default [`Limits`] are
    /// clamped down, keeping the aspect ratio.
    pub fn new(width: u32, height: u32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        Self {
            inner: DynamicImage::new_rgb8(width, height),
        }
    }

    /// A solid-colour image. Dimensions over the default [`Limits`] are
    /// clamped down, keeping the aspect ratio.
    pub fn solid(width: u32, height: u32, rgb: [u8; 3]) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let mut buffer = image::RgbImage::new(width, height);
        for pixel in buffer.pixels_mut() {
            *pixel = image::Rgb(rgb);
        }
        Self {
            inner: DynamicImage::ImageRgb8(buffer),
        }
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

    /// Resize to fit inside `width` × `height`, keeping the aspect ratio
    /// (never stretches; never crops). A target over the default
    /// [`Limits`] is clamped down.
    pub fn resize(mut self, width: u32, height: u32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        self.inner = self.inner.resize(width, height, FilterType::Lanczos3);
        self
    }

    /// Resize to exactly `width` × `height`, stretching if the aspect
    /// ratio differs. A target over the default [`Limits`] is clamped
    /// down.
    pub fn resize_exact(mut self, width: u32, height: u32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let buffer = image::imageops::resize(&self.inner, width, height, FilterType::Lanczos3);
        self.inner = DynamicImage::ImageRgba8(buffer);
        self
    }

    /// Resize to fit inside `width` × `height`, then crop the centre (the
    /// "cover" fit: no letterboxing, no stretching). A target over the
    /// default [`Limits`] is clamped down.
    pub fn cover(mut self, width: u32, height: u32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let (current_width, current_height) = self.dimensions();
        let scale =
            (width as f32 / current_width as f32).max(height as f32 / current_height as f32);
        let scaled_width = ((current_width as f32 * scale).ceil() as u32).max(width);
        let scaled_height = ((current_height as f32 * scale).ceil() as u32).max(height);
        let resized = self
            .inner
            .resize(scaled_width, scaled_height, FilterType::Lanczos3);
        self.inner = resized.crop_imm(
            (scaled_width - width) / 2,
            (scaled_height - height) / 2,
            width,
            height,
        );
        self
    }

    /// Scale by a factor (`0.5` halves each side, `2.0` doubles them).
    /// A result over the default [`Limits`] is clamped down.
    pub fn scale(self, factor: f32) -> Self {
        let (width, height) = self.dimensions();
        let factor = factor.max(0.0);
        self.resize(
            ((width as f32 * factor).round() as u32).max(1),
            ((height as f32 * factor).round() as u32).max(1),
        )
    }

    /// Scale by a device pixel ratio: `dpr(2.0)` doubles each side for
    /// a retina display. The same as [`Image::scale`].
    pub fn dpr(self, factor: f32) -> Self {
        self.scale(factor)
    }

    /// Resize so the width is `width`, keeping the aspect ratio.
    pub fn resize_width(self, width: u32) -> Self {
        let (current_width, current_height) = self.dimensions();
        let width = width.max(1);
        let height =
            ((current_height as f64 * width as f64 / current_width as f64).round() as u32).max(1);
        self.resize(width, height)
    }

    /// Resize so the height is `height`, keeping the aspect ratio.
    pub fn resize_height(self, height: u32) -> Self {
        let (current_width, current_height) = self.dimensions();
        let height = height.max(1);
        let width =
            ((current_width as f64 * height as f64 / current_height as f64).round() as u32).max(1);
        self.resize(width, height)
    }

    /// A thumbnail: like [`Image::resize`], but never enlarges.
    pub fn thumbnail(mut self, width: u32, height: u32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        self.inner = self.inner.thumbnail(width, height);
        self
    }

    /// Crop a rectangle. The rectangle is clamped to the image, so
    /// cropping past an edge crops to the edge instead of failing.
    pub fn crop(mut self, x: u32, y: u32, width: u32, height: u32) -> Self {
        let (image_width, image_height) = self.dimensions();
        let x = x.min(image_width.saturating_sub(1));
        let y = y.min(image_height.saturating_sub(1));
        let width = width.min(image_width - x).max(1);
        let height = height.min(image_height - y).max(1);
        self.inner = self.inner.crop_imm(x, y, width, height);
        self
    }

    /// Crop a `width` x `height` window centred on a focal point, so
    /// the subject stays in frame. `focal_x` and `focal_y` run 0.0
    /// (left/top edge) to 1.0 (right/bottom edge) and are clamped; the
    /// window itself is clamped to the image. The image is scaled up
    /// first when it is smaller than the window, like [`Image::cover`].
    pub fn focal_crop(mut self, width: u32, height: u32, focal_x: f32, focal_y: f32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let (current_width, current_height) = self.dimensions();
        let scale =
            (width as f32 / current_width as f32).max(height as f32 / current_height as f32);
        let scaled_width = ((current_width as f32 * scale).ceil() as u32).max(width);
        let scaled_height = ((current_height as f32 * scale).ceil() as u32).max(height);
        let resized = self
            .inner
            .resize(scaled_width, scaled_height, FilterType::Lanczos3);
        let focal_x = focal_x.clamp(0.0, 1.0);
        let focal_y = focal_y.clamp(0.0, 1.0);
        let x = ((focal_x * scaled_width as f32 - width as f32 / 2.0).round() as i64)
            .clamp(0, (scaled_width - width) as i64);
        let y = ((focal_y * scaled_height as f32 - height as f32 / 2.0).round() as i64)
            .clamp(0, (scaled_height - height) as i64);
        self.inner = resized.crop_imm(x as u32, y as u32, width, height);
        self
    }

    /// Resize to fit inside `width` × `height`, then pad with `rgb` to
    /// exactly that size (the "fill" fit: no cropping, no stretching).
    /// The image is centred on the padding.
    pub fn pad(self, width: u32, height: u32, rgb: [u8; 3]) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let fitted = self.resize(width, height);
        let (fitted_width, fitted_height) = fitted.dimensions();
        let mut canvas =
            image::RgbaImage::from_pixel(width, height, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
        let x = (width.saturating_sub(fitted_width) / 2) as i64;
        let y = (height.saturating_sub(fitted_height) / 2) as i64;
        image::imageops::overlay(&mut canvas, &fitted.inner.to_rgba8(), x, y);
        Self {
            inner: DynamicImage::ImageRgba8(canvas),
        }
    }

    /// Add a border of `size` pixels of `rgb` on every side. When the
    /// bordered image would pass the default [`Limits`], the border
    /// shrinks until it fits; an image already over the limits is
    /// returned unchanged rather than grown further.
    pub fn border(self, size: u32, rgb: [u8; 3]) -> Self {
        let (width, height) = self.dimensions();
        let limits = Limits::default();
        if limits.check_dimensions(width, height).is_err() {
            return self;
        }
        let mut size = size;
        while limits
            .check_dimensions(
                width.saturating_add(size.saturating_mul(2)),
                height.saturating_add(size.saturating_mul(2)),
            )
            .is_err()
        {
            if size == 0 {
                return self;
            }
            size /= 2;
        }
        let new_width = width + size * 2;
        let new_height = height + size * 2;
        let mut canvas = image::RgbaImage::from_pixel(
            new_width,
            new_height,
            image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
        );
        image::imageops::overlay(
            &mut canvas,
            &self.inner.to_rgba8(),
            size as i64,
            size as i64,
        );
        Self {
            inner: DynamicImage::ImageRgba8(canvas),
        }
    }

    /// Pixelate: shrink the image into `block` x `block` squares and
    /// blow it back up with nearest-neighbour sampling, so each block
    /// becomes one flat colour. `block` is at least 1.
    pub fn pixelate(mut self, block: u32) -> Self {
        let block = block.max(1);
        let (width, height) = self.dimensions();
        let small_width = (width / block).max(1);
        let small_height = (height / block).max(1);
        let small =
            image::imageops::resize(&self.inner, small_width, small_height, FilterType::Nearest);
        let back = image::imageops::resize(&small, width, height, FilterType::Nearest);
        self.inner = DynamicImage::ImageRgba8(back);
        self
    }

    /// Sepia tone: warm the colours with the standard sepia matrix.
    pub fn sepia(mut self) -> Self {
        let mut rgba = self.inner.to_rgba8();
        for pixel in rgba.pixels_mut() {
            let (red, green, blue) = (pixel[0] as f32, pixel[1] as f32, pixel[2] as f32);
            pixel[0] = (0.393 * red + 0.769 * green + 0.189 * blue).clamp(0.0, 255.0) as u8;
            pixel[1] = (0.349 * red + 0.686 * green + 0.168 * blue).clamp(0.0, 255.0) as u8;
            pixel[2] = (0.272 * red + 0.534 * green + 0.131 * blue).clamp(0.0, 255.0) as u8;
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Rotate 90° clockwise.
    pub fn rotate90(mut self) -> Self {
        self.inner = self.inner.rotate90();
        self
    }

    /// Rotate 180°.
    pub fn rotate180(mut self) -> Self {
        self.inner = self.inner.rotate180();
        self
    }

    /// Rotate 90° counter-clockwise.
    pub fn rotate270(mut self) -> Self {
        self.inner = self.inner.rotate270();
        self
    }

    /// Mirror left–right.
    pub fn flip_horizontal(mut self) -> Self {
        self.inner = self.inner.fliph();
        self
    }

    /// Mirror top–bottom.
    pub fn flip_vertical(mut self) -> Self {
        self.inner = self.inner.flipv();
        self
    }

    /// Convert to grayscale.
    pub fn grayscale(mut self) -> Self {
        self.inner = self.inner.grayscale();
        self
    }

    /// Invert every colour.
    pub fn invert(mut self) -> Self {
        self.inner.invert();
        self
    }

    /// Gaussian blur; `sigma` is the blur radius in pixels, clamped to
    /// 0–100.
    pub fn blur(mut self, sigma: f32) -> Self {
        self.inner = self.inner.blur(clamp_sigma(sigma));
        self
    }

    /// Sharpen; larger `sigma` sharpens more coarsely, `threshold`
    /// (0–255) leaves near-flat areas alone. `sigma` is clamped to
    /// 0–100.
    pub fn sharpen(mut self, sigma: f32, threshold: i32) -> Self {
        self.inner = self.inner.unsharpen(clamp_sigma(sigma), threshold);
        self
    }

    /// Brighten (`value` > 0) or darken (`value` < 0); −255 to 255.
    pub fn brightness(mut self, value: i32) -> Self {
        self.inner = self.inner.brighten(value);
        self
    }

    /// Adjust contrast; `0.0` is no change, negative lowers it.
    /// Non-finite values are ignored and the range is clamped to
    /// −100–100.
    pub fn contrast(mut self, value: f32) -> Self {
        if !value.is_finite() {
            return self;
        }
        self.inner = self.inner.adjust_contrast(value.clamp(-100.0, 100.0));
        self
    }

    /// Overlay another image at `position`, at `opacity` (0.0 transparent
    /// to 1.0 opaque), 10px from the edges. A watermark larger than the
    /// image is scaled down to fit first.
    pub fn watermark(self, mark: &Image, position: Position, opacity: f32) -> Self {
        self.watermark_with_padding(mark, position, opacity, 10)
    }

    /// Overlay another image at `position`, at `opacity` (0.0 transparent
    /// to 1.0 opaque), `padding` px from the edges. A watermark larger
    /// than the image is scaled down to fit first.
    pub fn watermark_with_padding(
        self,
        mark: &Image,
        position: Position,
        opacity: f32,
        padding: u32,
    ) -> Self {
        let (width, height) = self.dimensions();
        let (mark_width, mark_height) = self.mark_size(mark);
        let padding = padding as i64;
        let (x, y) = match position {
            Position::TopLeft => (padding, padding),
            Position::TopRight => ((width as i64 - mark_width as i64 - padding).max(0), padding),
            Position::BottomLeft => (
                padding,
                (height as i64 - mark_height as i64 - padding).max(0),
            ),
            Position::BottomRight => (
                (width as i64 - mark_width as i64 - padding).max(0),
                (height as i64 - mark_height as i64 - padding).max(0),
            ),
            Position::Center => (
                (width as i64 - mark_width as i64).max(0) / 2,
                (height as i64 - mark_height as i64).max(0) / 2,
            ),
        };
        self.overlay_mark(mark, x, y, opacity)
    }

    /// Overlay another image at exact pixel coordinates `x`, `y` (the
    /// top-left corner of the mark), at `opacity` (0.0 transparent to
    /// 1.0 opaque). Coordinates outside the image are clipped, never a
    /// panic. A watermark larger than the image is scaled down to fit
    /// first.
    pub fn watermark_at(self, mark: &Image, x: i64, y: i64, opacity: f32) -> Self {
        self.overlay_mark(mark, x, y, opacity)
    }

    /// The mark's size after the fit-to-image shrink, for positioning.
    fn mark_size(&self, mark: &Image) -> (u32, u32) {
        let (width, height) = self.dimensions();
        let (mark_width, mark_height) = mark.dimensions();
        if mark_width > width || mark_height > height {
            let shrunk = mark.inner.clone().thumbnail(width, height);
            shrunk.dimensions()
        } else {
            (mark_width, mark_height)
        }
    }

    /// Scale the mark down when it is larger than the image, apply the
    /// opacity to its alpha channel, and overlay it at `x`, `y`.
    fn overlay_mark(mut self, mark: &Image, x: i64, y: i64, opacity: f32) -> Self {
        let (width, height) = self.dimensions();
        let mut overlay = mark.inner.clone();
        let (mark_width, mark_height) = overlay.dimensions();
        if mark_width > width || mark_height > height {
            overlay = overlay.thumbnail(width, height);
        }
        let mut rgba = overlay.to_rgba8();
        let opacity = if opacity.is_nan() {
            0.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        for pixel in rgba.pixels_mut() {
            pixel[3] = (pixel[3] as f32 * opacity) as u8;
        }
        let mut base = self.inner.to_rgba8();
        image::imageops::overlay(&mut base, &rgba, x, y);
        self.inner = DynamicImage::ImageRgba8(base);
        self
    }

    /// Encode to bytes in `format`. JPEG uses the format's quality;
    /// WebP encodes losslessly (the `image` crate's WebP encoder has
    /// no quality setting). ICO fails when the image is larger than
    /// 256x256.
    pub fn encode(&self, format: crate::Format) -> ImageResult<Vec<u8>> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        match format {
            crate::Format::Jpeg { quality } => {
                let rgb = self.inner.to_rgb8();
                let mut encoder = JpegEncoder::new_with_quality(&mut buffer, quality);
                encoder.encode(&rgb, rgb.width(), rgb.height(), ExtendedColorType::Rgb8)?;
            }
            crate::Format::Ico => {
                // The ICO decoder only accepts an embedded RGBA PNG, so
                // encode from RGBA8 even when the image has no alpha.
                let rgba = self.inner.to_rgba8();
                DynamicImage::ImageRgba8(rgba).write_to(&mut buffer, image::ImageFormat::Ico)?;
            }
            other => {
                self.inner.write_to(&mut buffer, other.to_image_format())?;
            }
        }
        Ok(buffer.into_inner())
    }

    /// Write to a file, inferring the format from its extension
    /// (JPEG: quality 90). The format comes from the extension, not
    /// from the image's original format, so saving a PNG as `.jpg`
    /// re-encodes it as JPEG.
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> ImageResult<()> {
        let path = path.as_ref();
        let format = crate::Format::from_path(path).ok_or_else(|| {
            image::ImageError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("unknown image extension for {}", path.display()),
            ))
        })?;
        let bytes = self.encode(format)?;
        std::fs::write(path, bytes).map_err(image::ImageError::IoError)?;
        Ok(())
    }
}

/// A blur/sharpen sigma in 0..=100: NaN becomes 0, infinities become
/// the near end.
fn clamp_sigma(sigma: f32) -> f32 {
    if sigma.is_nan() {
        0.0
    } else {
        sigma.clamp(0.0, 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orientation::exif_app1;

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
    fn crop_clamps_to_the_image() {
        let image = red_square().crop(90, 90, 100, 100);
        assert_eq!(image.dimensions(), (10, 10));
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
        let image = red_square().watermark(&mark, Position::BottomRight, 1.0);
        // The 20px mark sits 10px from the corner, so (75, 75) is inside it.
        let pixel = image.pixel(75, 75);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [0, 0, 255]);
    }

    #[test]
    fn png_round_trips() {
        let bytes = red_square().encode(crate::Format::Png).unwrap();
        let decoded = Image::read(bytes).unwrap();
        assert_eq!(decoded.dimensions(), (100, 100));
        assert_eq!(decoded.pixel(0, 0)[0], 255);
    }

    #[test]
    fn jpeg_round_trips_within_tolerance() {
        let bytes = red_square()
            .encode(crate::Format::Jpeg { quality: 95 })
            .unwrap();
        let decoded = Image::read(bytes).unwrap();
        assert_eq!(decoded.dimensions(), (100, 100));
        // JPEG is lossy; red must survive, roughly.
        assert!(decoded.pixel(50, 50)[0] > 200);
    }

    #[test]
    fn reading_garbage_fails() {
        assert!(Image::read(b"this is not an image").is_err());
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
        // resize() fits inside the clamped box keeping the aspect, so a
        // 2000x2 image scaled 100x lands at (16000, 16), inside the cap.
        let image = Image::solid(2000, 2, [1, 2, 3]).scale(100.0);
        assert_eq!(image.dimensions(), (16_000, 16));
        let image = Image::solid(100, 100, [1, 2, 3]).scale(f32::NAN);
        assert_eq!(image.dimensions(), (1, 1));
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
        let error = Image::read(&bomb).unwrap_err();
        assert!(matches!(error, image::ImageError::Limits(_)), "{error:?}");
        // With limits that allow it, the header check passes and the
        // failure moves to the truncated pixel data instead.
        let wide = Limits {
            max_width: 20_000,
            max_height: 20_000,
            max_pixels: 200_000_000,
        };
        let error = Image::read_with_limits(&bomb, wide).unwrap_err();
        assert!(!matches!(error, image::ImageError::Limits(_)), "{error:?}");
    }

    #[test]
    fn custom_limits_gate_small_images_too() {
        let bytes = red_square().encode(crate::Format::Png).unwrap();
        let tight = Limits {
            max_width: 50,
            max_height: 50,
            max_pixels: 2_500,
        };
        assert!(Image::read_with_limits(&bytes, tight).is_err());
        assert!(Image::read_with_limits(&bytes, Limits::default()).is_ok());
        assert!(Image::read_unlimited(&bytes).is_ok());
    }

    #[test]
    fn dimensions_of_reads_only_the_header() {
        let bytes = red_square().encode(crate::Format::Png).unwrap();
        assert_eq!(Image::dimensions_of(&bytes).unwrap(), (100, 100));
        assert_eq!(Image::format_of(&bytes), Some(crate::Format::Png));
        assert!(Image::dimensions_of(b"garbage").is_err());
        assert_eq!(Image::format_of(b"garbage"), None);
    }

    #[test]
    fn try_pixel_is_checked() {
        let image = red_square();
        assert!(image.try_pixel(99, 99).is_some());
        assert_eq!(image.try_pixel(100, 0), None);
        assert_eq!(image.try_pixel(0, 100), None);
    }

    #[test]
    fn apply_orientation_matches_the_exif_table() {
        // Rows of the source: [1, 2, 3] / [4, 5, 6].
        assert_eq!(
            red_rows(&numbered().apply_orientation(1)),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(2)),
            vec![vec![3, 2, 1], vec![6, 5, 4]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(3)),
            vec![vec![6, 5, 4], vec![3, 2, 1]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(4)),
            vec![vec![4, 5, 6], vec![1, 2, 3]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(5)),
            vec![vec![1, 4], vec![2, 5], vec![3, 6]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(6)),
            vec![vec![4, 1], vec![5, 2], vec![6, 3]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(7)),
            vec![vec![6, 3], vec![5, 2], vec![4, 1]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(8)),
            vec![vec![3, 6], vec![2, 5], vec![1, 4]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(0)),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
        assert_eq!(
            red_rows(&numbered().apply_orientation(9)),
            vec![vec![1, 2, 3], vec![4, 5, 6]]
        );
    }

    #[test]
    fn read_oriented_applies_exif() {
        // A real JPEG (100x50) with an EXIF orientation 6 tag spliced
        // in right after the SOI marker.
        let mut jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(crate::Format::Jpeg { quality: 90 })
            .unwrap();
        assert_eq!(Image::exif_orientation(&jpeg), None);
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&exif_app1(6, true));
        with_exif.extend_from_slice(&jpeg[2..]);
        assert_eq!(Image::exif_orientation(&with_exif), Some(6));
        assert_eq!(Image::read(&with_exif).unwrap().dimensions(), (100, 50));
        assert_eq!(
            Image::read_oriented(&with_exif).unwrap().dimensions(),
            (50, 100)
        );
        // Without EXIF, read_oriented is a plain read.
        jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(crate::Format::Jpeg { quality: 90 })
            .unwrap();
        assert_eq!(Image::read_oriented(&jpeg).unwrap().dimensions(), (100, 50));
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
        let image = Image::solid(100, 100, [255, 0, 0]).border(10, [0, 0, 255]);
        assert_eq!(image.dimensions(), (120, 120));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(60, 60)[0], 255);
        // A border that would blow the limits shrinks instead of failing:
        // 10000 -> 5000 -> 2500 -> 1250 -> 625 -> 312 (too wide) -> 156.
        let image = Image::solid(16_000, 100, [1, 2, 3]).border(10_000, [0, 0, 0]);
        assert_eq!(image.dimensions(), (16_312, 412));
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
    fn dpr_scales_like_scale() {
        let image = Image::solid(100, 50, [1, 2, 3]).dpr(2.0);
        assert_eq!(image.dimensions(), (200, 100));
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
        let image = red_square().watermark(&mark, Position::Center, 0.0);
        assert_eq!(image.pixel(50, 50)[0], 255);
    }

    #[test]
    fn tiff_and_ico_round_trip() {
        let bytes = Image::solid(40, 30, [9, 8, 7])
            .encode(crate::Format::Tiff)
            .unwrap();
        let decoded = Image::read(bytes).unwrap();
        assert_eq!(decoded.dimensions(), (40, 30));
        assert_eq!(decoded.pixel(0, 0)[0], 9);
        let bytes = Image::solid(32, 32, [9, 8, 7])
            .encode(crate::Format::Ico)
            .unwrap();
        assert_eq!(Image::read(bytes).unwrap().dimensions(), (32, 32));
        // ICO cannot hold images over 256x256.
        assert!(Image::solid(300, 300, [1, 2, 3])
            .encode(crate::Format::Ico)
            .is_err());
    }

    #[test]
    fn contrast_ignores_non_finite_values() {
        let image = red_square().contrast(f32::NAN);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(0, 0)[0], 255);
        let image = red_square().contrast(f32::INFINITY);
        assert_eq!(image.pixel(0, 0)[0], 255);
    }
}
