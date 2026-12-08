//! Image manipulation with a Spatie-style fluent API.
//!
//! [`Image::load`] reads an image, the chainable methods transform it,
//! and [`Image::save`] writes it back. This is the Spatie Image
//! package's shape (`spatie/image` v3), built on the `image` crate:
//! `width` and `height` constrain one side, `fit` takes a [`Fit`]
//! mode, `crop` takes a [`CropPosition`], `manual_crop` takes exact
//! coordinates, `watermark` takes an [`AlignPosition`] and options,
//! and `format` plus `quality` control the output. It is the thin
//! sibling of `rupirate-image` (Intervention-style): no framework
//! dependency, no service provider, no config file, no database.
//! Unlike the first version of this crate, loads go through
//! [`Limits`] first, so a decompression bomb fails from its header
//! before any decoder allocates a pixel buffer.
//!
//! ```rust
//! use rupirate_spatie_image::Image;
//!
//! let image = Image::solid(200, 100, [200, 30, 30])
//!     .width_to(100)
//!     .grayscale()
//!     .blur(1.5);
//! assert_eq!(image.dimensions(), (100, 50));
//! ```

mod limits;
mod orientation;

use image::GenericImageView;
use std::path::Path;
use thiserror::Error;

pub use limits::{Limits, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXELS};

/// Errors that can occur while manipulating an image.
#[derive(Debug, Error)]
pub enum ImageError {
    /// The image could not be read.
    #[error("could not read image {path}: {source}")]
    Unreadable {
        /// The image path.
        path: String,
        /// The underlying error.
        #[source]
        source: image::ImageError,
    },
    /// The image could not be written.
    #[error("could not write image {path}: {source}")]
    Unwritable {
        /// The image path.
        path: String,
        /// The underlying error.
        #[source]
        source: image::ImageError,
    },
    /// The output format could not be determined from the extension.
    #[error("unsupported output format for {0} (expected .png, .jpg, .jpeg, .gif, .webp, .bmp, .tiff, .tif or .ico)")]
    UnsupportedFormat(String),
    /// An image operation received an invalid argument.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// The image is over the [`Limits`] (a decompression bomb or an
    /// oversized file).
    #[error("image {width}x{height} exceeds the size limits")]
    TooLarge {
        /// The image width in pixels.
        width: u32,
        /// The image height in pixels.
        height: u32,
    },
}

/// The output format of an image, for [`Image::format`] and
/// [`Image::encode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// PNG, lossless.
    Png,
    /// JPEG, lossy. `quality` runs 1-100.
    Jpeg {
        /// JPEG quality, 1-100.
        quality: u8,
    },
    /// GIF, first frame only.
    Gif,
    /// WebP. The `image` crate encodes WebP losslessly; there is no
    /// quality setting.
    Webp,
    /// BMP, uncompressed.
    Bmp,
    /// TIFF.
    Tiff,
    /// ICO. Images over 256x256 cannot be encoded as ICO.
    Ico,
}

impl Format {
    /// The format for a name such as `"png"` or `"jpg"`, or `None`
    /// when the name is not a format this crate encodes. `"avif"` is
    /// not supported: it needs the `avif` feature of the `image`
    /// crate, a heavy dependency this crate does not enable.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg { quality: 85 }),
            "gif" => Some(Self::Gif),
            "webp" => Some(Self::Webp),
            "bmp" => Some(Self::Bmp),
            "tiff" | "tif" => Some(Self::Tiff),
            "ico" => Some(Self::Ico),
            _ => None,
        }
    }

    /// The format for a file path, from its extension, or `None` when
    /// the extension is missing or unknown.
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        path.as_ref()
            .extension()
            .and_then(|e| e.to_str())
            .and_then(Self::from_name)
    }

    /// The file extension for this format, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg { .. } => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Ico => "ico",
        }
    }

    /// The MIME type for this format.
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg { .. } => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Bmp => "image/bmp",
            Self::Tiff => "image/tiff",
            Self::Ico => "image/x-icon",
        }
    }

    /// Detect the format of image bytes from their content (magic
    /// bytes), not from any file name, so a PNG renamed to `.jpg`
    /// still detects as PNG. Returns `None` for bytes this crate
    /// cannot identify.
    pub fn detect(bytes: impl AsRef<[u8]>) -> Option<Self> {
        let bytes = bytes.as_ref();
        if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Self::Jpeg { quality: 85 })
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Self::Webp)
        } else if bytes.starts_with(b"BM") {
            Some(Self::Bmp)
        } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
            Some(Self::Tiff)
        } else if bytes.starts_with(&[0, 0, 1, 0]) {
            Some(Self::Ico)
        } else {
            None
        }
    }

    pub(crate) fn to_image_format(self) -> image::ImageFormat {
        match self {
            Self::Png => image::ImageFormat::Png,
            Self::Jpeg { .. } => image::ImageFormat::Jpeg,
            Self::Gif => image::ImageFormat::Gif,
            Self::Webp => image::ImageFormat::WebP,
            Self::Bmp => image::ImageFormat::Bmp,
            Self::Tiff => image::ImageFormat::Tiff,
            Self::Ico => image::ImageFormat::Ico,
        }
    }
}

/// How [`Image::fit_mode`] fits an image into a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Scale to fit inside the box, keeping the aspect ratio.
    Contain,
    /// Like [`Fit::Contain`], but never enlarges a smaller image.
    Max,
    /// Scale to fit inside the box, then fill the rest with the
    /// background colour ([`Image::background`], white by default).
    /// The result is exactly the box size.
    Fill,
    /// Stretch to exactly the box size, changing the aspect ratio.
    Stretch,
    /// Scale to fill the box, then crop the excess from the centre.
    /// The result is exactly the box size.
    Crop,
    /// Like [`Fit::Fill`], but enlarges a smaller image too.
    FillMax,
}

/// Where [`Image::crop_position`] takes its window from, and where a
/// watermark sits by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropPosition {
    /// Top left corner.
    TopLeft,
    /// Top edge, centred.
    Top,
    /// Top right corner.
    TopRight,
    /// Left edge, centred vertically.
    Left,
    /// Centred.
    Center,
    /// Right edge, centred vertically.
    Right,
    /// Bottom left corner.
    BottomLeft,
    /// Bottom edge, centred.
    Bottom,
    /// Bottom right corner.
    BottomRight,
}

/// Where a watermark sits on the image. Same nine positions as
/// [`CropPosition`], plus the centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignPosition {
    /// Top left corner.
    TopLeft,
    /// Top edge, centred.
    Top,
    /// Top right corner.
    TopRight,
    /// Left edge, centred vertically.
    Left,
    /// Centred.
    Center,
    /// Right edge, centred vertically.
    Right,
    /// Bottom left corner.
    BottomLeft,
    /// Bottom edge, centred.
    Bottom,
    /// Bottom right corner.
    BottomRight,
}

/// How [`Image::border_with_type`] applies a border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderType {
    /// The border is drawn on top of the image edges. The canvas
    /// size does not change.
    Overlay,
    /// The image is shrunk to fit inside the border. The canvas size
    /// does not change.
    Shrink,
    /// The border is added outside the image. The canvas grows by
    /// twice the border size on each side.
    Expand,
}

/// Options for [`Image::watermark_with_options`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WatermarkOptions {
    /// Where the watermark sits. Default [`AlignPosition::BottomRight`].
    pub position: AlignPosition,
    /// Distance from the horizontal edges, in pixels. Default 10.
    pub padding_x: u32,
    /// Distance from the vertical edges, in pixels. Default 10.
    pub padding_y: u32,
    /// Opacity, 0.0 (transparent) to 1.0 (opaque). Default 1.0.
    pub opacity: f32,
    /// Resize the watermark to this width, keeping its aspect ratio
    /// when `height` is `None`. `None` keeps its own width.
    pub width: Option<u32>,
    /// Resize the watermark to this height, keeping its aspect ratio
    /// when `width` is `None`. `None` keeps its own height.
    pub height: Option<u32>,
}

impl Default for WatermarkOptions {
    fn default() -> Self {
        Self {
            position: AlignPosition::BottomRight,
            padding_x: 10,
            padding_y: 10,
            opacity: 1.0,
            width: None,
            height: None,
        }
    }
}

