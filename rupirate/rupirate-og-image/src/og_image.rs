use std::io::Cursor;
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use image::{ImageBuffer, Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::config::OgImageConfig;

/// Hard cap on canvas size so a hostile config cannot OOM the process.
const MAX_DIMENSION: u32 = 4_096;

/// Caps when decoding an untrusted background image file.
const MAX_BG_DIMENSION: u32 = 8_192;
const MAX_BG_DECODE_BYTES: u64 = 64 * 1024 * 1024;

/// Title/subtitle length cap — huge strings blow up SVG/PNG work and memory.
const MAX_TEXT_LEN: usize = 4_096;

/// Font files larger than this are not read (crafted TTF DoS).
const MAX_FONT_BYTES: usize = 16 * 1024 * 1024;

/// Errors the OG image renderer can return.
#[derive(Debug, thiserror::Error)]
pub enum OgImageError {
    #[error("invalid color {0:?}: expected #rrggbb or #rgb")]
    InvalidColor(String),
    #[error("no usable font found; set OG_IMAGE_FONT_PATH to a .ttf file")]
    FontNotFound,
    #[error("font file is not a valid TrueType/OpenType font")]
    InvalidFont,
    #[error("font file {0:?} could not be read: {1}")]
    FontUnreadable(PathBuf, String),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid path: {0}")]
    InvalidPath(String),
    #[error("title or subtitle exceeds the {0} character limit")]
    TextTooLong(usize),
    #[error("background image could not be decoded")]
    BackgroundImageUnreadable,
    #[error("font file exceeds the {0} byte size limit")]
    FontTooLarge(usize),
    #[error("invalid format {0:?}: expected png, jpg, webp, or svg")]
    InvalidFormat(String),
    #[error("invalid alignment {0:?}: expected left, center, or right")]
    InvalidAlign(String),
    #[error("invalid cache entry: {0}")]
    InvalidCacheEntry(String),
}

/// Output format for a rendered OG image.
///
/// Upstream renders JPEG by default; this crate defaults to PNG (the
/// lossless choice) and lets the builder or config pick JPEG or WebP.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputFormat {
    /// Lossless, the default.
    #[default]
    Png,
    /// Lossy, upstream's default; honors [`OgImage::quality`].
    Jpeg,
    /// Lossless (the `image` crate's WebP encoder has no lossy mode).
    WebP,
    /// Vector text, no font file needed.
    Svg,
}

impl OutputFormat {
    /// Parse `png`, `jpg`/`jpeg`, `webp`, or `svg` (case-insensitive).
    /// Also used for file extensions, so `jpg` maps to JPEG.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::WebP),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }

    /// The file extension for this format (`jpg` for JPEG).
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::WebP => "webp",
            Self::Svg => "svg",
        }
    }

    /// The `Content-Type` for this format.
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::WebP => "image/webp",
            Self::Svg => "image/svg+xml",
        }
    }

    /// True only for SVG: the only format that needs no font file.
    pub fn is_vector(self) -> bool {
        matches!(self, Self::Svg)
    }
}

/// Horizontal text alignment inside the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Left,
    /// The default: text centered on the canvas.
    #[default]
    Center,
    Right,
}

impl Align {
    /// Parse `left`, `center`, or `right` (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "center" | "centre" => Some(Self::Center),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

/// The serializable form of an [`OgImage`], written next to a cached image
/// as `<hash>.json` so the `GET /og-image/{file}` route can regenerate a
/// missing image from the same inputs that produced it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OgImageSpec {
    pub title: String,
    pub subtitle: Option<String>,
    pub width: u32,
    pub height: u32,
    pub background: String,
    pub title_color: String,
    pub subtitle_color: String,
    pub font_path: Option<String>,
    pub title_size: f32,
    pub subtitle_size: f32,
    pub background_image: Option<String>,
    pub format: OutputFormat,
    pub quality: u8,
    pub align: Align,
    pub padding: u32,
}

/// Renders Open Graph images: a 1200×630 (by default) image with a title
/// and an optional subtitle, over a solid color or a background image.
///
/// The builder mirrors Spatie's `spatie/laravel-og-image` fluent API:
///
/// ```ignore
/// let png = OgImage::new()
///     .title("How Counting Started")
///     .subtitle("A story in six minutes")
///     .background("#1a1a2e")
///     .render_png()?;
/// ```
///
/// Upstream renders arbitrary Blade HTML through a headless browser. This
/// crate renders natively instead (no Chrome or Node.js needed): title and
/// subtitle text over a color or background image, as PNG, JPEG, WebP, or
/// SVG. Apps that need an HTML screenshot can use `rupirate-browsershot`
/// directly and serve the result with [`OgImage::meta_tags_for`].
#[derive(Clone, Debug)]
pub struct OgImage {
    title: String,
    subtitle: Option<String>,
    width: u32,
    height: u32,
    background: Rgb<u8>,
    title_color: Rgb<u8>,
    subtitle_color: Rgb<u8>,
    font_path: Option<PathBuf>,
    title_size: f32,
    subtitle_size: f32,
    background_image: Option<PathBuf>,
    format: OutputFormat,
    quality: u8,
    align: Align,
    padding: u32,
}

impl Default for OgImage {
    fn default() -> Self {
        Self::new()
    }
}

impl OgImage {
    /// A new image with the package defaults (1200×630, dark background).
    pub fn new() -> Self {
        Self {
            title: String::new(),
            subtitle: None,
            width: 1200,
            height: 630,
            background: Rgb([0x1a, 0x1a, 0x2e]),
            title_color: Rgb([0xff, 0xff, 0xff]),
            subtitle_color: Rgb([0xe0, 0xe0, 0xe0]),
            font_path: None,
            title_size: 72.0,
            subtitle_size: 36.0,
            background_image: None,
            format: OutputFormat::Png,
            quality: 90,
            align: Align::Center,
            padding: 96,
        }
    }

    /// Alias for [`OgImage::new`], matching the upstream `OgImage::make()`
    /// entry point.
    pub fn make() -> Self {
        Self::new()
    }

