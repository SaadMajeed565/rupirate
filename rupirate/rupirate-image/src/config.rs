#[cfg(feature = "laravel")]
use laravel::config::Section;

use crate::{Format, Limits};

/// Image defaults for the app.
///
/// With the `laravel` feature this is a Laravel Rust config section,
/// read from the environment when the provider's `config` hook runs.
/// Without the feature it is a plain struct: build it directly, or
/// use [`ImageConfig::default`] for the same defaults the
/// environment would give. A plain install has no framework
/// dependency; the provider needs `features = ["laravel"]`.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "laravel", derive(Section))]
pub struct ImageConfig {
    /// Format used when an operation doesn't name one: `png`,
    /// `jpeg`, `gif`, `webp`, `bmp`, `tiff`, or `ico`. (`svg` and
    /// `avif` name formats the encoder cannot write, so they fall
    /// back to PNG like any unknown value.)
    #[cfg_attr(feature = "laravel", env("IMAGE_DEFAULT_FORMAT", default = "png"))]
    pub default_format: String,

    /// JPEG quality (1–100) used when no quality is given.
    #[cfg_attr(feature = "laravel", env("IMAGE_JPEG_QUALITY", default = 90))]
    pub jpeg_quality: u8,

    /// Largest image side, in pixels, the manager reads. Images over
    /// this are rejected instead of decoded. Lower it on servers that
    /// take untrusted uploads.
    #[cfg_attr(feature = "laravel", env("IMAGE_MAX_WIDTH", default = 16384))]
    pub max_width: u32,

    /// Largest image height, in pixels, the manager reads.
    #[cfg_attr(feature = "laravel", env("IMAGE_MAX_HEIGHT", default = 16384))]
    pub max_height: u32,

    /// Largest pixel count (`width * height`) the manager reads.
    #[cfg_attr(feature = "laravel", env("IMAGE_MAX_PIXELS", default = 100000000))]
    pub max_pixels: u64,
}

/// The same defaults the `laravel` feature's `Section` derive reads
/// from the environment, for framework-free use. With the feature
/// on, the derive provides `Default` instead, so this impl is gated
/// off to avoid a conflict.
#[cfg(not(feature = "laravel"))]
impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            default_format: "png".to_string(),
            jpeg_quality: 90,
            max_width: 16_384,
            max_height: 16_384,
            max_pixels: 100_000_000,
        }
    }
}

impl ImageConfig {
    /// The default format, parsed; falls back to PNG on a bad value.
    /// Named `parsed_` because the raw `default_format` field is the
    /// unparsed string from the environment.
    pub fn parsed_default_format(&self) -> Format {
        self.try_default_format().unwrap_or(Format::Png)
    }

    /// The default format, parsed, or `None` when the configured
    /// value names no known format. Use it to validate config at
    /// startup instead of silently falling back to PNG.
    pub fn try_default_format(&self) -> Option<Format> {
        Format::from_name(&self.default_format).filter(|format| format.is_encodable())
    }

    /// JPEG quality clamped to 1–100. Named `clamped_` because the
    /// raw `jpeg_quality` field is the unclamped environment value.
    pub fn clamped_jpeg_quality(&self) -> u8 {
        self.jpeg_quality.clamp(1, 100)
    }

    /// The decode limits this config describes. A value of 0 means no
    /// limit for that side, so an explicit `0` in the environment turns
    /// that cap off; the pixel cap still applies unless it is 0 too.
    pub fn limits(&self) -> Limits {
        Limits::new(self.max_width, self.max_height, self.max_pixels)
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
    fn parsed_accessors_and_validation() {
        let config = ImageConfig {
            default_format: "jpeg".to_string(),
            jpeg_quality: 0,
            ..Default::default()
        };
        assert_eq!(config.parsed_default_format(), Format::Jpeg { quality: 90 });
        assert_eq!(config.clamped_jpeg_quality(), 1);
        let bad = ImageConfig {
            default_format: "avif".to_string(),
            ..Default::default()
        };
        assert_eq!(bad.try_default_format(), None);
        assert_eq!(bad.parsed_default_format(), Format::Png);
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
        assert_eq!(limits.max_width, 0);
        assert_eq!(limits.max_height, 100);
        assert_eq!(limits.max_pixels, 0);
        // 0 means no cap, so a huge width still passes.
        assert!(limits.check_dimensions(u32::MAX, 100).is_ok());
    }
}
