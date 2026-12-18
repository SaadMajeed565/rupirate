use crate::{Format, Image, ImageConfig, ImageError, Limits, Orientation};

/// Entry point for image work in an app: reads images and encodes them
/// with the app's configured defaults.
///
/// The manager itself is framework-free: build it from an
/// [`ImageConfig`] directly. With the `laravel` feature,
/// `ImageServiceProvider` registers it as a singleton built from the
/// environment-backed config section; a plain install has no
/// provider and no framework dependency.
///
/// ```rust
/// use rupirate_image::ImageManager;
///
/// let manager = ImageManager::new(Default::default());
/// let thumbnail = manager
///     .solid(800, 600, [200, 100, 50])
///     .thumbnail(400, 400);
/// let bytes = manager.encode_default(&thumbnail).unwrap();
/// ```
///
/// Reads go through the configured [`Limits`] (`IMAGE_MAX_WIDTH`,
/// `IMAGE_MAX_HEIGHT`, `IMAGE_MAX_PIXELS`): an over-limit image is
/// rejected before it is decoded. Images the manager creates are
/// clamped to the same limits.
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
    pub fn from_bytes(&self, bytes: impl AsRef<[u8]>) -> Result<Image, ImageError> {
        Image::from_bytes_with_limits(bytes, self.config.limits())
    }

    /// Decode an image from bytes with explicit limits.
    pub fn from_bytes_with_limits(
        &self,
        bytes: impl AsRef<[u8]>,
        limits: Limits,
    ) -> Result<Image, ImageError> {
        Image::from_bytes_with_limits(bytes, limits)
    }

    /// Decode an image from bytes and apply its EXIF orientation, under
    /// the configured limits.
    pub fn from_bytes_oriented(&self, bytes: impl AsRef<[u8]>) -> Result<Image, ImageError> {
        let bytes = bytes.as_ref();
        let image = self.from_bytes(bytes)?;
        Ok(match Orientation::from_bytes(bytes) {
            Some(orientation) => image.orient(orientation),
            None => image,
        })
    }

    /// Decode an image from a file, under the configured limits.
    pub fn open(&self, path: impl AsRef<std::path::Path>) -> Result<Image, ImageError> {
        Image::open_with_limits(path, self.config.limits())
    }

    /// Decode an image from a file with explicit limits.
    pub fn open_with_limits(
        &self,
        path: impl AsRef<std::path::Path>,
        limits: Limits,
    ) -> Result<Image, ImageError> {
        Image::open_with_limits(path, limits)
    }

    /// Decode an image from a file and apply its EXIF orientation,
    /// under the configured limits. Only the first megabyte of the
    /// file is read to find the tag.
    pub fn open_oriented(&self, path: impl AsRef<std::path::Path>) -> Result<Image, ImageError> {
        let path = path.as_ref();
        let image = self.open(path)?;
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

    /// A blank black image, clamped to the configured limits.
    pub fn create(&self, width: u32, height: u32) -> Image {
        Image::new_with_limits(width, height, self.config.limits())
    }

    /// A solid-colour image, clamped to the configured limits.
    pub fn solid(&self, width: u32, height: u32, rgb: [u8; 3]) -> Image {
        Image::solid_with_limits(width, height, rgb, self.config.limits())
    }

    /// Encode an image in the configured default format (with the
    /// configured JPEG quality when that default is JPEG).
    pub fn encode_default(&self, image: &Image) -> Result<Vec<u8>, ImageError> {
        let format = self
            .config
            .parsed_default_format()
            .with_quality(self.config.clamped_jpeg_quality());
        image.encode(format)
    }

    /// Encode an image in an explicit format.
    pub fn encode_as(&self, image: &Image, format: Format) -> Result<Vec<u8>, ImageError> {
        image.encode(format)
    }

    /// Save an image to a file, in the format its extension names
    /// (with the configured JPEG quality for `.jpg`). The write is
    /// atomic, like [`Image::save`].
    pub fn save(&self, image: &Image, path: impl AsRef<std::path::Path>) -> Result<(), ImageError> {
        let path = path.as_ref();
        let format = Format::from_path(path)
            .ok_or_else(|| ImageError::UnsupportedFormat(path.display().to_string()))?;
        let format = format.with_quality(self.config.clamped_jpeg_quality());
        image.save_as(path, format)
    }

    /// Save an image to a file in an explicit format. The write is
    /// atomic, like [`Image::save`].
    pub fn save_as(
        &self,
        image: &Image,
        path: impl AsRef<std::path::Path>,
        format: Format,
    ) -> Result<(), ImageError> {
        image.save_as(path, format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_creates_under_the_configured_limits() {
        let manager = ImageManager::new(ImageConfig {
            max_width: 100,
            max_height: 100,
            max_pixels: 10_000,
            ..Default::default()
        });
        // The old manager ignored the config here and used the crate
        // defaults, so a tight app limit did not bind created images.
        assert_eq!(
            manager.solid(1000, 1000, [0, 0, 0]).dimensions(),
            (100, 100)
        );
        assert_eq!(manager.create(1000, 10).dimensions(), (100, 1));
    }

    #[test]
    fn manager_encode_and_save_use_the_config() {
        let manager = ImageManager::new(ImageConfig {
            default_format: "jpeg".to_string(),
            jpeg_quality: 42,
            ..Default::default()
        });
        let image = manager.solid(40, 30, [200, 30, 30]);
        let bytes = manager.encode_default(&image).unwrap();
        assert_eq!(Format::detect(&bytes), Some(Format::Jpeg { quality: 90 }));
        let bytes = manager.encode_as(&image, Format::Png).unwrap();
        assert_eq!(Format::detect(&bytes), Some(Format::Png));
        let dir =
            std::env::temp_dir().join(format!("rupirate-image-manager-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("photo.jpg");
        manager.save(&image, &path).unwrap();
        assert_eq!(manager.open(&path).unwrap().dimensions(), (40, 30));
        assert!(manager.save(&image, dir.join("photo.avif")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