    /// Build from the package config section (bad color values fall back
    /// to the defaults instead of failing startup).
    pub fn from_config(config: &OgImageConfig) -> Self {
        let mut og = Self::new();
        og.width = config.width.clamp(1, MAX_DIMENSION);
        og.height = config.height.clamp(1, MAX_DIMENSION);
        og.background = parse_hex_color(&config.background).unwrap_or(Rgb([0x1a, 0x1a, 0x2e]));
        og.title_color = parse_hex_color(&config.title_color).unwrap_or(Rgb([0xff, 0xff, 0xff]));
        og.subtitle_color =
            parse_hex_color(&config.subtitle_color).unwrap_or(Rgb([0xe0, 0xe0, 0xe0]));
        if !config.font_path.is_empty() {
            let path = PathBuf::from(&config.font_path);
            if validate_user_path(&path).is_ok() {
                og.font_path = Some(path);
            }
        }
        og.title_size = sanitize_font_size(config.title_size);
        og.subtitle_size = sanitize_font_size(config.subtitle_size);
        og.format = config.output_format();
        og.quality = config.jpeg_quality();
        og
    }

    /// Rebuild from a cached [`OgImageSpec`]. Paths in the spec are
    /// validated the same way as builder paths, so a tampered cache file
    /// cannot smuggle a `..` path into a render.
    pub fn from_spec(spec: &OgImageSpec) -> Result<Self, OgImageError> {
        let mut og = Self::new();
        og.title = spec.title.clone();
        og.subtitle = spec.subtitle.clone();
        og.width = spec.width.clamp(1, MAX_DIMENSION);
        og.height = spec.height.clamp(1, MAX_DIMENSION);
        og.background = parse_hex_color(&spec.background)?;
        og.title_color = parse_hex_color(&spec.title_color)?;
        og.subtitle_color = parse_hex_color(&spec.subtitle_color)?;
        if let Some(font_path) = &spec.font_path {
            let path = PathBuf::from(font_path);
            validate_user_path(&path)?;
            og.font_path = Some(path);
        }
        og.title_size = sanitize_font_size(spec.title_size);
        og.subtitle_size = sanitize_font_size(spec.subtitle_size);
        if let Some(bg) = &spec.background_image {
            let path = PathBuf::from(bg);
            validate_user_path(&path)?;
            og.background_image = Some(path);
        }
        og.format = spec.format;
        og.quality = spec.quality.clamp(1, 100);
        og.align = spec.align;
        og.padding = spec.padding;
        Ok(og)
    }

    /// The serializable form of this image, for the cache.
    pub fn spec(&self) -> OgImageSpec {
        OgImageSpec {
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            width: self.width,
            height: self.height,
            background: rgb_to_hex(self.background),
            title_color: rgb_to_hex(self.title_color),
            subtitle_color: rgb_to_hex(self.subtitle_color),
            font_path: self
                .font_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            title_size: self.title_size,
            subtitle_size: self.subtitle_size,
            background_image: self
                .background_image
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            format: self.format,
            quality: self.quality,
            align: self.align,
            padding: self.padding,
        }
    }

