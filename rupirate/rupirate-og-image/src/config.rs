use laravel::config::Section;

use crate::og_image::OutputFormat;

/// Configuration for the og-image package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct OgImageConfig {
    /// Default image width in pixels (Open Graph recommends 1200).
    #[env("OG_IMAGE_WIDTH", default = 1200)]
    pub width: u32,
    /// Default image height in pixels (Open Graph recommends 630).
    #[env("OG_IMAGE_HEIGHT", default = 630)]
    pub height: u32,
    /// Default background color as a `#rrggbb` hex string.
    #[env("OG_IMAGE_BACKGROUND", default = "#1a1a2e")]
    pub background: String,
    /// Default title color as a `#rrggbb` hex string.
    #[env("OG_IMAGE_TITLE_COLOR", default = "#ffffff")]
    pub title_color: String,
    /// Default subtitle color as a `#rrggbb` hex string.
    #[env("OG_IMAGE_SUBTITLE_COLOR", default = "#e0e0e0")]
    pub subtitle_color: String,
    /// Path to the TTF font used for PNG rendering. Empty means
    /// auto-detect (DejaVu Sans, bundled with most Linux systems).
    #[env("OG_IMAGE_FONT_PATH", default = "")]
    pub font_path: String,
    /// Default title font size in pixels.
    #[env("OG_IMAGE_TITLE_SIZE", default = 72.0)]
    pub title_size: f32,
    /// Default subtitle font size in pixels.
    #[env("OG_IMAGE_SUBTITLE_SIZE", default = 36.0)]
    pub subtitle_size: f32,
    /// Default output format: `png`, `jpg` (JPEG), `webp`, or `svg`.
    #[env("OG_IMAGE_FORMAT", default = "png")]
    pub format: String,
    /// JPEG quality (1-100) used for JPEG output. WebP output is
    /// lossless; PNG and SVG ignore this.
    #[env("OG_IMAGE_QUALITY", default = 90)]
    pub quality: u8,
    /// Directory cached images are written to by `generate_cached` and
    /// served from by the `GET /og-image/{file}` route.
    #[env("OG_IMAGE_CACHE_PATH", default = "storage/app/og-images")]
    pub cache_path: String,
    /// Serve cached images at `GET /og-image/{file}`. Set to false when
    /// the application serves the files itself or defines its own route.
    #[env("OG_IMAGE_SERVE_ROUTE", default = true)]
    pub serve_route: bool,
}

impl OgImageConfig {
    /// The configured output format, parsed; falls back to PNG on a bad
    /// value instead of failing startup.
    pub fn output_format(&self) -> OutputFormat {
        OutputFormat::from_name(&self.format).unwrap_or(OutputFormat::Png)
    }

    /// JPEG quality clamped to 1-100.
    pub fn jpeg_quality(&self) -> u8 {
        self.quality.clamp(1, 100)
    }
}