impl WatermarkOptions {
    /// Start from the defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the position.
    pub fn position(mut self, position: AlignPosition) -> Self {
        self.position = position;
        self
    }

    /// Set the same padding on both axes, in pixels.
    pub fn padding(mut self, padding: u32) -> Self {
        self.padding_x = padding;
        self.padding_y = padding;
        self
    }

    /// Set the horizontal and vertical padding separately, in pixels.
    pub fn padding_xy(mut self, padding_x: u32, padding_y: u32) -> Self {
        self.padding_x = padding_x;
        self.padding_y = padding_y;
        self
    }

    /// Set the opacity, 0.0 (transparent) to 1.0 (opaque). Values
    /// outside the range are clamped; NaN becomes 0.0.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_nan() {
            0.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        self
    }

    /// Resize the watermark to `width` x `height`, keeping its aspect
    /// ratio inside that box.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self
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

/// An image being manipulated, with a fluent API.
#[derive(Debug, Clone)]
pub struct Image {
    image: image::DynamicImage,
    quality: u8,
    format: Option<Format>,
    background: [u8; 3],
}

impl Image {
    fn new_with(image: image::DynamicImage) -> Self {
        Self {
            image,
            quality: 85,
            format: None,
            background: [255, 255, 255],
        }
    }

    /// Load an image from a file (format detected from its contents).
    /// Images over the default [`Limits`] are rejected before any
    /// decoder allocates a pixel buffer.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        Self::load_with_limits(path, Limits::default())
    }

    /// Load an image from a file with explicit [`Limits`]. The header
    /// is read first and checked against the limits, so an over-limit
    /// file fails before any pixel buffer is allocated, and the file
    /// is never read fully into memory first.
    pub fn load_with_limits(path: impl AsRef<Path>, limits: Limits) -> Result<Self, ImageError> {
        let path = path.as_ref();
        if let Ok(reader) = image::ImageReader::open(path) {
            if let Ok(reader) = reader.with_guessed_format() {
                if let Ok((width, height)) = reader.into_dimensions() {
                    if limits.check_dimensions(width, height).is_err() {
                        return Err(ImageError::TooLarge { width, height });
                    }
                }
            }
        }
        let mut reader = image::ImageReader::open(path)
            .map_err(|e| ImageError::Unreadable {
                path: path.display().to_string(),
                source: image::ImageError::IoError(e),
            })?
            .with_guessed_format()
            .map_err(|e| ImageError::Unreadable {
                path: path.display().to_string(),
                source: image::ImageError::IoError(e),
            })?;
        reader.limits(limits.to_image_limits());
        let image = reader.decode().map_err(|e| ImageError::Unreadable {
            path: path.display().to_string(),
            source: e,
        })?;
        Ok(Self::new_with(image))
    }

    /// Load an image from a file with the dimension and pixel caps
    /// removed. Use only for trusted input: a hostile file can force
    /// an allocation as large as its header claims, up to the `image`
    /// crate's own 512 MiB allocation cap, which still applies.
    pub fn load_unlimited(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        let path = path.as_ref();
        let image = image::open(path).map_err(|e| ImageError::Unreadable {
            path: path.display().to_string(),
            source: e,
        })?;
        Ok(Self::new_with(image))
    }

    /// Load an image from a file and rotate/flip it according to its
    /// EXIF orientation tag, so a phone photo displays the way up.
    /// The same [`Limits`] as [`Image::load`] apply. Images without
    /// an orientation tag come back unchanged. Only the first megabyte
    /// of the file is read to find the EXIF tag; the pixels are
    /// decoded through [`Image::load`].
    pub fn load_oriented(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        let path = path.as_ref();
        let image = Self::load(path)?;
        let orientation = std::fs::File::open(path)
            .and_then(|file| {
                use std::io::Read as _;
                let mut prefix = Vec::new();
                file.take(1_048_576).read_to_end(&mut prefix)?;
                Ok(prefix)
            })
            .ok()
            .and_then(|prefix| Self::exif_orientation(&prefix))
            .unwrap_or(1);
        Ok(image.apply_orientation(orientation))
    }

    /// Load an image from bytes in memory. Images over the default
    /// [`Limits`] are rejected from their header, before any decoder
    /// allocates a pixel buffer.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ImageError> {
        Self::from_bytes_with_limits(bytes, Limits::default())
    }

    /// Load an image from bytes with explicit [`Limits`].
    pub fn from_bytes_with_limits(bytes: &[u8], limits: Limits) -> Result<Self, ImageError> {
        if let Ok((width, height)) = Self::dimensions_of(bytes) {
            if limits.check_dimensions(width, height).is_err() {
                return Err(ImageError::TooLarge { width, height });
            }
        }
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| ImageError::Unreadable {
                path: "<bytes>".to_string(),
                source: image::ImageError::IoError(e),
            })?;
        reader.limits(limits.to_image_limits());
        let image = reader.decode().map_err(|e| ImageError::Unreadable {
            path: "<bytes>".to_string(),
            source: e,
        })?;
        Ok(Self::new_with(image))
    }

    /// Load an image from bytes with the dimension and pixel caps
    /// removed. Use only for trusted input.
    pub fn from_bytes_unlimited(bytes: &[u8]) -> Result<Self, ImageError> {
        let image = image::load_from_memory(bytes).map_err(|e| ImageError::Unreadable {
            path: "<bytes>".to_string(),
            source: e,
        })?;
        Ok(Self::new_with(image))
    }

    /// Load an image from bytes and rotate/flip it according to its
    /// EXIF orientation tag. The same [`Limits`] as
    /// [`Image::from_bytes`] apply. Images without an orientation tag
    /// come back unchanged.
    pub fn from_bytes_oriented(bytes: &[u8]) -> Result<Self, ImageError> {
        let image = Self::from_bytes(bytes)?;
        Ok(image.apply_orientation(Self::exif_orientation(bytes).unwrap_or(1)))
    }

    /// The EXIF orientation tag (1-8) of JPEG or TIFF bytes, or `None`
    /// when the bytes carry no orientation. Other formats always
    /// return `None`.
    pub fn exif_orientation(bytes: impl AsRef<[u8]>) -> Option<u8> {
        orientation::orientation_from_bytes(bytes.as_ref())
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
    pub fn dimensions_of(bytes: impl AsRef<[u8]>) -> Result<(u32, u32), ImageError> {
        image::ImageReader::new(std::io::Cursor::new(bytes.as_ref()))
            .with_guessed_format()
            .map_err(|e| ImageError::Unreadable {
                path: "<bytes>".to_string(),
                source: image::ImageError::IoError(e),
            })?
            .into_dimensions()
            .map_err(|e| ImageError::Unreadable {
                path: "<bytes>".to_string(),
                source: e,
            })
    }

    /// Rotate/flip the image the way an EXIF orientation tag says it
    /// should be displayed: 1 is a no-op, 2 mirrors horizontally, 3
    /// rotates 180, 4 mirrors vertically, 5 transposes, 6 rotates 90
    /// clockwise, 7 flips transversely, 8 rotates 90 counter-clockwise.
    /// Any other value is a no-op.
    pub fn apply_orientation(mut self, orientation: u8) -> Self {
        self.image = match orientation {
            2 => self.image.fliph(),
            3 => self.image.rotate180(),
            4 => self.image.flipv(),
            5 => self.image.fliph().rotate270(),
            6 => self.image.rotate90(),
            7 => self.image.flipv().rotate270(),
            8 => self.image.rotate270(),
            _ => return self,
        };
        self
    }

    /// Wrap a [`DynamicImage`][image::DynamicImage] from the `image`
    /// crate. This bypasses the [`Limits`]: the caller already holds
    /// the decoded pixels.
    pub fn from_dynamic(image: image::DynamicImage) -> Self {
        Self::new_with(image)
    }

    /// A blank black image. Dimensions over the default [`Limits`]
    /// are clamped down, keeping the aspect ratio.
    pub fn new(width: u32, height: u32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        Self::new_with(image::DynamicImage::new_rgb8(width, height))
    }

    /// A solid-colour image. Dimensions over the default [`Limits`]
    /// are clamped down, keeping the aspect ratio.
    pub fn solid(width: u32, height: u32, rgb: [u8; 3]) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let mut buffer = image::RgbImage::new(width, height);
        for pixel in buffer.pixels_mut() {
            *pixel = image::Rgb(rgb);
        }
        Self::new_with(image::DynamicImage::ImageRgb8(buffer))
    }

    /// The image's width in pixels.
    pub fn width(&self) -> u32 {
        self.image.width()
    }

    /// The image's height in pixels.
    pub fn height(&self) -> u32 {
        self.image.height()
    }

    /// `(width, height)`.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.image.width(), self.image.height())
    }

    /// The colour of one pixel. Panics when `x` or `y` is outside the
    /// image; use [`Image::try_pixel`] for a checked read.
    pub fn pixel(&self, x: u32, y: u32) -> image::Rgba<u8> {
        self.image.get_pixel(x, y)
    }

    /// The colour of one pixel, or `None` when `x` or `y` is outside
    /// the image.
    pub fn try_pixel(&self, x: u32, y: u32) -> Option<image::Rgba<u8>> {
        if x < self.width() && y < self.height() {
            Some(self.image.get_pixel(x, y))
        } else {
            None
        }
    }

    /// The raw RGBA8 bytes, row-major.
    pub fn rgba8_bytes(&self) -> Vec<u8> {
        self.image.to_rgba8().into_raw()
    }

    /// JPEG quality used when saving as `.jpg` (1-100, default 85).
    /// Also sets the quality of a [`Format::Jpeg`] chosen with
    /// [`Image::format`].
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = quality.clamp(1, 100);
        if let Some(Format::Jpeg { quality: q }) = self.format.as_mut() {
            *q = self.quality;
        }
        self
    }

    /// The output format used by [`Image::to_bytes`] and by
    /// [`Image::save`] when the output path has no usable extension.
    /// When the save path does have an extension, the extension wins.
    pub fn format(mut self, format: Format) -> Self {
        let format = match format {
            Format::Jpeg { .. } => Format::Jpeg {
                quality: self.quality,
            },
            other => other,
        };
        self.format = Some(format);
        self
    }

    /// The background colour used to fill the remaining space by
    /// [`Fit::Fill`] and [`Fit::FillMax`]. White by default.
    pub fn background(mut self, rgb: [u8; 3]) -> Self {
        self.background = rgb;
        self
    }
}

