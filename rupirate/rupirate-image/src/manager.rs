use image::ImageResult;

use crate::{Format, Image, ImageConfig, Limits};

/// Entry point for image work in an app: reads images and encodes them
/// with the app's configured defaults.
///
/// ```rust
/// use rupirate_image::ImageManager;
///
/// let manager = ImageManager::new(Default::default());
/// let thumbnail = manager
///     .solid(800, 600, [200, 100, 50])
///     .thumbnail(400, 400);
/// let bytes = manager.encode(&thumbnail, None).unwrap();
/// ```
///
/// Reads go through the configured [`Limits`] (`IMAGE_MAX_WIDTH`,
/// `IMAGE_MAX_HEIGHT`, `IMAGE_MAX_PIXELS`): an over-limit image is
/// rejected before it is decoded.
#[derive(Clone, Debug)]
pub struct ImageManager {
    config: ImageConfig,
}

impl ImageManager {
    pub fn new(config: ImageConfig) -> Self {
        Self { config }
    }

    /// The config this manager was built with.
    pub fn config(&self) -> &ImageConfig {
        &self.config
    }

    /// The decode limits from the config.
    pub fn limits(&self) -> Limits {
        self.config.limits()
    }

    /// Decode an image from bytes, under the configured limits.
    pub fn read(&self, bytes: impl AsRef<[u8]>) -> ImageResult<Image> {
        Image::read_with_limits(bytes, self.config.limits())
    }

    /// Decode an image from bytes with explicit limits.
    pub fn read_with_limits(&self, bytes: impl AsRef<[u8]>, limits: Limits) -> ImageResult<Image> {
        Image::read_with_limits(bytes, limits)
    }

    /// Decode an image from bytes and apply its EXIF orientation, under
    /// the configured limits.
    pub fn read_oriented(&self, bytes: impl AsRef<[u8]>) -> ImageResult<Image> {
        let bytes = bytes.as_ref();
        let image = self.read(bytes)?;
        Ok(image.apply_orientation(Image::exif_orientation(bytes).unwrap_or(1)))
    }

    /// Decode an image from a file, under the configured limits.
    pub fn open(&self, path: impl AsRef<std::path::Path>) -> ImageResult<Image> {
        Image::open_with_limits(path, self.config.limits())
    }

    /// Decode an image from a file with explicit limits.
    pub fn open_with_limits(
        &self,
        path: impl AsRef<std::path::Path>,
        limits: Limits,
    ) -> ImageResult<Image> {
        Image::open_with_limits(path, limits)
    }

    /// Decode an image from a file and apply its EXIF orientation,
    /// under the configured limits.
    pub fn open_oriented(&self, path: impl AsRef<std::path::Path>) -> ImageResult<Image> {
        let bytes = std::fs::read(path.as_ref()).map_err(image::ImageError::IoError)?;
        self.read_oriented(bytes)
    }

    /// A blank black image.
    pub fn create(&self, width: u32, height: u32) -> Image {
        Image::new(width, height)
    }

    /// A solid-colour image.
    pub fn solid(&self, width: u32, height: u32, rgb: [u8; 3]) -> Image {
        Image::solid(width, height, rgb)
    }

    /// Encode an image. With no format, the configured default is used
    /// (and the configured JPEG quality when that default is JPEG).
    pub fn encode(&self, image: &Image, format: Option<Format>) -> ImageResult<Vec<u8>> {
        let format = match format {
            Some(format) => format,
            None => self
                .config
                .default_format()
                .with_quality(self.config.jpeg_quality()),
        };
        image.encode(format)
    }
}