    /// The title text drawn on the image.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// The subtitle drawn under the title.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Alias for [`OgImage::subtitle`]: upstream calls this text the
    /// description.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.subtitle = Some(description.into());
        self
    }

    /// Image width in pixels (clamped to 1..=4096).
    pub fn width(mut self, width: u32) -> Self {
        self.width = width.clamp(1, MAX_DIMENSION);
        self
    }

    /// Image height in pixels (clamped to 1..=4096).
    pub fn height(mut self, height: u32) -> Self {
        self.height = height.clamp(1, MAX_DIMENSION);
        self
    }

    /// Width and height together, like the upstream `size(1200, 630)`.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.width = width.clamp(1, MAX_DIMENSION);
        self.height = height.clamp(1, MAX_DIMENSION);
        self
    }

    /// Background color as `#rrggbb` (or `#rgb`).
    pub fn background(mut self, color: &str) -> Result<Self, OgImageError> {
        self.background = parse_hex_color(color)?;
        Ok(self)
    }

    /// Title color as `#rrggbb` (or `#rgb`).
    pub fn title_color(mut self, color: &str) -> Result<Self, OgImageError> {
        self.title_color = parse_hex_color(color)?;
        Ok(self)
    }

    /// Subtitle color as `#rrggbb` (or `#rgb`).
    pub fn subtitle_color(mut self, color: &str) -> Result<Self, OgImageError> {
        self.subtitle_color = parse_hex_color(color)?;
        Ok(self)
    }

    /// Path to the TTF font used for PNG rendering.
    pub fn font(mut self, path: impl Into<PathBuf>) -> Self {
        self.font_path = Some(path.into());
        self
    }

    /// Title font size in pixels (clamped to 8-512).
    pub fn title_size(mut self, size: f32) -> Self {
        self.title_size = sanitize_font_size(size);
        self
    }

    /// Subtitle font size in pixels (clamped to 8-512).
    pub fn subtitle_size(mut self, size: f32) -> Self {
        self.subtitle_size = sanitize_font_size(size);
        self
    }

    /// A background image, cover-fitted to the canvas and darkened so the
    /// title stays readable.
    pub fn background_image(mut self, path: impl Into<PathBuf>) -> Self {
        self.background_image = Some(path.into());
        self
    }

    /// Output format for [`OgImage::render`] and [`OgImage::save`] when
    /// the file extension does not name one.
    pub fn format(mut self, format: OutputFormat) -> Self {
        self.format = format;
        self
    }

    /// Output format by name (`png`, `jpg`, `webp`, `svg`).
    pub fn format_name(mut self, name: &str) -> Result<Self, OgImageError> {
        self.format = OutputFormat::from_name(name)
            .ok_or_else(|| OgImageError::InvalidFormat(name.to_string()))?;
        Ok(self)
    }

    /// JPEG quality, 1-100 (clamped). Only JPEG output uses it; WebP is
    /// lossless and PNG/SVG ignore it.
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = quality.clamp(1, 100);
        self
    }

    /// Horizontal text alignment: left, center (the default), or right.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Horizontal text alignment by name (`left`, `center`, `right`).
    pub fn align_name(mut self, name: &str) -> Result<Self, OgImageError> {
        self.align =
            Align::from_name(name).ok_or_else(|| OgImageError::InvalidAlign(name.to_string()))?;
        Ok(self)
    }

    /// Horizontal padding in pixels between the text and the canvas edge
    /// (default 96). Text wraps inside `width - 2 * padding`.
    pub fn padding(mut self, padding: u32) -> Self {
        self.padding = padding;
        self
    }

    /// The title this image will render.
    pub fn get_title(&self) -> &str {
        &self.title
    }

    /// The subtitle, if one was set.
    pub fn get_subtitle(&self) -> Option<&str> {
        self.subtitle.as_deref()
    }

    /// Image width in pixels.
    pub fn get_width(&self) -> u32 {
        self.width
    }

    /// Image height in pixels.
    pub fn get_height(&self) -> u32 {
        self.height
    }

    /// The configured output format.
    pub fn get_format(&self) -> OutputFormat {
        self.format
    }

    /// The configured JPEG quality (1-100).
    pub fn get_quality(&self) -> u8 {
        self.quality
    }

    /// The configured text alignment.
    pub fn get_align(&self) -> Align {
        self.align
    }

    /// Render the image in the configured [`OutputFormat`] (PNG by
    /// default, SVG as text, JPEG/WebP as bytes).
    pub fn render(&self) -> Result<Vec<u8>, OgImageError> {
        self.render_as(self.format)
    }

    /// Render the image in the given format, ignoring the configured one.
    pub fn render_as(&self, format: OutputFormat) -> Result<Vec<u8>, OgImageError> {
        match format {
            OutputFormat::Svg => Ok(self.to_svg()?.into_bytes()),
            format => self.render_raster(format),
        }
    }

    /// Render the image as SVG text. Always available — needs no font file.
    /// A background image, when set, is embedded as a base64 PNG data URI.
    pub fn to_svg(&self) -> Result<String, OgImageError> {
        validate_text(&self.title, self.subtitle.as_deref())?;
        let inner = self.inner_width();
        let title_lines = wrap_text_chars(&self.title, inner, self.title_size);
        let subtitle_lines = self
            .subtitle
            .as_deref()
            .map(|s| wrap_text_chars(s, inner, self.subtitle_size))
            .unwrap_or_default();

        let title_height = title_lines.len() as f32 * self.title_size * 1.2;
        let subtitle_height = subtitle_lines.len() as f32 * self.subtitle_size * 1.2;
        let gap = if subtitle_lines.is_empty() { 0.0 } else { 28.0 };
        let block_height = title_height + gap + subtitle_height;
        let mut y = (self.height as f32 - block_height) / 2.0 + self.title_size;

        let (text_x, anchor) = match self.align {
            Align::Left => (self.padding.to_string(), "start"),
            Align::Center => ((self.width / 2).to_string(), "middle"),
            Align::Right => (self.width.saturating_sub(self.padding).to_string(), "end"),
        };

        let mut out = String::new();
        out.push_str(&format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
            self.width, self.height, self.width, self.height
        ));
        out.push_str(&format!(
            "<rect width=\"{}\" height=\"{}\" fill=\"{}\"/>\n",
            self.width,
            self.height,
            rgb_to_hex(self.background)
        ));
        if let Some(uri) = self.background_data_uri()? {
            out.push_str(&format!(
                "<image href=\"{}\" width=\"{}\" height=\"{}\"/>\n",
                uri, self.width, self.height
            ));
        }
        for line in &title_lines {
            out.push_str(&format!(
                "<text x=\"{}\" y=\"{:.0}\" text-anchor=\"{}\" font-family=\"sans-serif\" font-size=\"{:.0}\" font-weight=\"bold\" fill=\"{}\">{}</text>\n",
                text_x,
                y,
                anchor,
                self.title_size,
                rgb_to_hex(self.title_color),
                escape_xml(line),
            ));
            y += self.title_size * 1.2;
        }
        y += gap;
        for line in &subtitle_lines {
            out.push_str(&format!(
                "<text x=\"{}\" y=\"{:.0}\" text-anchor=\"{}\" font-family=\"sans-serif\" font-size=\"{:.0}\" fill=\"{}\">{}</text>\n",
                text_x,
                y,
                anchor,
                self.subtitle_size,
                rgb_to_hex(self.subtitle_color),
                escape_xml(line),
            ));
            y += self.subtitle_size * 1.2;
        }
        out.push_str("</svg>\n");
        Ok(out)
    }

    /// Render the image as PNG bytes (1200×630 by default).
    ///
    /// Needs a TrueType font: the configured path, or one of the usual
    /// system locations (DejaVu Sans on Linux).
    pub fn render_png(&self) -> Result<Vec<u8>, OgImageError> {
        self.render_raster(OutputFormat::Png)
    }

    /// Render the image as JPEG bytes at the configured quality.
    /// Needs a TrueType font, like [`OgImage::render_png`].
    pub fn render_jpeg(&self) -> Result<Vec<u8>, OgImageError> {
        self.render_raster(OutputFormat::Jpeg)
    }

    /// Render the image as lossless WebP bytes.
    /// Needs a TrueType font, like [`OgImage::render_png`].
    pub fn render_webp(&self) -> Result<Vec<u8>, OgImageError> {
        self.render_raster(OutputFormat::WebP)
    }

    /// Render and write the image to `path`. A recognized extension
    /// (`.png`, `.jpg`/`.jpeg`, `.webp`, `.svg`) picks the format;
    /// anything else uses the configured format. Parent directories are
    /// created. Returns the path written.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<PathBuf, OgImageError> {
        let path = path.as_ref().to_path_buf();
        let format = path
            .extension()
            .and_then(|ext| ext.to_str())
            .and_then(OutputFormat::from_name)
            .unwrap_or(self.format);
        let bytes = self.render_as(format)?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(&path, bytes)?;
        Ok(path)
    }

    /// SHA-256 hex of every input that affects the rendered bytes: title,
    /// subtitle, dimensions, colors, sizes, font path, alignment, padding,
    /// format, quality, and the background image's content hash when the
    /// file can be read (its path otherwise). Two images with the same key
    /// render the same bytes, so the key is safe as a cache filename.
    pub fn cache_key(&self) -> String {
        let mut hasher = sha2::Sha256::new();
        let spec = self.spec();
        let json = serde_json::to_string(&spec).unwrap_or_default();
        hasher.update(json.as_bytes());
        if let Some(bg) = &self.background_image {
            match std::fs::read(bg) {
                Ok(bytes) => hasher.update(sha2::Sha256::digest(bytes)),
                Err(_) => hasher.update(bg.to_string_lossy().as_bytes()),
            }
        }
        hex_encode(&hasher.finalize())
    }

    /// The cache filename for this image: `<sha256>.<ext>`.
    pub fn cache_file_name(&self) -> String {
        format!("{}.{}", self.cache_key(), self.format.extension())
    }

    /// Render into `dir` under the cache filename, unless that file already
    /// exists, and return the path. The spec JSON (`<hash>.json`) is written
    /// first so the `GET /og-image/{file}` route can regenerate a deleted
    /// image from the same inputs. A failed render removes the spec again
    /// instead of leaving a cache entry that can never render.
    pub fn generate_cached(&self, dir: impl AsRef<Path>) -> Result<PathBuf, OgImageError> {
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir)?;
        let file_name = self.cache_file_name();
        let path = dir.join(&file_name);
        if path.is_file() {
            return Ok(path);
        }
        let spec_path = dir.join(format!("{}.json", self.cache_key()));
        let spec_json = serde_json::to_string_pretty(&self.spec())
            .map_err(|e| OgImageError::InvalidCacheEntry(e.to_string()))?;
        std::fs::write(&spec_path, spec_json)?;
        match self.render() {
            Ok(bytes) => {
                std::fs::write(&path, bytes)?;
                Ok(path)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&spec_path);
                Err(e)
            }
        }
    }

    /// The public URL for this image's cached file, under `base_url`
    /// (e.g. `https://example.com`): `{base}/og-image/{hash}.{ext}`.
    pub fn image_url(&self, base_url: &str) -> String {
        format!(
            "{}/og-image/{}",
            base_url.trim_end_matches('/'),
            self.cache_file_name()
        )
    }

    /// The `og:image`, `twitter:image`, and `twitter:card` meta tags for
    /// this image's cached file, for a page's `<head>`. The URL is escaped
    /// for the attribute.
    pub fn meta_tags(&self, base_url: &str) -> String {
        Self::meta_tags_for(&self.image_url(base_url))
    }

    /// The same three meta tags for an already-known image URL (for
    /// example an image rendered elsewhere, such as a Browsershot HTML
    /// screenshot, or an external image URL passed through unchanged).
    pub fn meta_tags_for(image_url: &str) -> String {
        let url = escape_xml(image_url);
        format!(
            "<meta property=\"og:image\" content=\"{url}\" />\n<meta property=\"twitter:image\" content=\"{url}\" />\n<meta name=\"twitter:card\" content=\"summary_large_image\" />\n"
        )
    }

    /// The text column width in pixels: canvas minus padding on both sides.
    fn inner_width(&self) -> u32 {
        self.width
            .saturating_sub(self.padding.saturating_mul(2))
            .max(1)
    }

    fn render_raster(&self, format: OutputFormat) -> Result<Vec<u8>, OgImageError> {
        debug_assert!(!format.is_vector(), "render_raster is for raster formats");
        validate_text(&self.title, self.subtitle.as_deref())?;
        let font = self.load_font()?;
        let img = self.render_image(&font)?;

        let mut buf = Vec::new();
        match format {
            OutputFormat::Png => {
                image::DynamicImage::ImageRgb8(img)
                    .write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)?;
            }
            OutputFormat::Jpeg => {
                use image::ImageEncoder;
                image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut Cursor::new(&mut buf),
                    self.quality,
                )
                .write_image(
                    &img,
                    img.width(),
                    img.height(),
                    image::ExtendedColorType::Rgb8,
                )?;
            }
            OutputFormat::WebP => {
                use image::ImageEncoder;
                image::codecs::webp::WebPEncoder::new_lossless(&mut Cursor::new(&mut buf))
                    .write_image(
                        &img,
                        img.width(),
                        img.height(),
                        image::ExtendedColorType::Rgb8,
                    )?;
            }
            OutputFormat::Svg => unreachable!("render_raster is never called for SVG"),
        }
        Ok(buf)
    }

    /// The raster canvas with background and text drawn, before encoding.
    fn render_image(&self, font: &FontVec) -> Result<RgbImage, OgImageError> {
        let mut img = self.render_background()?;

        let inner = self.inner_width();
        let title_lines = wrap_text(font, self.title_size, &self.title, inner);
        let subtitle_lines = self
            .subtitle
            .as_deref()
            .map_or_else(Vec::new, |s| wrap_text(font, self.subtitle_size, s, inner));

        let title_font = font.as_scaled(PxScale::from(self.title_size));
        let subtitle_font = font.as_scaled(PxScale::from(self.subtitle_size));
        let line_gap = 14.0;
        let title_height = title_lines.len() as f32 * (title_font.height() + line_gap) - line_gap;
        let subtitle_height =
            subtitle_lines.len() as f32 * (subtitle_font.height() + line_gap) - line_gap;
        let gap = if subtitle_lines.is_empty() { 0.0 } else { 28.0 };
        let block_height = title_height + gap + subtitle_height;
        let mut y = (self.height as f32 - block_height) / 2.0;

        for line in &title_lines {
            let width = text_width(font, self.title_size, line);
            let x = self.line_x(width);
            draw_text(
                &mut img,
                font,
                self.title_size,
                x,
                y + title_font.ascent(),
                self.title_color,
                line,
            );
            y += title_font.height() + line_gap;
        }
        y += gap;
        for line in &subtitle_lines {
            let width = text_width(font, self.subtitle_size, line);
            let x = self.line_x(width);
            draw_text(
                &mut img,
                font,
                self.subtitle_size,
                x,
                y + subtitle_font.ascent(),
                self.subtitle_color,
                line,
            );
            y += subtitle_font.height() + line_gap;
        }

        Ok(img)
    }

    /// Left edge for a line of the given pixel width, per alignment.
    fn line_x(&self, line_width: f32) -> f32 {
        match self.align {
            Align::Left => self.padding as f32,
            Align::Center => (self.width as f32 - line_width) / 2.0,
            Align::Right => self.width as f32 - self.padding as f32 - line_width,
        }
    }

    fn render_background(&self) -> Result<RgbImage, OgImageError> {
        let mut img: RgbImage = ImageBuffer::from_pixel(self.width, self.height, self.background);
        if let Some(bg_path) = &self.background_image {
            validate_user_path(bg_path)?;
            let bg = open_background_image(bg_path)?.to_rgb8();
            let (bw, bh) = bg.dimensions();
            // Cover-fit: crop the source region that maps onto the canvas,
            // then resize only that region. Resizing the whole image first
            // is an OOM hole: a crafted 8192x1 background makes the resize
            // target 5,160,960x630 (~9.7 GiB) even though the decoded file
            // itself is tiny.
            let scale = (self.width as f32 / bw as f32).max(self.height as f32 / bh as f32);
            let crop_w = ((self.width as f32 / scale).ceil() as u32).min(bw);
            let crop_h = ((self.height as f32 / scale).ceil() as u32).min(bh);
            let cropped = image::imageops::crop_imm(
                &bg,
                (bw - crop_w) / 2,
                (bh - crop_h) / 2,
                crop_w,
                crop_h,
            )
            .to_image();
            let resized = image::imageops::resize(
                &cropped,
                self.width,
                self.height,
                image::imageops::FilterType::Lanczos3,
            );
            // Darken so the title stays readable.
            for (x, y, pixel) in resized.enumerate_pixels() {
                let dark = Rgb([
                    (pixel[0] as f32 * 0.45) as u8,
                    (pixel[1] as f32 * 0.45) as u8,
                    (pixel[2] as f32 * 0.45) as u8,
                ]);
                img.put_pixel(x, y, dark);
            }
        }
        Ok(img)
    }

    /// The darkened background image as a PNG data URI for SVG output.
    /// `None` when no background image is set.
    fn background_data_uri(&self) -> Result<Option<String>, OgImageError> {
        if self.background_image.is_none() {
            return Ok(None);
        }
        let img = self.render_background()?;
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)?;
        use base64::Engine;
        Ok(Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&buf)
        )))
    }

    fn load_font(&self) -> Result<FontVec, OgImageError> {
        // An explicitly configured font is a promise, not a hint: when it
        // cannot be read, parsed, or is too large, fail loudly instead of
        // silently rendering in a different font.
        if let Some(path) = &self.font_path {
            validate_user_path(path)?;
            let bytes = std::fs::read(path)
                .map_err(|e| OgImageError::FontUnreadable(path.clone(), e.to_string()))?;
            if bytes.len() > MAX_FONT_BYTES {
                return Err(OgImageError::FontTooLarge(MAX_FONT_BYTES));
            }
            return FontVec::try_from_vec(bytes).map_err(|_| OgImageError::InvalidFont);
        }
        for path in default_font_candidates() {
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if bytes.len() > MAX_FONT_BYTES {
                continue;
            }
            if let Ok(font) = FontVec::try_from_vec(bytes) {
                return Ok(font);
            }
        }
        Err(OgImageError::FontNotFound)
    }
}

