use laravel::config::Section;

use crate::{Format, Limits};

/// Image defaults for the app.
#[derive(Clone, Debug, Section)]
pub struct ImageConfig {
    /// Format used when an operation doesn't name one: `png`, `jpeg`,
    /// `gif`, `webp`, `bmp`, `tiff` or `ico`.
    #[env("IMAGE_DEFAULT_FORMAT", default = "png")]
    pub default_format: String,

    /// JPEG quality (1–100) used when no quality is given.
    #[env("IMAGE_JPEG_QUALITY", default = 90)]
    pub jpeg_quality: u8,

    /// Largest image side, in pixels, the manager reads. Images over
    /// this are rejected instead of decoded. Lower it on servers that
    /// take untrusted uploads.
    #[env("IMAGE_MAX_WIDTH", default = 16384)]
    pub max_width: u32,

    /// Largest image height, in pixels, the manager reads.
    #[env("IMAGE_MAX_HEIGHT", default = 16384)]
    pub max_height: u32,

    /// Largest pixel count (`width * height`) the manager reads.
    #[env("IMAGE_MAX_PIXELS", default = 100000000)]
    pub max_pixels: u64,
}

impl ImageConfig {
    /// The default format, parsed; falls back to PNG on a bad value.
    pub fn default_format(&self) -> Format {
        Format::from_name(&self.default_format).unwrap_or(Format::Png)
    }

    /// JPEG quality clamped to 1–100.
    pub fn jpeg_quality(&self) -> u8 {
        self.jpeg_quality.clamp(1, 100)
    }

    /// The decode limits this config describes. A value of 0 means no
    /// limit for that side, so an explicit `0` in the environment turns
    /// that cap off; the pixel cap still applies unless it is 0 too.
    pub fn limits(&self) -> Limits {
        Limits {
            max_width: if self.max_width == 0 {
                u32::MAX
            } else {
                self.max_width
            },
            max_height: if self.max_height == 0 {
                u32::MAX
            } else {
                self.max_height
            },
            max_pixels: if self.max_pixels == 0 {
                u64::MAX
            } else {
                self.max_pixels
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_crate_limits() {
        // The env defaults above and Limits::default must stay in step.
        assert_eq!(ImageConfig::default().limits(), Limits::default());
    }

    #[test]
    fn zero_turns_a_cap_off() {
        let config = ImageConfig {
            max_width: 0,
            max_height: 100,
            max_pixels: 0,
            ..Default::default()
        };
        let limits = config.limits();
        assert_eq!(limits.max_width, u32::MAX);
        assert_eq!(limits.max_height, 100);
        assert_eq!(limits.max_pixels, u64::MAX);
    }
}
