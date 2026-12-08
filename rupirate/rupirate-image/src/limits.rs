use image::{ImageError, ImageResult};

/// The largest side, in pixels, an image may have when it is read or
/// created through this crate's default limits. 16384 covers every
/// camera sensor and print size a web app normally handles.
pub const MAX_IMAGE_DIMENSION: u32 = 16_384;

/// The largest pixel count an image may have when it is read or created
/// through this crate's default limits. 100 megapixels covers medium
/// format cameras; a 16000x8000 RGBA bomb is 128 megapixels and is
/// rejected.
pub const MAX_IMAGE_PIXELS: u64 = 100_000_000;

/// Guards against decompression bombs: a tiny file that decodes to a
/// huge image. The `image` crate on its own only caps total allocations
/// at 512 MiB and sets no width, height, or pixel limit, so a small
/// compressed file can force a ~500 MB decode. These limits are checked
/// against the image header *before* any decoder allocates a pixel
/// buffer, and every operation that grows an image clamps to them.
///
/// The defaults are deliberately generous. Lower them per app through
/// [`crate::ImageConfig`] (`IMAGE_MAX_WIDTH`, `IMAGE_MAX_HEIGHT`,
/// `IMAGE_MAX_PIXELS`), or per call with
/// [`crate::Image::read_with_limits`]. [`Limits::no_limits`] opts out
/// entirely for trusted input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Largest allowed width, in pixels.
    pub max_width: u32,
    /// Largest allowed height, in pixels.
    pub max_height: u32,
    /// Largest allowed pixel count (`width * height`).
    pub max_pixels: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_width: MAX_IMAGE_DIMENSION,
            max_height: MAX_IMAGE_DIMENSION,
            max_pixels: MAX_IMAGE_PIXELS,
        }
    }
}

impl Limits {
    /// Removes the dimension and pixel caps. Use only for trusted
    /// input: a hostile file can force an allocation as large as its
    /// header claims, up to the `image` crate's own 512 MiB allocation
    /// cap, which still applies.
    pub fn no_limits() -> Self {
        Self {
            max_width: u32::MAX,
            max_height: u32::MAX,
            max_pixels: u64::MAX,
        }
    }

    /// Fail when `width` x `height` is over any of the limits.
    pub fn check_dimensions(&self, width: u32, height: u32) -> ImageResult<()> {
        if width > self.max_width
            || height > self.max_height
            || width as u64 * height as u64 > self.max_pixels
        {
            return Err(ImageError::Limits(image::error::LimitError::from_kind(
                image::error::LimitErrorKind::DimensionError,
            )));
        }
        Ok(())
    }

    /// Shrink `width` x `height` to fit the limits, keeping the aspect
    /// ratio. Dimensions already inside the limits come back unchanged.
    /// The result is at least 1x1 and never over any limit.
    pub fn clamp_dimensions(&self, width: u32, height: u32) -> (u32, u32) {
        let (width, height) = (width.max(1), height.max(1));
        // A hand-built zero cap means "nothing fits"; treat it as 1 so
        // the result stays a usable image.
        let max_width = self.max_width.max(1);
        let max_height = self.max_height.max(1);
        let mut scale = 1.0f64;
        if width > max_width {
            scale = scale.min(max_width as f64 / width as f64);
        }
        if height > max_height {
            scale = scale.min(max_height as f64 / height as f64);
        }
        let pixels = width as u64 * height as u64;
        if pixels > self.max_pixels {
            scale = scale.min((self.max_pixels as f64 / pixels as f64).sqrt());
        }
        if scale >= 1.0 {
            return (width, height);
        }
        // Round rather than floor: a true value of 16384.0 must not
        // become 16383 through float error. The guards below then
        // restore the exact invariants.
        let mut width = ((width as f64 * scale).round() as u32).max(1);
        let mut height = ((height as f64 * scale).round() as u32).max(1);
        width = width.min(max_width);
        height = height.min(max_height);
        while width as u64 * height as u64 > self.max_pixels {
            if width == 1 && height == 1 {
                break;
            }
            if width >= height {
                width = width.saturating_sub(1).max(1);
            } else {
                height = height.saturating_sub(1).max(1);
            }
        }
        (width, height)
    }

    pub(crate) fn to_image_limits(self) -> image::Limits {
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(self.max_width);
        limits.max_image_height = Some(self.max_height);
        // The image crate's own allocation cap stays on as a second
        // layer, so a decoder that ignores the dimension limits
        // still cannot allocate without bound.
        limits.max_alloc = Some(512 * 1024 * 1024);
        limits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_reject_a_bomb_and_accept_a_photo() {
        let limits = Limits::default();
        assert!(limits.check_dimensions(16_000, 8_000).is_err());
        assert!(limits.check_dimensions(8_000, 6_000).is_ok());
        assert!(limits.check_dimensions(16_384, 6_103).is_ok());
        assert!(limits.check_dimensions(16_385, 10).is_err());
    }

    #[test]
    fn clamp_keeps_aspect_ratio() {
        let limits = Limits::default();
        assert_eq!(limits.clamp_dimensions(800, 600), (800, 600));
        assert_eq!(limits.clamp_dimensions(32_768, 100), (16_384, 50));
        assert_eq!(limits.clamp_dimensions(100, 32_768), (50, 16_384));
        // 20000x20000 is 400M pixels; the pixel cap shrinks it to 100M.
        assert_eq!(limits.clamp_dimensions(20_000, 20_000), (10_000, 10_000));
        assert_eq!(limits.clamp_dimensions(0, 0), (1, 1));
        // Saturating inputs land on the pixel cap, square.
        assert_eq!(
            limits.clamp_dimensions(u32::MAX, u32::MAX),
            (10_000, 10_000)
        );
    }

    #[test]
    fn no_limits_accepts_anything() {
        let limits = Limits::no_limits();
        assert!(limits.check_dimensions(u32::MAX, u32::MAX).is_ok());
        assert_eq!(limits.clamp_dimensions(u32::MAX, 100), (u32::MAX, 100));
    }
}