/// Reject paths that can escape intended directories (`..`) or embed NUL.
pub fn validate_user_path(path: &Path) -> Result<(), OgImageError> {
    let lossy = path.to_string_lossy();
    if lossy.contains('\0') {
        return Err(OgImageError::InvalidPath(
            "path must not contain NUL".into(),
        ));
    }
    for component in path.components() {
        if component == std::path::Component::ParentDir {
            return Err(OgImageError::InvalidPath("path must not contain ..".into()));
        }
    }
    Ok(())
}

/// Font sizes from config, a cache spec, or the builder are clamped to
/// 8-512px. A huge size (e.g. `1e30` in a tampered cache spec, or
/// `OG_IMAGE_TITLE_SIZE=1e30`) panics inside the glyph rasterizer, so
/// non-finite values fall back to 8 instead of reaching it.
fn sanitize_font_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(8.0, 512.0)
    } else {
        8.0
    }
}

fn validate_text(title: &str, subtitle: Option<&str>) -> Result<(), OgImageError> {
    if title.chars().count() > MAX_TEXT_LEN {
        return Err(OgImageError::TextTooLong(MAX_TEXT_LEN));
    }
    if let Some(s) = subtitle {
        if s.chars().count() > MAX_TEXT_LEN {
            return Err(OgImageError::TextTooLong(MAX_TEXT_LEN));
        }
    }
    Ok(())
}

