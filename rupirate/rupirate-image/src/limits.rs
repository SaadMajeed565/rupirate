use crate::ImageError;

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
/// buffer, checked again on the decoded image (in case a header lied
/// or could not be read), and every operation that grows an image
/// clamps to them.
///
/// The defaults are deliberately generous. Lower them per app through
/// [`crate::ImageConfig`] (`IMAGE_MAX_WIDTH`, `IMAGE_MAX_HEIGHT`,
/// `IMAGE_MAX_PIXELS` — the config is a plain struct without the
/// `laravel` feature and an environment-backed section with it), or
/// per call with [`crate::Image::from_bytes_with_limits`] /
/// [`crate::Image::open_with_limits`]. [`Limits::no_limits`] opts out
/// entirely for trusted input.
///
/// A cap of `0` means no cap for that dimension, everywhere: in a
/// hand-built `Limits`, in the config, and in the environment. The
/// other caps still apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Largest allowed width, in pixels. `0` means no width cap.
    pub max_width: u32,
    /// Largest allowed height, in pixels. `0` means no height cap.
    pub max_height: u32,
    /// Largest allowed pixel count (`width * height`). `0` means no
    /// pixel cap.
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
    /// Limits with the given caps. A cap of `0` means no cap for that
    /// dimension.
    pub fn new(max_width: u32, max_height: u32, max_pixels: u64) -> Self {
        Self {
            max_width,
            max_height,
            max_pixels,
        }
    }

    /// The same limits with a different width cap (`0` removes it).
    pub fn with_max_width(mut self, max_width: u32) -> Self {
        self.max_width = max_width;
        self
    }

    /// The same limits with a different height cap (`0` removes it).
    pub fn with_max_height(mut self, max_height: u32) -> Self {
        self.max_height = max_height;
        self
    }

    /// The same limits with a different pixel cap (`0` removes it).
    pub fn with_max_pixels(mut self, max_pixels: u64) -> Self {
        self.max_pixels = max_pixels;
        self
    }

    /// Removes the dimension and pixel caps. Use only for trusted
    /// input: a hostile file can force an allocation as large as its
    /// header claims, up to the `image` crate's own 512 MiB allocation
    /// cap, which still applies.
    pub fn no_limits() -> Self {
        Self {
            max_width: 0,
            max_height: 0,
            max_pixels: 0,
        }
    }

    /// The width cap with `0` resolved to "no cap".
    fn width_cap(&self) -> u32 {
        if self.max_width == 0 {
            u32::MAX
        } else {
            self.max_width
        }
    }

    /// The height cap with `0` resolved to "no cap".
    fn height_cap(&self) -> u32 {
        if self.max_height == 0 {
            u32::MAX
        } else {
            self.max_height
        }
    }

    /// The pixel cap with `0` resolved to "no cap".
    fn pixel_cap(&self) -> u64 {
        if self.max_pixels == 0 {
            u64::MAX
        } else {
            self.max_pixels
        }
    }

    /// Fail with [`ImageError::TooLarge`] when `width` x `height` is
    /// over any of the limits.
    pub fn check_dimensions(&self, width: u32, height: u32) -> Result<(), ImageError> {
        if width > self.width_cap()
            || height > self.height_cap()
            || width as u64 * height as u64 > self.pixel_cap()
        {
            return Err(ImageError::TooLarge { width, height });
        }
        Ok(())
    }

    /// Shrink `width` x `height` to fit the limits, keeping the aspect
    /// ratio. Dimensions already inside the limits come back unchanged.
    /// The result is at least 1x1 and never over any limit.
    pub fn clamp_dimensions(&self, width: u32, height: u32) -> (u32, u32) {
        let (width, height) = (width.max(1), height.max(1));
        let max_width = self.width_cap();
        let max_height = self.height_cap();
        let max_pixels = self.pixel_cap();
        let mut scale = 1.0f64;
        if width > max_width {
            scale = scale.min(max_width as f64 / width as f64);
        }
        if height > max_height {
            scale = scale.min(max_height as f64 / height as f64);
        }
        let pixels = width as u64 * height as u64;
        if pixels > max_pixels {
            scale = scale.min((max_pixels as f64 / pixels as f64).sqrt());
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
        if width as u64 * height as u64 > max_pixels {
            // Shrink the longer side analytically. A one-pixel-at-a-time
            // loop here is a denial of service on extreme aspect ratios:
            // clamp_dimensions(u32::MAX, 1) under the default pixel cap
            // would iterate hundreds of millions of times.
            if width >= height {
                width = ((max_pixels / height as u64) as u32).max(1);
            } else {
                height = ((max_pixels / width as u64) as u32).max(1);
            }
        }
        (width, height)
    }

    /// The largest border, up to `size`, that can be added on every
    /// side of a `width` x `height` image without passing the limits.
    pub(crate) fn max_border(&self, width: u32, height: u32, size: u32) -> u32 {
        let by_width = (self.width_cap().saturating_sub(width)) / 2;
        let by_height = (self.height_cap().saturating_sub(height)) / 2;
        let mut size = size.min(by_width).min(by_height);
        // The pixel cap can bind before either side cap does; shrink
        // by binary search, since the bordered area grows with size.
        if self
            .check_dimensions(width + size * 2, height + size * 2)
            .is_err()
        {
            let (mut low, mut high) = (0u32, size);
            while low < high {
                let mid = low + (high - low).div_ceil(2);
                if self
                    .check_dimensions(width + mid * 2, height + mid * 2)
                    .is_ok()
                {
                    low = mid;
                } else {
                    high = mid - 1;
                }
            }
            size = low;
        }
        size
    }

    pub(crate) fn to_image_limits(self) -> image::Limits {
        let mut limits = image::Limits::default();
        // An absent cap stays absent: Some(u32::MAX) would still be a
        // strict limit a decoder may refuse as unsupported.
        limits.max_image_width = (self.max_width != 0).then_some(self.max_width);
        limits.max_image_height = (self.max_height != 0).then_some(self.max_height);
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
    fn zero_means_no_cap_everywhere() {
        let limits = Limits::new(0, 100, 0);
        assert!(limits.check_dimensions(u32::MAX, 100).is_ok());
        assert!(limits.check_dimensions(10, 101).is_err());
        assert_eq!(limits.clamp_dimensions(u32::MAX, 100), (u32::MAX, 100));
        assert_eq!(limits.clamp_dimensions(1000, 1000), (100, 100));
        let image_limits = limits.to_image_limits();
        assert_eq!(image_limits.max_image_width, None);
        assert_eq!(image_limits.max_image_height, Some(100));
    }

    #[test]
    fn no_limits_accepts_anything() {
        let limits = Limits::no_limits();
        assert!(limits.check_dimensions(u32::MAX, u32::MAX).is_ok());
        assert_eq!(limits.clamp_dimensions(u32::MAX, 100), (u32::MAX, 100));
        // Builders start from the defaults and replace one cap.
        let limits = Limits::default().with_max_width(4000).with_max_pixels(0);
        assert_eq!(limits.max_width, 4000);
        assert_eq!(limits.max_height, MAX_IMAGE_DIMENSION);
        assert!(limits.check_dimensions(4000, 16_384).is_ok());
    }

    #[test]
    fn clamp_extreme_aspect_ratio_is_not_a_loop() {
        // Regression: the pixel-cap correction used to decrement one
        // pixel at a time, so this call iterated ~555M times.
        let limits = Limits::default();
        assert_eq!(
            limits.clamp_dimensions(u32::MAX, 1),
            (MAX_IMAGE_DIMENSION, 1)
        );
        let no_side_caps = Limits::new(0, 0, 100_000_000);
        assert_eq!(no_side_caps.clamp_dimensions(u32::MAX, 1), (100_000_000, 1));
        assert_eq!(no_side_caps.clamp_dimensions(1, u32::MAX), (1, 100_000_000));
    }

    #[test]
    fn max_border_finds_the_largest_fitting_border() {
        let limits = Limits::default();
        assert_eq!(limits.max_border(100, 100, 10), 10);
        // Width headroom binds: (16384 - 16000) / 2 = 192.
        assert_eq!(limits.max_border(16_000, 100, 10_000), 192);
        // Pixel cap binds: 10000x10000 is already at 100M pixels.
        assert_eq!(limits.max_border(10_000, 10_000, 10), 0);
        // 9990x9990 + 2*5 = 10000x10000 exactly at the cap.
        assert_eq!(limits.max_border(9_990, 9_990, 100), 5);
    }
}