impl Image {
    /// Resize to exactly `width` x `height` (may change the aspect
    /// ratio). This is the [`Fit::Stretch`] behaviour; use
    /// [`Image::fit_mode`] for the other fits. A target over the
    /// default [`Limits`] is clamped down.
    pub fn resize(mut self, width: u32, height: u32) -> Self {
        if self.image.width() == 0 || self.image.height() == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        self.image = self
            .image
            .resize_exact(width, height, image::imageops::FilterType::Lanczos3);
        self
    }

    /// Resize to `width`, keeping the aspect ratio. This is upstream
    /// Spatie's `width()`: the image is contained within the width.
    pub fn width_to(mut self, width: u32) -> Self {
        if self.image.width() == 0 {
            return self;
        }
        let height =
            (self.image.height() as f64 * width as f64 / self.image.width() as f64).round() as u32;
        let (width, height) = Limits::default().clamp_dimensions(width.max(1), height.max(1));
        self.image = self
            .image
            .resize_exact(width, height, image::imageops::FilterType::Lanczos3);
        self
    }

    /// Resize to `height`, keeping the aspect ratio. This is upstream
    /// Spatie's `height()`.
    pub fn height_to(mut self, height: u32) -> Self {
        if self.image.height() == 0 {
            return self;
        }
        let width =
            (self.image.width() as f64 * height as f64 / self.image.height() as f64).round() as u32;
        let (width, height) = Limits::default().clamp_dimensions(width.max(1), height.max(1));
        self.image = self
            .image
            .resize_exact(width, height, image::imageops::FilterType::Lanczos3);
        self
    }

    /// Resize to fit inside `width` x `height`, keeping the aspect
    /// ratio (never enlarges). This is [`Fit::Max`].
    pub fn fit(self, width: u32, height: u32) -> Self {
        self.fit_mode(Fit::Max, width, height)
    }

    /// Fit the image into `width` x `height` using a [`Fit`] mode.
    /// A target over the default [`Limits`] is clamped down.
    pub fn fit_mode(mut self, fit: Fit, width: u32, height: u32) -> Self {
        if self.image.width() == 0 || self.image.height() == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        match fit {
            Fit::Contain => {
                self.image =
                    self.image
                        .resize(width, height, image::imageops::FilterType::Lanczos3);
            }
            Fit::Max => {
                if self.image.width() > width || self.image.height() > height {
                    self.image = self.image.thumbnail(width, height);
                }
            }
            Fit::Fill => {
                self.pad_to(width, height, false);
            }
            Fit::FillMax => {
                self.pad_to(width, height, true);
            }
            Fit::Stretch => {
                self.image =
                    self.image
                        .resize_exact(width, height, image::imageops::FilterType::Lanczos3);
            }
            Fit::Crop => {
                self.cover_to(width, height);
            }
        }
        self
    }