fn open_background_image(path: &Path) -> Result<image::DynamicImage, OgImageError> {
    let reader =
        image::ImageReader::open(path).map_err(|_| OgImageError::BackgroundImageUnreadable)?;
    let mut reader = reader;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_BG_DIMENSION);
    limits.max_image_height = Some(MAX_BG_DIMENSION);
    limits.max_alloc = Some(MAX_BG_DECODE_BYTES);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|_| OgImageError::BackgroundImageUnreadable)
}

/// Font locations tried when no font path is configured.
pub fn default_font_candidates() -> Vec<PathBuf> {
    [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "C:\\Windows\\Fonts\\arialbd.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ]
    .iter()
    .map(PathBuf::from)
    .collect()
}

/// Parse `#rrggbb`, `rrggbb`, or `#rgb` into an RGB pixel.
pub fn parse_hex_color(input: &str) -> Result<Rgb<u8>, OgImageError> {
    let hex = input.strip_prefix('#').unwrap_or(input);
    let expanded = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_string(),
        _ => return Err(OgImageError::InvalidColor(input.to_string())),
    };
    if !expanded.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(OgImageError::InvalidColor(input.to_string()));
    }
    let r = u8::from_str_radix(&expanded[0..2], 16)
        .map_err(|_| OgImageError::InvalidColor(input.to_string()))?;
    let g = u8::from_str_radix(&expanded[2..4], 16)
        .map_err(|_| OgImageError::InvalidColor(input.to_string()))?;
    let b = u8::from_str_radix(&expanded[4..6], 16)
        .map_err(|_| OgImageError::InvalidColor(input.to_string()))?;
    Ok(Rgb([r, g, b]))
}

/// Format an RGB pixel as `#rrggbb`.
pub fn rgb_to_hex(color: Rgb<u8>) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

/// Lowercase hex encoding of raw bytes.
fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Escape text for embedding in SVG/XML.
///
/// Control characters (including NUL) are stripped — they are not valid in
/// XML 1.0 and can break downstream SVG parsers or truncate at the first NUL.
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most C0 controls; drop them rather than emit
            // illegal markup.
            c if c.is_control() && c != '\t' && c != '\n' && c != '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

/// Pixel width of `text` at the given font size.
fn text_width(font: &FontVec, size: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(size));
    text.chars()
        .map(|c| scaled.h_advance(font.glyph_id(c)))
        .sum()
}

