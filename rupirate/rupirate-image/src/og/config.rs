#[cfg(feature = "laravel")]
use laravel::config::Section;

use crate::Format;

/// Configuration for the Open Graph preset.
///
/// With the `laravel` feature, read from the environment when
/// `OgImageServiceProvider`'s
/// `config` hook runs; applications override it in `src/config/`
/// like any other section. Without the framework it is a plain
/// struct with the same defaults. Every `OG_IMAGE_*` environment
/// name and default is unchanged from `rupirate-og-image` 0.3.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "laravel", derive(Section))]
pub struct OgImageConfig {
    /// Default image width in pixels (Open Graph recommends 1200).
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_WIDTH", default = 1200))]
    pub width: u32,
    /// Default image height in pixels (Open Graph recommends 630).
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_HEIGHT", default = 630))]
    pub height: u32,
    /// Default background color as a `#rrggbb` hex string.
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_BACKGROUND", default = "#1a1a2e"))]
    pub background: String,
    /// Default title color as a `#rrggbb` hex string.
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_TITLE_COLOR", default = "#ffffff"))]
    pub title_color: String,
    /// Default subtitle color as a `#rrggbb` hex string.
    #[cfg_attr(
        feature = "laravel",
        env("OG_IMAGE_SUBTITLE_COLOR", default = "#e0e0e0")
    )]
    pub subtitle_color: String,
    /// Path to the TTF font used for PNG rendering. Empty means
    /// auto-detect (DejaVu Sans, bundled with most Linux systems).
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_FONT_PATH", default = ""))]
    pub font_path: String,
    /// Default title font size in pixels.
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_TITLE_SIZE", default = 72.0))]
    pub title_size: f32,
    /// Default subtitle font size in pixels.
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_SUBTITLE_SIZE", default = 36.0))]
    pub subtitle_size: f32,
    /// Default output format: `png`, `jpg` (JPEG), `webp`, or `svg`.
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_FORMAT", default = "png"))]
    pub format: String,
    /// JPEG quality (1-100) used for JPEG output. WebP output is
    /// lossless; PNG and SVG ignore this.
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_QUALITY", default = 90))]
    pub quality: u8,
    /// Directory cached images are written to by `generate_cached` and
    /// served from by the `GET /og-image/{file}` route.
    #[cfg_attr(
        feature = "laravel",
        env("OG_IMAGE_CACHE_PATH", default = "storage/app/og-images")
    )]
    pub cache_path: String,
    /// Serve cached images at `GET /og-image/{file}`. Set to false when
    /// the application serves the files itself or defines its own route.
    #[cfg_attr(feature = "laravel", env("OG_IMAGE_SERVE_ROUTE", default = true))]
    pub serve_route: bool,
}

impl OgImageConfig {
    /// The configured output format, parsed; falls back to PNG on
    /// a bad value instead of failing startup. JPEG folds in
    /// [`OgImageConfig::jpeg_quality`].
    pub fn output_format(&self) -> Format {
        // The preset's allowlist, exactly as `rupirate-og-image`
        // parsed it: lowercase `png`/`jpg`/`jpeg`/`webp`/`svg`
        // only, JPEG folding in the clamped quality, anything
        // else (including `gif`) falling back to PNG. Deliberately
        // not `Format::from_name`, which accepts more formats and
        // spellings than the preset renders.
        match self.format.as_str() {
            "jpg" | "jpeg" => Format::Jpeg {
                quality: self.jpeg_quality(),
            },
            "webp" => Format::WebP,
            "svg" => Format::Svg,
            _ => Format::Png,
        }
    }

    /// JPEG quality clamped to 1-100.
    pub fn jpeg_quality(&self) -> u8 {
        self.quality.clamp(1, 100)
    }
}

#[cfg(not(feature = "laravel"))]
impl Default for OgImageConfig {
    fn default() -> Self {
        Self {
            width: 1200,
            height: 630,
            background: "#1a1a2e".into(),
            title_color: "#ffffff".into(),
            subtitle_color: "#e0e0e0".into(),
            font_path: String::new(),
            title_size: 72.0,
            subtitle_size: 36.0,
            format: "png".into(),
            quality: 90,
            cache_path: "storage/app/og-images".into(),
            serve_route: true,
        }
    }
}