    /// Resize to fit inside the box, then pad with the background
    /// colour to exactly that size, centred. When `allow_upscale` is
    /// false the image is never enlarged.
    fn pad_to(&mut self, width: u32, height: u32, allow_upscale: bool) {
        let fitted = if allow_upscale {
            self.image
                .resize(width, height, image::imageops::FilterType::Lanczos3)
        } else {
            self.image.thumbnail(width, height)
        };
        let (fitted_width, fitted_height) = (fitted.width(), fitted.height());
        let rgb = self.background;
        let mut canvas =
            image::RgbaImage::from_pixel(width, height, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
        let x = (width.saturating_sub(fitted_width) / 2) as i64;
        let y = (height.saturating_sub(fitted_height) / 2) as i64;
        image::imageops::overlay(&mut canvas, &fitted.to_rgba8(), x, y);
        self.image = image::DynamicImage::ImageRgba8(canvas);
    }

    /// Resize to fill the box, then crop the centre to exactly that
    /// size (the "cover" fit: no letterboxing, no stretching).
    fn cover_to(&mut self, width: u32, height: u32) {
        let (current_width, current_height) = (self.image.width(), self.image.height());
        if current_width == 0 || current_height == 0 {
            return;
        }
        let scale =
            (width as f32 / current_width as f32).max(height as f32 / current_height as f32);
        let scaled_width = ((current_width as f32 * scale).ceil() as u32).max(width);
        let scaled_height = ((current_height as f32 * scale).ceil() as u32).max(height);
        let resized = self.image.resize(
            scaled_width,
            scaled_height,
            image::imageops::FilterType::Lanczos3,
        );
        self.image = resized.crop_imm(
            (scaled_width - width) / 2,
            (scaled_height - height) / 2,
            width,
            height,
        );
    }

    /// Scale by a factor (`0.5` halves each side, `2.0` doubles
    /// them). A result over the default [`Limits`] is clamped down.
    /// A non-finite or non-positive factor leaves the image unchanged.
    pub fn scale(self, factor: f32) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return self;
        }
        let (width, height) = (self.image.width(), self.image.height());
        self.resize(
            ((width as f32 * factor).round() as u32).max(1),
            ((height as f32 * factor).round() as u32).max(1),
        )
    }

    /// Scale by a device pixel ratio: `dpr(2.0)` doubles each side
    /// for a retina display. The same as [`Image::scale`].
    pub fn dpr(self, factor: f32) -> Self {
        self.scale(factor)
    }

    /// Crop a `width` x `height` rectangle starting at (`x`, `y`).
    /// The rectangle must lie inside the image.
    pub fn crop(mut self, x: u32, y: u32, width: u32, height: u32) -> Result<Self, ImageError> {
        if x as u64 + width as u64 > self.image.width() as u64
            || y as u64 + height as u64 > self.image.height() as u64
        {
            return Err(ImageError::InvalidArgument(format!(
                "crop {width}x{height} at ({x},{y}) exceeds image {}x{}",
                self.image.width(),
                self.image.height()
            )));
        }
        self.image = self.image.crop_imm(x, y, width, height);
        Ok(self)
    }

    /// Crop a `width` x `height` rectangle starting at (`x`, `y`),
    /// in upstream Spatie's `manualCrop` argument order
    /// (`width`, `height`, `x`, `y`). The rectangle must lie inside
    /// the image.
    pub fn manual_crop(self, width: u32, height: u32, x: u32, y: u32) -> Result<Self, ImageError> {
        self.crop(x, y, width, height)
    }

    /// Crop a `width` x `height` window from a [`CropPosition`]. The
    /// window is clamped to the image, so cropping a window larger
    /// than the image returns the whole image instead of failing.
    pub fn crop_position(mut self, width: u32, height: u32, position: CropPosition) -> Self {
        let (image_width, image_height) = (self.image.width(), self.image.height());
        if image_width == 0 || image_height == 0 {
            return self;
        }
        let width = width.min(image_width).max(1);
        let height = height.min(image_height).max(1);
        let (x, y) = crop_origin(image_width, image_height, width, height, position);
        self.image = self.image.crop_imm(x, y, width, height);
        self
    }

    /// Crop a `width` x `height` window centred on a focal point, so
    /// the subject stays in frame. `focal_x` and `focal_y` run 0.0
    /// (left/top edge) to 1.0 (right/bottom edge) and are clamped;
    /// the window itself is clamped to the image. The image is scaled
    /// up first when it is smaller than the window.
    pub fn focal_crop(mut self, width: u32, height: u32, focal_x: f32, focal_y: f32) -> Self {
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let (current_width, current_height) = (self.image.width(), self.image.height());
        if current_width == 0 || current_height == 0 {
            return self;
        }
        let scale =
            (width as f32 / current_width as f32).max(height as f32 / current_height as f32);
        let scaled_width = ((current_width as f32 * scale).ceil() as u32).max(width);
        let scaled_height = ((current_height as f32 * scale).ceil() as u32).max(height);
        let resized = self.image.resize(
            scaled_width,
            scaled_height,
            image::imageops::FilterType::Lanczos3,
        );
        let focal_x = focal_x.clamp(0.0, 1.0);
        let focal_y = focal_y.clamp(0.0, 1.0);
        let x = ((focal_x * scaled_width as f32 - width as f32 / 2.0).round() as i64)
            .clamp(0, (scaled_width - width) as i64);
        let y = ((focal_y * scaled_height as f32 - height as f32 / 2.0).round() as i64)
            .clamp(0, (scaled_height - height) as i64);
        self.image = resized.crop_imm(x as u32, y as u32, width, height);
        self
    }

    /// Like [`Image::focal_crop`], but zoomed into the focal point:
    /// `zoom` 2.0 views the image at 200%, so the cropped window is
    /// half the size before it is resized back to `width` x `height`.
    /// `zoom` is clamped to 1.0-100.0; non-finite zooms are treated
    /// as 1.0.
    pub fn focal_crop_zoom(
        mut self,
        width: u32,
        height: u32,
        focal_x: f32,
        focal_y: f32,
        zoom: f32,
    ) -> Self {
        let zoom = if zoom.is_finite() {
            zoom.clamp(1.0, 100.0)
        } else {
            1.0
        };
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let (current_width, current_height) = (self.image.width(), self.image.height());
        if current_width == 0 || current_height == 0 {
            return self;
        }
        let window_width = ((width as f32 / zoom).round() as u32).max(1);
        let window_height = ((height as f32 / zoom).round() as u32).max(1);
        let window_width = window_width.min(current_width);
        let window_height = window_height.min(current_height);
        let focal_x = focal_x.clamp(0.0, 1.0);
        let focal_y = focal_y.clamp(0.0, 1.0);
        let x = ((focal_x * current_width as f32 - window_width as f32 / 2.0).round() as i64)
            .clamp(0, (current_width - window_width) as i64);
        let y = ((focal_y * current_height as f32 - window_height as f32 / 2.0).round() as i64)
            .clamp(0, (current_height - window_height) as i64);
        let cropped = self
            .image
            .crop_imm(x as u32, y as u32, window_width, window_height);
        self.image = cropped.resize_exact(width, height, image::imageops::FilterType::Lanczos3);
        self
    }

    /// Add a border of `size` pixels of `rgb` on every side
    /// ([`BorderType::Expand`]). When the bordered image would pass
    /// the default [`Limits`], the border shrinks until it fits.
    pub fn border(self, size: u32, rgb: [u8; 3]) -> Self {
        self.border_with_type(size, BorderType::Expand, rgb)
    }

    /// Add a border of `size` pixels of `rgb`, applied the way
    /// `border_type` says.
    pub fn border_with_type(mut self, size: u32, border_type: BorderType, rgb: [u8; 3]) -> Self {
        let (width, height) = (self.image.width(), self.image.height());
        if width == 0 || height == 0 {
            return self;
        }
        match border_type {
            BorderType::Expand => {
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
                    &self.image.to_rgba8(),
                    size as i64,
                    size as i64,
                );
                self.image = image::DynamicImage::ImageRgba8(canvas);
            }
            BorderType::Overlay => {
                let mut rgba = self.image.to_rgba8();
                let size = size.min(width / 2).min(height / 2);
                for (x, y, pixel) in rgba.enumerate_pixels_mut() {
                    if x < size || y < size || x >= width - size || y >= height - size {
                        *pixel = image::Rgba([rgb[0], rgb[1], rgb[2], 255]);
                    }
                }
                self.image = image::DynamicImage::ImageRgba8(rgba);
            }
            BorderType::Shrink => {
                let inner_width = width.saturating_sub(size.saturating_mul(2)).max(1);
                let inner_height = height.saturating_sub(size.saturating_mul(2)).max(1);
                let shrunk = self.image.resize_exact(
                    inner_width,
                    inner_height,
                    image::imageops::FilterType::Lanczos3,
                );
                let mut canvas = image::RgbaImage::from_pixel(
                    width,
                    height,
                    image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
                );
                let x = ((width - inner_width) / 2) as i64;
                let y = ((height - inner_height) / 2) as i64;
                image::imageops::overlay(&mut canvas, &shrunk.to_rgba8(), x, y);
                self.image = image::DynamicImage::ImageRgba8(canvas);
            }
        }
        self
    }

    /// Gaussian blur with the given sigma. NaN becomes 0; the sigma
    /// is clamped to 0-100.
    pub fn blur(mut self, sigma: f32) -> Self {
        let sigma = clamp_sigma(sigma);
        if sigma == 0.0 {
            return self;
        }
        self.image = self.image.blur(sigma);
        self
    }

    /// Sharpen; `amount` runs 0-100, where 0 is no sharpening and
    /// 100 is the strongest. Values over 100 are clamped.
    pub fn sharpen(mut self, amount: u8) -> Self {
        if amount == 0 {
            return self;
        }
        let sigma = amount.min(100) as f32 / 20.0;
        self.image = self.image.unsharpen(sigma, 0);
        self
    }

    /// Pixelate: shrink the image into `block` x `block` squares and
    /// blow it back up with nearest-neighbour sampling, so each block
    /// becomes one flat colour. `block` is at least 1.
    pub fn pixelate(mut self, block: u32) -> Self {
        let block = block.max(1);
        let (width, height) = (self.image.width(), self.image.height());
        if width == 0 || height == 0 {
            return self;
        }
        let small_width = (width / block).max(1);
        let small_height = (height / block).max(1);
        let small = image::imageops::resize(
            &self.image,
            small_width,
            small_height,
            image::imageops::FilterType::Nearest,
        );
        let back =
            image::imageops::resize(&small, width, height, image::imageops::FilterType::Nearest);
        self.image = image::DynamicImage::ImageRgba8(back);
        self
    }

    /// Convert to grayscale.
    pub fn grayscale(mut self) -> Self {
        self.image = self.image.grayscale();
        self
    }

    /// Convert to grayscale. Upstream Spatie spells it `greyscale`.
    pub fn greyscale(self) -> Self {
        self.grayscale()
    }

    /// Sepia tone: warm the colours with the standard sepia matrix.
    pub fn sepia(mut self) -> Self {
        let mut rgba = self.image.to_rgba8();
        for pixel in rgba.pixels_mut() {
            let (red, green, blue) = (pixel[0] as f32, pixel[1] as f32, pixel[2] as f32);
            pixel[0] = (0.393 * red + 0.769 * green + 0.189 * blue).clamp(0.0, 255.0) as u8;
            pixel[1] = (0.349 * red + 0.686 * green + 0.168 * blue).clamp(0.0, 255.0) as u8;
            pixel[2] = (0.272 * red + 0.534 * green + 0.131 * blue).clamp(0.0, 255.0) as u8;
        }
        self.image = image::DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Invert every colour.
    pub fn invert(mut self) -> Self {
        self.image.invert();
        self
    }

    /// Rotate clockwise by 90, 180 or 270 degrees.
    pub fn rotate(mut self, degrees: u16) -> Result<Self, ImageError> {
        self.image = match degrees % 360 {
            0 => self.image,
            90 => self.image.rotate90(),
            180 => self.image.rotate180(),
            270 => self.image.rotate270(),
            other => {
                return Err(ImageError::InvalidArgument(format!(
                    "rotation must be 90, 180 or 270 degrees, got {other}"
                )));
            }
        };
        Ok(self)
    }

    /// Rotate by `degrees`, which may be negative: -90 rotates 90
    /// counter-clockwise. Only quarter turns are supported (the
    /// `image` crate has no arbitrary-angle rotation); anything else
    /// is an error.
    pub fn rotate_degrees(mut self, degrees: i16) -> Result<Self, ImageError> {
        let degrees = degrees.rem_euclid(360);
        self.image = match degrees {
            0 => self.image,
            90 => self.image.rotate90(),
            180 => self.image.rotate180(),
            270 => self.image.rotate270(),
            other => {
                return Err(ImageError::InvalidArgument(format!(
                    "rotation must be a quarter turn, got {other} degrees"
                )));
            }
        };
        Ok(self)
    }

    /// Flip horizontally (mirror left-right).
    pub fn flip_horizontal(mut self) -> Self {
        self.image = self.image.fliph();
        self
    }

    /// Flip vertically (mirror top-bottom).
    pub fn flip_vertical(mut self) -> Self {
        self.image = self.image.flipv();
        self
    }

    /// Flip both ways (the same as a 180 degree rotation).
    pub fn flip_both(mut self) -> Self {
        self.image = self.image.fliph().flipv();
        self
    }

    /// Adjust brightness: positive brightens, negative darkens.
    /// Clamped to -255..255.
    pub fn brightness(mut self, value: i32) -> Self {
        self.image = self.image.brighten(value.clamp(-255, 255));
        self
    }

    /// Adjust contrast: -100..100, 0 is unchanged. Non-finite values
    /// are ignored.
    pub fn contrast(mut self, value: f32) -> Self {
        if !value.is_finite() {
            return self;
        }
        self.image = self.image.adjust_contrast(value.clamp(-100.0, 100.0));
        self
    }

    /// Adjust gamma: values over 1.0 brighten the mid-tones, under
    /// 1.0 darken them. Clamped to 0.1-10.0; non-finite values and
    /// values at or below 0 are ignored.
    pub fn gamma(mut self, gamma: f32) -> Self {
        if !gamma.is_finite() || gamma <= 0.0 {
            return self;
        }
        let gamma = gamma.clamp(0.1, 10.0);
        let exponent = 1.0 / gamma;
        let mut rgba = self.image.to_rgba8();
        for pixel in rgba.pixels_mut() {
            for channel in pixel.0.iter_mut().take(3) {
                let value = *channel as f32 / 255.0;
                *channel = (value.powf(exponent) * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
        self.image = image::DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Shift each colour channel by `red`, `green`, `blue`, each
    /// clamped to -100..100. Positive values add colour, negative
    /// values remove it.
    pub fn colorize(mut self, red: i32, green: i32, blue: i32) -> Self {
        let (red, green, blue) = (
            red.clamp(-100, 100),
            green.clamp(-100, 100),
            blue.clamp(-100, 100),
        );
        let mut rgba = self.image.to_rgba8();
        for pixel in rgba.pixels_mut() {
            pixel[0] = (pixel[0] as i32 + red).clamp(0, 255) as u8;
            pixel[1] = (pixel[1] as i32 + green).clamp(0, 255) as u8;
            pixel[2] = (pixel[2] as i32 + blue).clamp(0, 255) as u8;
        }
        self.image = image::DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Overlay another image at (`x`, `y`) — a watermark, at full
    /// opacity. Coordinates outside the image are clipped, never a
    /// panic. For positions, padding, sizing, and opacity, use
    /// [`Image::watermark_with_options`].
    pub fn watermark(mut self, overlay: &Image, x: i64, y: i64) -> Self {
        if overlay.image.width() == 0 || overlay.image.height() == 0 {
            return self;
        }
        image::imageops::overlay(&mut self.image, &overlay.image, x, y);
        self
    }

    /// Overlay another image at an [`AlignPosition`], at full
    /// opacity, 10 px from the edges.
    pub fn watermark_position(self, overlay: &Image, position: AlignPosition) -> Self {
        self.watermark_with_options(overlay, WatermarkOptions::new().position(position))
    }

    /// Overlay another image with full control over position,
    /// padding, size, and opacity. A watermark larger than the image
    /// is scaled down to fit first.
    pub fn watermark_with_options(mut self, overlay: &Image, options: WatermarkOptions) -> Self {
        let (width, height) = (self.image.width(), self.image.height());
        if width == 0 || height == 0 || overlay.image.width() == 0 || overlay.image.height() == 0 {
            return self;
        }
        let mut mark = overlay.image.clone();
        if let (Some(w), Some(h)) = (options.width, options.height) {
            let (w, h) = Limits::default().clamp_dimensions(w.max(1), h.max(1));
            mark = mark.resize(w, h, image::imageops::FilterType::Lanczos3);
        } else if let Some(w) = options.width {
            let (w, _) = Limits::default().clamp_dimensions(w.max(1), 1);
            let ratio = mark.height() as f64 / mark.width().max(1) as f64;
            let h = ((w as f64 * ratio).round() as u32).max(1);
            mark = mark.resize_exact(w, h, image::imageops::FilterType::Lanczos3);
        } else if let Some(h) = options.height {
            let (_, h) = Limits::default().clamp_dimensions(1, h.max(1));
            let ratio = mark.width() as f64 / mark.height().max(1) as f64;
            let w = ((h as f64 * ratio).round() as u32).max(1);
            mark = mark.resize_exact(w, h, image::imageops::FilterType::Lanczos3);
        }
        let (mark_width, mark_height) = (mark.width(), mark.height());
        if mark_width > width || mark_height > height {
            mark = mark.thumbnail(width, height);
        }
        let (mark_width, mark_height) = (mark.width(), mark.height());
        let opacity = if options.opacity.is_nan() {
            0.0
        } else {
            options.opacity.clamp(0.0, 1.0)
        };
        let mut rgba = mark.to_rgba8();
        for pixel in rgba.pixels_mut() {
            pixel[3] = (pixel[3] as f32 * opacity) as u8;
        }
        let padding_x = options.padding_x as i64;
        let padding_y = options.padding_y as i64;
        let (x, y) = match options.position {
            AlignPosition::TopLeft => (padding_x, padding_y),
            AlignPosition::Top => ((width as i64 - mark_width as i64).max(0) / 2, padding_y),
            AlignPosition::TopRight => (
                (width as i64 - mark_width as i64 - padding_x).max(0),
                padding_y,
            ),
            AlignPosition::Left => (padding_x, (height as i64 - mark_height as i64).max(0) / 2),
            AlignPosition::Center => (
                (width as i64 - mark_width as i64).max(0) / 2,
                (height as i64 - mark_height as i64).max(0) / 2,
            ),
            AlignPosition::Right => (
                (width as i64 - mark_width as i64 - padding_x).max(0),
                (height as i64 - mark_height as i64).max(0) / 2,
            ),
            AlignPosition::BottomLeft => (
                padding_x,
                (height as i64 - mark_height as i64 - padding_y).max(0),
            ),
            AlignPosition::Bottom => (
                (width as i64 - mark_width as i64).max(0) / 2,
                (height as i64 - mark_height as i64 - padding_y).max(0),
            ),
            AlignPosition::BottomRight => (
                (width as i64 - mark_width as i64 - padding_x).max(0),
                (height as i64 - mark_height as i64 - padding_y).max(0),
            ),
        };
        let mut base = self.image.to_rgba8();
        image::imageops::overlay(&mut base, &rgba, x, y);
        self.image = image::DynamicImage::ImageRgba8(base);
        self
    }

    /// Encode the image to bytes in `format`. JPEG uses the format's
    /// quality; WebP encodes losslessly (the `image` crate's WebP
    /// encoder has no quality setting). ICO fails when the image is
    /// larger than 256x256.
    pub fn encode(&self, format: Format) -> Result<Vec<u8>, ImageError> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        let result = match format {
            Format::Jpeg { quality } => {
                let rgb = self.image.to_rgb8();
                let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut buffer,
                    quality.clamp(1, 100),
                );
                encoder
                    .encode(
                        &rgb,
                        rgb.width(),
                        rgb.height(),
                        image::ExtendedColorType::Rgb8,
                    )
                    .map_err(|e| ImageError::InvalidArgument(e.to_string()))
            }
            Format::Ico => {
                // The ICO decoder only accepts an embedded RGBA PNG,
                // so encode from RGBA8 even when the image has no alpha.
                let rgba = self.image.to_rgba8();
                image::DynamicImage::ImageRgba8(rgba)
                    .write_to(&mut buffer, image::ImageFormat::Ico)
                    .map_err(|e| ImageError::InvalidArgument(e.to_string()))
            }
            other => self
                .image
                .write_to(&mut buffer, other.to_image_format())
                .map_err(|e| ImageError::InvalidArgument(e.to_string())),
        };
        result?;
        Ok(buffer.into_inner())
    }

    /// Encode the image to bytes in the format set with
    /// [`Image::format`], or PNG when no format was set.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ImageError> {
        self.encode(self.format.unwrap_or(Format::Png))
    }

    /// A data URI for the image (`data:image/png;base64,...`), in the
    /// format set with [`Image::format`] or PNG when no format was
    /// set. Upstream Spatie's `base64()` returns the same string by
    /// default, as JPEG with the MIME prefix.
    pub fn base64(&self) -> Result<String, ImageError> {
        let format = self.format.unwrap_or(Format::Png);
        let bytes = self.encode(format)?;
        Ok(format!(
            "data:{};base64,{}",
            format.mime_type(),
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)
        ))
    }

    /// Save the image. The format is picked from the file extension
    /// (`.png`, `.jpg`/`.jpeg`, `.gif`, `.webp`, `.bmp`, `.tiff`/`.tif`,
    /// `.ico`); when the path has no usable extension, the format set
    /// with [`Image::format`] is used instead. The image is encoded
    /// to bytes first, so a failed encode never leaves a truncated
    /// file behind.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ImageError> {
        let path = path.as_ref();
        let format = match Format::from_path(path) {
            Some(format) => match format {
                Format::Jpeg { .. } => Format::Jpeg {
                    quality: self.quality,
                },
                other => other,
            },
            None => match self.format {
                Some(format) => format,
                None => {
                    return Err(ImageError::UnsupportedFormat(path.display().to_string()));
                }
            },
        };
        let bytes = self.encode(format).map_err(|e| match e {
            ImageError::InvalidArgument(message) => ImageError::Unwritable {
                path: path.display().to_string(),
                source: image::ImageError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    message,
                )),
            },
            other => other,
        })?;
        std::fs::write(path, bytes).map_err(|e| ImageError::Unwritable {
            path: path.display().to_string(),
            source: image::ImageError::IoError(e),
        })
    }

    /// The underlying `DynamicImage`, for operations not covered here.
    pub fn into_inner(self) -> image::DynamicImage {
        self.image
    }
}