/// Word-wrap `text` so no line is wider than `inner_width` pixels.
fn wrap_text(font: &FontVec, size: f32, text: &str, inner_width: u32) -> Vec<String> {
    let limit = inner_width as f32;
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if text_width(font, size, &candidate) <= limit || current.is_empty() {
                current = candidate;
            } else {
                lines.push(std::mem::take(&mut current));
                current = word.to_string();
            }
        }
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Rough character-count wrap used for SVG (no font metrics there).
fn wrap_text_chars(text: &str, inner_width: u32, size: f32) -> Vec<String> {
    let max_chars = ((inner_width as f32) / (size * 0.55)).max(1.0) as usize;
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if candidate.chars().count() <= max_chars || current.is_empty() {
                current = candidate;
            } else {
                lines.push(std::mem::take(&mut current));
                current = word.to_string();
            }
        }
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Draw `text` onto `img` with its baseline at (`x`, `y`).
fn draw_text(
    img: &mut RgbImage,
    font: &FontVec,
    size: f32,
    x: f32,
    y: f32,
    color: Rgb<u8>,
    text: &str,
) {
    let scale = PxScale::from(size);
    let scaled = font.as_scaled(scale);
    let mut cursor_x = x;
    let mut prev: Option<ab_glyph::GlyphId> = None;
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(previous) = prev {
            cursor_x += scaled.kern(previous, id);
        }
        let glyph = id.with_scale_and_position(scale, ab_glyph::Point { x: cursor_x, y });
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px < 0 || py < 0 || px as u32 >= img.width() || py as u32 >= img.height() {
                    return;
                }
                let pixel = img.get_pixel_mut(px as u32, py as u32);
                let c = coverage;
                for i in 0..3 {
                    let bg = pixel[i] as f32;
                    let fg = color[i] as f32;
                    pixel[i] = (bg * (1.0 - c) + fg * c) as u8;
                }
            });
        }
        cursor_x += scaled.h_advance(id);
        prev = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use image::GenericImageView;

    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rupirate-og-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn tiny_png_bytes() -> Vec<u8> {
        let img = image::RgbImage::new(4, 4);
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        buf.into_inner()
    }

    #[test]
    fn dimensions_are_clamped() {
        let og = OgImage::new().width(0).height(100_000);
        assert_eq!(og.get_width(), 1);
        assert_eq!(og.get_height(), MAX_DIMENSION);
    }

    #[test]
    fn parses_hex_colors() {
        assert_eq!(parse_hex_color("#1a1a2e").unwrap(), Rgb([0x1a, 0x1a, 0x2e]));
        assert_eq!(parse_hex_color("ffffff").unwrap(), Rgb([0xff, 0xff, 0xff]));
        assert_eq!(parse_hex_color("#fff").unwrap(), Rgb([0xff, 0xff, 0xff]));
        assert!(parse_hex_color("#12").is_err());
        assert!(parse_hex_color("not-a-color").is_err());
        assert!(parse_hex_color("#gggggg").is_err());
    }

    #[test]
    fn escapes_xml() {
        assert_eq!(
            escape_xml("Fish & Chips <delicious> \"yes\""),
            "Fish &amp; Chips &lt;delicious&gt; &quot;yes&quot;"
        );
        assert_eq!(escape_xml("ok\0null\u{0001}ed"), "oknulled");
    }

    #[test]
    fn svg_contains_title_and_is_well_formed_enough() {
        let svg = OgImage::new()
            .title("Hello <World> & Friends")
            .subtitle("A subtitle")
            .to_svg()
            .unwrap();
        assert!(svg.contains("Hello &lt;World&gt; &amp; Friends"));
        assert!(svg.contains("A subtitle"));
        assert!(svg.contains("width=\"1200\""));
        assert!(svg.starts_with("<svg"));
        assert!(svg.trim_end().ends_with("</svg>"));
    }

    #[test]
    fn char_wrap_breaks_long_titles() {
        // Inner width 1008 (1200 minus 2 * 96 padding):
        // 1008 / (72 * 0.55) ≈ 25 chars per line.
        let lines = wrap_text_chars(
            "This is a very long title that should wrap across several lines",
            1008,
            72.0,
        );
        assert!(lines.len() >= 2);
        for line in &lines {
            assert!(line.chars().count() <= 25);
        }
    }

    #[test]
    fn png_render_uses_a_system_font_when_available() {
        let candidates = default_font_candidates();
        if !candidates.iter().any(|p| p.exists()) {
            // No font on this machine: PNG rendering is honestly unavailable.
            return;
        }
        let png = OgImage::new()
            .title("How Counting Started")
            .subtitle("A story in six minutes")
            .render_png()
            .expect("render with system font");
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        let img = image::load_from_memory(&png).unwrap();
        assert_eq!(img.width(), 1200);
        assert_eq!(img.height(), 630);
    }

    #[test]
    fn explicit_missing_font_is_an_error_not_a_silent_fallback() {
        let err = OgImage::new()
            .font("/nonexistent/font.ttf")
            .render_png()
            .unwrap_err();
        assert!(matches!(err, OgImageError::FontUnreadable(_, _)));
    }

    #[test]
    fn svg_rejects_markup_injection_in_title() {
        let payload = "</text><script>alert(1)</script><text>";
        let svg = OgImage::new().title(payload).to_svg().unwrap();
        assert!(!svg.contains("</text><script>"));
        assert!(svg.contains("&lt;/text&gt;&lt;script&gt;"));
        assert!(!svg.contains("foreignObject"));
    }

    #[test]
    fn parent_dir_in_background_path_is_rejected() {
        let err = OgImage::new()
            .background_image("../../etc/passwd")
            .render_png()
            .unwrap_err();
        assert!(matches!(err, OgImageError::InvalidPath(_)));
    }

    #[test]
    fn parent_dir_in_font_path_is_rejected() {
        let err = OgImage::new()
            .font("../secrets/font.ttf")
            .render_png()
            .unwrap_err();
        assert!(matches!(err, OgImageError::InvalidPath(_)));
    }

    #[test]
    fn oversized_title_is_rejected() {
        let title: String = "x".repeat(MAX_TEXT_LEN + 1);
        let err = OgImage::new().title(title).to_svg().unwrap_err();
        assert!(matches!(err, OgImageError::TextTooLong(_)));
    }

    #[test]
    fn validate_user_path_rejects_dot_dot() {
        assert!(validate_user_path(Path::new("foo/../../bar.png")).is_err());
        assert!(validate_user_path(Path::new("/usr/share/fonts/DejaVuSans.ttf")).is_ok());
    }

    #[test]
    fn oversized_font_file_is_rejected_when_explicit() {
        let dir = test_dir("font");
        let path = dir.join("huge.ttf");
        let blob = vec![0u8; MAX_FONT_BYTES + 1];
        std::fs::write(&path, &blob).unwrap();
        let err = OgImage::new().font(&path).render_png().unwrap_err();
        assert!(matches!(err, OgImageError::FontTooLarge(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extreme_aspect_background_does_not_explode_the_resize() {
        // A crafted 8192x1 background is tiny to decode, but the old
        // resize-then-crop code asked for a 5,160,960x630 resize (~9.7 GiB).
        // Crop-first must render it at canvas size instead.
        if !default_font_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let dir = test_dir("bg-wide");
        let path = dir.join("wide.png");
        let img = image::RgbImage::new(8192, 1);
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&path, buf.into_inner()).unwrap();
        let png = OgImage::new()
            .title("ok")
            .background_image(&path)
            .render_png()
            .expect("wide background renders");
        let img = image::load_from_memory(&png).unwrap();
        assert_eq!(img.dimensions(), (1200, 630));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_decode_uses_limits() {
        let dir = test_dir("bg");
        let path = dir.join("tiny.png");
        std::fs::write(&path, tiny_png_bytes()).unwrap();
        let png = OgImage::new()
            .title("ok")
            .background_image(&path)
            .render_png();
        let _ = std::fs::remove_dir_all(&dir);
        if default_font_candidates().iter().any(|p| p.exists()) {
            png.expect("background + font render");
        }
    }

    #[test]
    fn format_names_and_mime_types() {
        assert_eq!(OutputFormat::from_name("png"), Some(OutputFormat::Png));
        assert_eq!(OutputFormat::from_name("JPG"), Some(OutputFormat::Jpeg));
        assert_eq!(OutputFormat::from_name("jpeg"), Some(OutputFormat::Jpeg));
        assert_eq!(OutputFormat::from_name("webp"), Some(OutputFormat::WebP));
        assert_eq!(OutputFormat::from_name("svg"), Some(OutputFormat::Svg));
        assert_eq!(OutputFormat::from_name("gif"), None);
        assert_eq!(OutputFormat::Jpeg.extension(), "jpg");
        assert_eq!(OutputFormat::Jpeg.mime_type(), "image/jpeg");
        assert_eq!(OutputFormat::Svg.mime_type(), "image/svg+xml");
        assert!(OutputFormat::Svg.is_vector());
        assert!(!OutputFormat::Png.is_vector());
    }

    #[test]
    fn jpeg_and_webp_renders_have_the_right_magic_bytes() {
        if !default_font_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let og = OgImage::new().title("How Counting Started");
        let jpeg = og.render_jpeg().expect("jpeg render");
        assert_eq!(&jpeg[0..3], b"\xff\xd8\xff");
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!(img.width(), 1200);
        assert_eq!(img.height(), 630);

        let webp = og.render_webp().expect("webp render");
        assert_eq!(&webp[0..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");
        let img = image::load_from_memory(&webp).unwrap();
        assert_eq!(img.dimensions(), (1200, 630));
    }

    #[test]
    fn render_dispatches_on_the_configured_format() {
        if !default_font_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let jpeg = OgImage::new()
            .title("x")
            .format(OutputFormat::Jpeg)
            .render()
            .unwrap();
        assert_eq!(&jpeg[0..3], b"\xff\xd8\xff");

        let svg = OgImage::new()
            .title("x")
            .format(OutputFormat::Svg)
            .render()
            .unwrap();
        assert!(svg.starts_with(b"<svg"));
    }

    #[test]
    fn quality_is_clamped_and_format_name_rejects_unknown() {
        assert_eq!(OgImage::new().quality(0).get_quality(), 1);
        assert_eq!(OgImage::new().quality(255).get_quality(), 100);
        assert!(OgImage::new().format_name("gif").is_err());
        assert!(OgImage::new().format_name("jpg").is_ok());
        assert!(OgImage::new().align_name("sideways").is_err());
        assert_eq!(
            OgImage::new().align_name("left").unwrap().get_align(),
            Align::Left
        );
    }

    #[test]
    fn description_is_an_alias_for_subtitle_and_make_aliases_new() {
        let og = OgImage::make().description("A story in six minutes");
        assert_eq!(og.get_subtitle(), Some("A story in six minutes"));
        let sized = OgImage::new().size(800, 400);
        assert_eq!((sized.get_width(), sized.get_height()), (800, 400));
    }

    #[test]
    fn svg_alignment_moves_the_text_anchor() {
        let left = OgImage::new()
            .title("Hi")
            .align(Align::Left)
            .to_svg()
            .unwrap();
        assert!(left.contains("x=\"96\""));
        assert!(left.contains("text-anchor=\"start\""));
        let right = OgImage::new()
            .title("Hi")
            .align(Align::Right)
            .to_svg()
            .unwrap();
        assert!(right.contains("x=\"1104\""));
        assert!(right.contains("text-anchor=\"end\""));
        let padded = OgImage::new()
            .title("Hi")
            .align(Align::Left)
            .padding(40)
            .to_svg()
            .unwrap();
        assert!(padded.contains("x=\"40\""));
        // Padding wider than the canvas must not underflow the x position.
        let narrow = OgImage::new()
            .title("Hi")
            .size(100, 60)
            .padding(500)
            .align(Align::Right)
            .to_svg()
            .unwrap();
        assert!(narrow.contains("x=\"0\""));
    }

    #[test]
    fn svg_embeds_the_background_image_and_rejects_a_bad_one() {
        let dir = test_dir("svg-bg");
        let path = dir.join("tiny.png");
        std::fs::write(&path, tiny_png_bytes()).unwrap();
        let svg = OgImage::new()
            .title("Hi")
            .background_image(&path)
            .to_svg()
            .unwrap();
        assert!(svg.contains("<image href=\"data:image/png;base64,"));
        let _ = std::fs::remove_dir_all(&dir);

        let err = OgImage::new()
            .title("Hi")
            .background_image("missing-bg.png")
            .to_svg()
            .unwrap_err();
        assert!(matches!(err, OgImageError::BackgroundImageUnreadable));
    }

    #[test]
    fn spec_json_with_extreme_values_is_safe() {
        // A tampered cache spec: huge sizes, width 0, quality 255. All of
        // it must sanitize instead of panicking.
        let json = r##"{
            "title": "Hi", "subtitle": null, "width": 0, "height": 999999,
            "background": "#112233", "title_color": "#ffffff",
            "subtitle_color": "#e0e0e0", "font_path": null,
            "title_size": 1e30, "subtitle_size": -5.0,
            "background_image": null, "format": "Png", "quality": 255,
            "align": "Center", "padding": 4294967295
        }"##;
        let spec: OgImageSpec = serde_json::from_str(json).unwrap();
        let og = OgImage::from_spec(&spec).unwrap();
        assert_eq!(og.get_width(), 1);
        assert_eq!(og.get_height(), MAX_DIMENSION);
        assert_eq!(og.title_size, 512.0);
        assert_eq!(og.subtitle_size, 8.0);
        assert_eq!(og.quality, 100);
        // Padding u32::MAX used to overflow `2 * padding` in inner_width.
        if default_font_candidates().iter().any(|p| p.exists()) {
            og.render_png().expect("extreme padding renders");
        }
        // 1e999 does not even parse: serde_json rejects it, so a spec
        // carrying an infinite float never reaches from_spec (the route
        // 404s on the unparsable spec).
        let overflow = json.replace("1e30", "1e999");
        assert!(serde_json::from_str::<OgImageSpec>(&overflow).is_err());
    }

    #[test]
    fn font_sizes_are_sanitized() {
        // 1e30 used to panic inside the glyph rasterizer (multiply
        // overflow) when it arrived via a cache spec or an env var.
        assert_eq!(OgImage::new().title_size(1e30).title_size, 512.0);
        assert_eq!(OgImage::new().title_size(f32::INFINITY).title_size, 8.0);
        assert_eq!(OgImage::new().title_size(f32::NAN).title_size, 8.0);
        assert_eq!(OgImage::new().subtitle_size(2.0).subtitle_size, 8.0);
        let mut spec = OgImage::new().title("Hi").spec();
        spec.title_size = 1e30;
        let og = OgImage::from_spec(&spec).unwrap();
        assert_eq!(og.title_size, 512.0);
        if default_font_candidates().iter().any(|p| p.exists()) {
            og.render_png().expect("clamped render");
        }
    }

    #[test]
    fn cache_key_is_stable_and_input_sensitive() {
        let a = OgImage::new().title("Hello").cache_key();
        let b = OgImage::new().title("Hello").cache_key();
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, OgImage::new().title("Goodbye").cache_key());
        assert_ne!(
            a,
            OgImage::new()
                .title("Hello")
                .format(OutputFormat::Jpeg)
                .cache_key()
        );
        assert_ne!(a, OgImage::new().title("Hello").subtitle("sub").cache_key());
        assert_eq!(
            OgImage::new().title("Hello").cache_file_name(),
            format!("{a}.png")
        );
        assert_eq!(
            OgImage::new()
                .title("Hello")
                .format(OutputFormat::Jpeg)
                .cache_file_name(),
            format!(
                "{}.jpg",
                OgImage::new()
                    .title("Hello")
                    .format(OutputFormat::Jpeg)
                    .cache_key()
            )
        );
    }

    #[test]
    fn cache_key_tracks_background_file_content() {
        let dir = test_dir("bg-hash");
        let path = dir.join("bg.png");
        std::fs::write(&path, tiny_png_bytes()).unwrap();
        let key1 = OgImage::new()
            .title("Hi")
            .background_image(&path)
            .cache_key();
        // Same path, different bytes: a new image must not reuse the old file.
        let mut other = image::RgbImage::new(4, 4);
        other.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(other)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&path, buf.into_inner()).unwrap();
        let key2 = OgImage::new()
            .title("Hi")
            .background_image(&path)
            .cache_key();
        assert_ne!(key1, key2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn generate_cached_writes_image_and_spec_then_reuses() {
        if !default_font_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let dir = test_dir("cached");
        let og = OgImage::new().title("Cached Title");
        let path = og.generate_cached(&dir).expect("first generate");
        assert!(path.exists());
        assert_eq!(&std::fs::read(&path).unwrap()[0..8], b"\x89PNG\r\n\x1a\n");
        let spec_path = dir.join(format!("{}.json", og.cache_key()));
        assert!(spec_path.exists());
        let spec: OgImageSpec =
            serde_json::from_str(&std::fs::read_to_string(&spec_path).unwrap()).unwrap();
        assert_eq!(spec.title, "Cached Title");
        let again = og.generate_cached(&dir).expect("second generate");
        assert_eq!(path, again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn generate_cached_failure_leaves_no_spec_behind() {
        // No font anywhere is hard to force on this machine; instead use an
        // oversized title, which fails validation before any file is kept.
        let dir = test_dir("cached-fail");
        let og = OgImage::new().title("x".repeat(MAX_TEXT_LEN + 1));
        let err = og.generate_cached(&dir).unwrap_err();
        assert!(matches!(err, OgImageError::TextTooLong(_)));
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spec_roundtrip_rejects_a_tampered_path() {
        let og = OgImage::new()
            .title("Hi")
            .subtitle("Sub")
            .size(800, 400)
            .background("#112233")
            .unwrap()
            .format(OutputFormat::WebP)
            .quality(70)
            .align(Align::Right)
            .padding(12);
        let rebuilt = OgImage::from_spec(&og.spec()).unwrap();
        assert_eq!(rebuilt.cache_key(), og.cache_key());

        let mut spec = og.spec();
        spec.background_image = Some("../etc/passwd".to_string());
        assert!(OgImage::from_spec(&spec).is_err());
        let mut spec = og.spec();
        spec.background = "not-a-color".to_string();
        assert!(OgImage::from_spec(&spec).is_err());
    }

    #[test]
    fn meta_tags_escape_the_url_and_name_the_card() {
        let tags = OgImage::new()
            .title("Hi")
            .meta_tags("https://example.com/?a=1&b=2");
        assert!(tags.contains("og:image"));
        assert!(tags.contains("twitter:image"));
        assert!(tags.contains("summary_large_image"));
        assert!(tags.contains("https://example.com/?a=1&amp;b=2"));
        assert!(!tags.contains("?a=1&b=2\""));
        let url = OgImage::new().title("Hi").image_url("https://example.com/");
        assert!(url.starts_with("https://example.com/og-image/"));
        assert!(url.ends_with(".png"));
    }

    #[test]
    fn save_creates_parent_dirs_and_uses_the_extension() {
        if !default_font_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let dir = test_dir("save");
        let nested = dir.join("deep").join("nested");
        let jpg = OgImage::new()
            .title("Hi")
            .save(nested.join("og.jpg"))
            .unwrap();
        assert!(jpg.exists());
        assert_eq!(&std::fs::read(&jpg).unwrap()[0..3], b"\xff\xd8\xff");
        let svg = OgImage::new().title("Hi").save(dir.join("og.svg")).unwrap();
        assert!(std::fs::read_to_string(&svg).unwrap().starts_with("<svg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