/// The top-left corner of a `width` x `height` window inside an image
/// of `image_width` x `image_height`, for a [`CropPosition`].
fn crop_origin(
    image_width: u32,
    image_height: u32,
    width: u32,
    height: u32,
    position: CropPosition,
) -> (u32, u32) {
    let x = match position {
        CropPosition::TopLeft | CropPosition::Left | CropPosition::BottomLeft => 0,
        CropPosition::Top | CropPosition::Center | CropPosition::Bottom => {
            (image_width.saturating_sub(width) / 2) as i64
        }
        CropPosition::TopRight | CropPosition::Right | CropPosition::BottomRight => {
            image_width.saturating_sub(width) as i64
        }
    };
    let y = match position {
        CropPosition::TopLeft | CropPosition::Top | CropPosition::TopRight => 0,
        CropPosition::Left | CropPosition::Center | CropPosition::Right => {
            (image_height.saturating_sub(height) / 2) as i64
        }
        CropPosition::BottomLeft | CropPosition::Bottom | CropPosition::BottomRight => {
            image_height.saturating_sub(height) as i64
        }
    };
    (x.max(0) as u32, y.max(0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GenericImageView, ImageBuffer, Rgb};

    fn test_image() -> Image {
        // A 20x10 image: left half red, right half blue.
        let mut buf: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(20, 10);
        for (x, _y, pixel) in buf.enumerate_pixels_mut() {
            *pixel = if x < 10 {
                Rgb([255, 0, 0])
            } else {
                Rgb([0, 0, 255])
            };
        }
        Image::new_with(image::DynamicImage::ImageRgb8(buf))
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rupirate-spatie-image-{name}"))
    }

    /// A two-tone image: left half black, right half white.
    fn halves(width: u32, height: u32) -> Image {
        let mut buffer = image::RgbImage::new(width, height);
        for (x, _, pixel) in buffer.enumerate_pixels_mut() {
            let value = if x < width / 2 { 0 } else { 255 };
            *pixel = image::Rgb([value, value, value]);
        }
        Image::from_dynamic(image::DynamicImage::ImageRgb8(buffer))
    }

    /// A 3x2 image whose red channel holds 1-6, left to right, top to
    /// bottom, for checking exact rotations and flips.
    fn numbered() -> Image {
        let mut buffer = image::RgbImage::new(3, 2);
        for (x, y, pixel) in buffer.enumerate_pixels_mut() {
            *pixel = image::Rgb([(y * 3 + x + 1) as u8, 0, 0]);
        }
        Image::from_dynamic(image::DynamicImage::ImageRgb8(buffer))
    }

    /// The red channel of an image as rows.
    fn red_rows(image: &Image) -> Vec<Vec<u8>> {
        (0..image.height())
            .map(|y| (0..image.width()).map(|x| image.pixel(x, y)[0]).collect())
            .collect()
    }

    #[test]
    fn resize_changes_dimensions() {
        let img = test_image().resize(8, 4);
        assert_eq!(img.width(), 8);
        assert_eq!(img.height(), 4);
    }

    #[test]
    fn width_to_keeps_aspect_ratio() {
        let img = test_image().width_to(10);
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 5);
    }

    #[test]
    fn height_to_keeps_aspect_ratio() {
        let img = test_image().height_to(5);
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 5);
    }

    #[test]
    fn fit_never_enlarges() {
        let img = test_image().fit(100, 100);
        assert_eq!(img.width(), 20);
        assert_eq!(img.height(), 10);
        let img = test_image().fit(10, 10);
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 5);
    }

    #[test]
    fn crop_and_invalid_crop() {
        let img = test_image().crop(0, 0, 10, 10).unwrap();
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 10);
        assert!(matches!(
            test_image().crop(15, 0, 10, 10).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
    }

    #[test]
    fn grayscale_makes_channels_equal() {
        let img = test_image().grayscale();
        let pixel = img.image.get_pixel(0, 0);
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
    }

    #[test]
    fn rotate_swaps_dimensions() {
        let img = test_image().rotate(90).unwrap();
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 20);
        assert!(matches!(
            test_image().rotate(45).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
    }

    #[test]
    fn flip_horizontal_swaps_halves() {
        let img = test_image().flip_horizontal();
        // Left half was red; after flipping it is blue.
        assert_eq!(img.image.get_pixel(0, 0)[2], 255);
        assert_eq!(img.image.get_pixel(19, 0)[0], 255);
    }

    #[test]
    fn chained_operations_and_png_round_trip() {
        let path = temp_path("chain.png");
        test_image().resize(10, 5).grayscale().save(&path).unwrap();
        let loaded = Image::load(&path).unwrap();
        assert_eq!(loaded.width(), 10);
        assert_eq!(loaded.height(), 5);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn jpeg_save_respects_extension_and_quality() {
        let path = temp_path("quality.jpg");
        test_image().quality(50).save(&path).unwrap();
        assert!(path.exists());
        let loaded = Image::load(&path).unwrap();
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
            Image::load("/tmp/definitely-not-an-image-xyz.png").unwrap_err(),
            ImageError::Unreadable { .. }
        ));
    }

    #[test]
    fn watermark_overlays_another_image() {
        let base = test_image();
        let mark = test_image().resize(4, 4).grayscale();
        let img = base.watermark(&mark, 0, 0);
        assert_eq!(img.width(), 20);
        assert_eq!(img.height(), 10);
    }

    // --- New coverage: fit modes ---

    #[test]
    fn fit_modes_cover_the_upstream_enum() {
        // Contain: 20x10 into 10x10 keeps aspect, lands at 10x5.
        assert_eq!(
            test_image().fit_mode(Fit::Contain, 10, 10).dimensions(),
            (10, 5)
        );
        // Stretch: exact box, aspect changed.
        assert_eq!(
            test_image().fit_mode(Fit::Stretch, 10, 10).dimensions(),
            (10, 10)
        );
        // Crop: exact box, no stretching.
        assert_eq!(
            test_image().fit_mode(Fit::Crop, 10, 10).dimensions(),
            (10, 10)
        );
        // Fill: exact box, background fills the rest.
        let filled = test_image()
            .background([0, 0, 255])
            .fit_mode(Fit::Fill, 10, 10);
        assert_eq!(filled.dimensions(), (10, 10));
        assert_eq!(filled.pixel(5, 0)[2], 255); // padding on top
        assert_eq!(filled.pixel(2, 5)[0], 255); // red half in the middle
        assert_eq!(filled.pixel(7, 5)[2], 255); // blue half in the middle
                                                // FillMax upscales a smaller image and pads it.
        let filled = test_image()
            .background([0, 0, 255])
            .fit_mode(Fit::FillMax, 40, 40);
        assert_eq!(filled.dimensions(), (40, 40));
        assert_eq!(filled.pixel(10, 20)[0], 255);
        assert_eq!(filled.pixel(30, 20)[2], 255);
        // Max never enlarges.
        assert_eq!(
            test_image().fit_mode(Fit::Max, 100, 100).dimensions(),
            (20, 10)
        );
    }

    #[test]
    fn crop_position_takes_the_right_window() {
        // TopRight of the 20x10 red/blue image is blue.
        let img = test_image().crop_position(10, 10, CropPosition::TopRight);
        assert_eq!(img.dimensions(), (10, 10));
        assert_eq!(img.pixel(0, 0)[2], 255);
        // TopLeft is red.
        let img = test_image().crop_position(10, 10, CropPosition::TopLeft);
        assert_eq!(img.pixel(0, 0)[0], 255);
        // A window larger than the image returns the whole image.
        let img = test_image().crop_position(100, 100, CropPosition::Center);
        assert_eq!(img.dimensions(), (20, 10));
    }

    #[test]
    fn manual_crop_uses_upstream_argument_order() {
        let img = test_image().manual_crop(10, 10, 0, 0).unwrap();
        assert_eq!(img.dimensions(), (10, 10));
        assert!(matches!(
            test_image().manual_crop(10, 10, 15, 0).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
    }

    #[test]
    fn crop_overflow_cannot_panic() {
        // x + width overflows u32; the old code panicked in debug.
        assert!(matches!(
            test_image().crop(u32::MAX, 0, 10, 10).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
        assert!(matches!(
            test_image().crop(0, u32::MAX, 10, 10).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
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
    fn focal_crop_zoom_zooms_into_the_subject() {
        // Zoom 2 on the right half: the window is 25x25 around the
        // focal point, resized back to 50x50, still all white.
        let img = halves(200, 100).focal_crop_zoom(50, 50, 0.9, 0.5, 2.0);
        assert_eq!(img.dimensions(), (50, 50));
        assert_eq!(img.pixel(25, 25)[0], 255);
        let img = halves(200, 100).focal_crop_zoom(50, 50, 0.1, 0.5, 2.0);
        assert_eq!(img.pixel(25, 25)[0], 0);
    }

    #[test]
    fn scale_and_dpr() {
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).scale(0.5).dimensions(),
            (50, 25)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).dpr(2.0).dimensions(),
            (200, 100)
        );
        // Non-finite and non-positive factors leave the image alone.
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3])
                .scale(f32::NAN)
                .dimensions(),
            (100, 50)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).scale(0.0).dimensions(),
            (100, 50)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3])
                .scale(f32::INFINITY)
                .dimensions(),
            (100, 50)
        );
    }

    #[test]
    fn border_types() {
        let image = Image::solid(100, 100, [255, 0, 0]).border(10, [0, 0, 255]);
        assert_eq!(image.dimensions(), (120, 120));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(60, 60)[0], 255);
        // Overlay keeps the canvas size and paints the edges.
        let image = Image::solid(100, 100, [255, 0, 0]).border_with_type(
            10,
            BorderType::Overlay,
            [0, 0, 255],
        );
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(50, 50)[0], 255);
        // Shrink keeps the canvas size and shrinks the content.
        let image = Image::solid(100, 100, [255, 0, 0]).border_with_type(
            10,
            BorderType::Shrink,
            [0, 0, 255],
        );
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(50, 50)[0], 255);
    }

    #[test]
    fn sepia_warms_colours() {
        let pixel = Image::solid(10, 10, [255, 255, 255]).sepia().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [255, 255, 238]);
        let pixel = Image::solid(10, 10, [255, 0, 0]).sepia().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [100, 88, 69]);
    }

    #[test]
    fn invert_flips_colours() {
        let pixel = Image::solid(10, 10, [255, 0, 0]).invert().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [0, 255, 255]);
    }

    #[test]
    fn greyscale_is_an_alias_for_grayscale() {
        let a = Image::solid(10, 10, [200, 100, 50]).grayscale().pixel(0, 0);
        let b = Image::solid(10, 10, [200, 100, 50]).greyscale().pixel(0, 0);
        assert_eq!(a, b);
    }

    #[test]
    fn pixelate_flattens_blocks() {
        let image = halves(4, 4).pixelate(2);
        assert_eq!(image.dimensions(), (4, 4));
        assert_eq!(image.pixel(0, 0)[0], 0);
        assert_eq!(image.pixel(3, 0)[0], 255);
        // A solid image survives pixelation unchanged.
        let image = Image::solid(100, 100, [9, 8, 7]).pixelate(10);
        assert_eq!(image.pixel(50, 50), image::Rgba([9, 8, 7, 255]));
    }

    #[test]
    fn sharpen_changes_edges_but_keeps_size() {
        let image = halves(100, 100).sharpen(50);
        assert_eq!(image.dimensions(), (100, 100));
        let image = halves(100, 100).sharpen(0);
        assert_eq!(image.dimensions(), (100, 100));
    }

    #[test]
    fn gamma_and_colorize() {
        // Gamma 1.0 is a no-op.
        let pixel = Image::solid(10, 10, [128, 128, 128]).gamma(1.0).pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [128, 128, 128]);
        // Gamma over 1.0 brightens mid-tones.
        let pixel = Image::solid(10, 10, [128, 128, 128]).gamma(2.0).pixel(0, 0);
        assert!(pixel[0] > 128);
        // Gamma under 1.0 darkens mid-tones.
        let pixel = Image::solid(10, 10, [128, 128, 128]).gamma(0.5).pixel(0, 0);
        assert!(pixel[0] < 128);
        // Non-finite and non-positive gamma are ignored.
        let pixel = Image::solid(10, 10, [128, 128, 128])
            .gamma(f32::NAN)
            .pixel(0, 0);
        assert_eq!(pixel[0], 128);
        // Colorize shifts channels and saturates.
        let pixel = Image::solid(10, 10, [100, 100, 100])
            .colorize(50, -50, 0)
            .pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [150, 50, 100]);
        let pixel = Image::solid(10, 10, [250, 5, 100])
            .colorize(100, -100, 0)
            .pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [255, 0, 100]);
    }

    #[test]
    fn non_finite_inputs_are_ignored_not_propagated() {
        let image = test_image().blur(f32::NAN);
        assert_eq!(image.dimensions(), (20, 10));
        // Blur 0 is a no-op, not a panic in the image crate.
        let image = test_image().blur(0.0);
        assert_eq!(image.dimensions(), (20, 10));
        assert_eq!(image.pixel(0, 0)[0], 255);
        let image = test_image().contrast(f32::NAN);
        assert_eq!(image.pixel(0, 0)[0], 255);
        let image = test_image().contrast(f32::INFINITY);
        assert_eq!(image.pixel(0, 0)[0], 255);
        // Extreme brightness clamps instead of wrapping.
        let image = Image::solid(10, 10, [200, 200, 200]).brightness(i32::MAX);
        assert_eq!(image.pixel(0, 0)[0], 255);
    }

    #[test]
    fn rotate_degrees_accepts_negative_quarter_turns() {
        let img = test_image().rotate_degrees(-90).unwrap();
        assert_eq!(img.dimensions(), (10, 20));
        assert!(matches!(
            test_image().rotate_degrees(45).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
        let img = test_image().rotate_degrees(360).unwrap();
        assert_eq!(img.dimensions(), (20, 10));
    }

    #[test]
    fn flip_both_is_a_180_rotation() {
        let a = numbered().flip_both();
        let b = numbered().rotate(180).unwrap();
        assert_eq!(red_rows(&a), red_rows(&b));
    }

    #[test]
    fn try_pixel_is_checked() {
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
        let image = Image::solid(200, 10, [1, 2, 3]).resize(50_000, 10);
        assert_eq!(image.dimensions(), (16_384, 3));
    }

    #[test]
    fn watermark_positions_and_opacity() {
        let mark = Image::solid(20, 20, [0, 0, 255]);
        // BottomRight by default, 10 px from the edges: (75, 75) is inside.
        let image = Image::solid(100, 100, [255, 0, 0])
            .watermark_position(&mark, AlignPosition::BottomRight);
        assert_eq!(image.pixel(75, 75)[2], 255);
        assert_eq!(image.pixel(5, 5)[0], 255);
        // TopLeft puts it in the corner.
        let image =
            Image::solid(100, 100, [255, 0, 0]).watermark_position(&mark, AlignPosition::TopLeft);
        assert_eq!(image.pixel(15, 15)[2], 255);
        assert_eq!(image.pixel(95, 95)[0], 255);
        // Zero opacity leaves the image untouched.
        let image = Image::solid(100, 100, [255, 0, 0])
            .watermark_with_options(&mark, WatermarkOptions::new().opacity(0.0));
        assert_eq!(image.pixel(75, 75)[0], 255);
        // Half opacity blends the mark with the base.
        let image = Image::solid(100, 100, [255, 0, 0])
            .watermark_with_options(&mark, WatermarkOptions::new().opacity(0.5));
        let pixel = image.pixel(75, 75);
        assert!(pixel[0] > 100 && pixel[0] < 200);
        assert!(pixel[2] > 100 && pixel[2] < 200);
        // A watermark larger than the image is scaled down, never a panic.
        let big = Image::solid(500, 500, [0, 0, 255]);
        let image = Image::solid(100, 100, [255, 0, 0]).watermark_with_options(
            &big,
            WatermarkOptions::new().position(AlignPosition::Center),
        );
        assert_eq!(image.dimensions(), (100, 100));
        // Negative coordinates clip instead of panicking.
        let image = Image::solid(100, 100, [255, 0, 0]).watermark(&mark, -10, -10);
        assert_eq!(image.pixel(0, 0)[2], 255);
    }

    #[test]
    fn watermark_size_option_resizes_the_mark() {
        let mark = Image::solid(20, 20, [0, 0, 255]);
        let image = Image::solid(100, 100, [255, 0, 0]).watermark_with_options(
            &mark,
            WatermarkOptions::new()
                .position(AlignPosition::TopLeft)
                .padding(0)
                .size(40, 40),
        );
        assert_eq!(image.pixel(35, 35)[2], 255);
        assert_eq!(image.pixel(45, 45)[0], 255);
    }

    #[test]
    fn format_encode_and_base64_round_trip() {
        let png = test_image().encode(Format::Png).unwrap();
        assert_eq!(Image::format_of(&png), Some(Format::Png));
        assert_eq!(Image::dimensions_of(&png).unwrap(), (20, 10));
        let decoded = Image::from_bytes(&png).unwrap();
        assert_eq!(decoded.dimensions(), (20, 10));
        // format() picks the encoding for to_bytes().
        let jpeg = test_image()
            .format(Format::Jpeg { quality: 90 })
            .to_bytes()
            .unwrap();
        assert_eq!(Image::format_of(&jpeg), Some(Format::Jpeg { quality: 85 }));
        // base64() is a data URI that decodes back to the image.
        let uri = test_image().base64().unwrap();
        assert!(uri.starts_with("data:image/png;base64,"));
        let encoded = uri.strip_prefix("data:image/png;base64,").unwrap();
        use base64::Engine as _;
        let decoded_bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        assert_eq!(
            Image::from_bytes(&decoded_bytes).unwrap().dimensions(),
            (20, 10)
        );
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
        assert_eq!(Format::from_name("avif"), None);
        assert_eq!(Format::from_name("JPG"), Some(Format::Jpeg { quality: 85 }));
        assert_eq!(Image::format_of(b"garbage"), None);
        assert!(Image::dimensions_of(b"garbage").is_err());
    }

    #[test]
    fn save_with_format_fallback_and_no_truncation() {
        // A path with no extension uses the format set with format().
        let path = temp_path("noext");
        test_image().format(Format::Png).save(&path).unwrap();
        assert_eq!(Image::load(&path).unwrap().dimensions(), (20, 10));
        let _ = std::fs::remove_file(&path);
        // A failed encode (ICO over 256x256) leaves an existing file alone.
        let path = temp_path("keep.ico");
        std::fs::write(&path, b"keep me").unwrap();
        assert!(Image::solid(300, 300, [1, 2, 3]).save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
        let _ = std::fs::remove_file(&path);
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
        let jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        assert_eq!(Image::exif_orientation(&jpeg), None);
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&crate::orientation::exif_app1(6, true));
        with_exif.extend_from_slice(&jpeg[2..]);
        assert_eq!(Image::exif_orientation(&with_exif), Some(6));
        assert_eq!(
            Image::from_bytes(&with_exif).unwrap().dimensions(),
            (100, 50)
        );
        assert_eq!(
            Image::from_bytes_oriented(&with_exif).unwrap().dimensions(),
            (50, 100)
        );
        // Without EXIF, from_bytes_oriented is a plain read.
        let jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        assert_eq!(
            Image::from_bytes_oriented(&jpeg).unwrap().dimensions(),
            (100, 50)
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
        let _ = empty.clone().fit_mode(Fit::Crop, 10, 10);
        let _ = empty.clone().crop_position(5, 5, CropPosition::Center);
        let _ = empty.clone().pixelate(2);
        let _ = empty.clone().border(5, [0, 0, 0]);
        let _ = empty.clone().scale(2.0);
        let _ = empty
            .clone()
            .watermark(&Image::solid(5, 5, [0, 0, 0]), 0, 0);
        let _ = empty
            .clone()
            .watermark_with_options(&Image::solid(5, 5, [0, 0, 0]), WatermarkOptions::new());
        // And an empty watermark never panics on a real image.
        let empty_mark =
            Image::from_dynamic(image::DynamicImage::ImageRgb8(image::RgbImage::new(0, 0)));
        let image = Image::solid(10, 10, [1, 2, 3])
            .watermark(&empty_mark, 0, 0)
            .watermark_with_options(&empty_mark, WatermarkOptions::new());
        assert_eq!(image.dimensions(), (10, 10));
    }

    #[test]
    fn load_oriented_reads_exif_from_a_file() {
        let path = temp_path("oriented.jpg");
        let jpeg = Image::solid(100, 50, [200, 30, 30])
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&crate::orientation::exif_app1(6, true));
        with_exif.extend_from_slice(&jpeg[2..]);
        std::fs::write(&path, &with_exif).unwrap();
        assert_eq!(Image::load(&path).unwrap().dimensions(), (100, 50));
        assert_eq!(Image::load_oriented(&path).unwrap().dimensions(), (50, 100));
        let _ = std::fs::remove_file(&path);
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
    fn dimensions_of_reads_only_the_header() {
        let bytes = Image::solid(100, 100, [1, 2, 3])
            .encode(Format::Png)
            .unwrap();
        assert_eq!(Image::dimensions_of(&bytes).unwrap(), (100, 100));
        assert_eq!(Image::format_of(&bytes), Some(Format::Png));
    }
}
