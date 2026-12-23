//! Open Graph images: the preset builder, behind the `og` feature.
//!
//! [`OgImage`] renders a 1200×630 (by default) social-share image
//! with a title and an optional subtitle, over a solid colour or a
//! darkened background image, as PNG, JPEG, WebP, or SVG. This is
//! the former `rupirate-og-image` crate, folded in as a preset on
//! the unified [`Image`] API: same defaults, builder, cache files,
//! spec JSON, route, commands, and `OG_IMAGE_*` environment names,
//! on the one [`Format`] / [`ImageError`] / [`TextAlign`]
//! vocabulary. Rendering, caching, and meta tags work
//! framework-free; the serving shell (provider, route, commands)
//! additionally needs the `laravel` feature, and
//! `OgImageServiceProvider` is a separate provider from
//! `ImageServiceProvider` — enabling `og` never silently adds a
//! public route.
//!
//! ```rust
//! use rupirate_image::og::OgImage;
//!
//! let svg = OgImage::new()
//!     .title("How Counting Started")
//!     .subtitle("A story in six minutes")
//!     .to_svg()
//!     .unwrap();
//! assert!(svg.starts_with("<svg"));
//! ```
//!
//! Upstream renders arbitrary Blade HTML through a headless
//! browser. This renders natively instead (no Chrome or Node.js
//! needed). Apps that need an HTML screenshot can use
//! `rupirate-browsershot` directly and serve the result with
//! [`OgImage::meta_tags_for`]; there is no browsershot dependency
//! or HTML-template renderer here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::Digest as _;

use crate::encode::write_atomically;
#[cfg(test)]
use crate::text::MAX_FONT_BYTES;
use crate::text::{sanitize_font_size, validate_user_path};
use crate::{Font, Format, Image, ImageError, Limits, TextAlign};

/// Largest background file `cache_key` hashes in full (64 MiB).
const MAX_BACKGROUND_HASH_BYTES: usize = 64 * 1024 * 1024;

#[cfg(feature = "laravel")]
pub mod commands;
pub mod config;
#[cfg(feature = "laravel")]
pub mod http;
#[cfg(feature = "laravel")]
pub mod provider;

pub use config::OgImageConfig;
#[cfg(feature = "laravel")]
pub use provider::OgImageServiceProvider;

/// Hard cap on canvas size so a hostile config cannot OOM the
/// process.
const MAX_DIMENSION: u32 = 4_096;

/// Caps when decoding an untrusted background image file: 8192px
/// per side and 16,777,216 pixels (the old 64MiB allocation cap
/// at 4 bytes per pixel).
const MAX_BG_DIMENSION: u32 = 8_192;
const MAX_BG_PIXELS: u64 = 16_777_216;

/// Title/subtitle length cap — huge strings blow up SVG/PNG work
/// and memory.
const MAX_TEXT_LEN: usize = 4_096;

/// The serializable form of an [`OgImage`], written next to a
/// cached image as `<hash>.json` so the `GET /og-image/{file}`
/// route can regenerate a missing image from the same inputs that
/// produced it.
///
/// Field names, order, and JSON shape are byte-compatible with
/// `rupirate-og-image` 0.3: `format` serializes as the old
/// unit-variant string (`"Png"`, `"Jpeg"`, `"WebP"`, `"Svg"`),
/// `quality` is retained as its own field (folded into
/// `Format::Jpeg { quality }` by [`OgImage::from_spec`]), and
/// `align` serializes as `"Left"`/`"Center"`/`"Right"`. Old spec
/// files parse, and [`OgImage::cache_key`] is byte-identical for
/// the same inputs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OgImageSpec {
    /// Title text.
    pub title: String,
    /// Subtitle text, if any.
    pub subtitle: Option<String>,
    /// Canvas width in pixels.
    pub width: u32,
    /// Canvas height in pixels.
    pub height: u32,
    /// Background colour, `#rrggbb`.
    pub background: String,
    /// Title colour, `#rrggbb`.
    pub title_color: String,
    /// Subtitle colour, `#rrggbb`.
    pub subtitle_color: String,
    /// Explicit font path, if any.
    pub font_path: Option<String>,
    /// Title font size in pixels.
    pub title_size: f32,
    /// Subtitle font size in pixels.
    pub subtitle_size: f32,
    /// Background image path, if any.
    pub background_image: Option<String>,
    /// Output format, serialized as its variant name.
    #[serde(with = "format_serde")]
    pub format: Format,
    /// JPEG quality, 1-100. Split from / folded into
    /// `Format::Jpeg { quality }`; for non-JPEG formats this is
    /// written as 90.
    pub quality: u8,
    /// Text alignment, serialized as its variant name.
    #[serde(with = "align_serde")]
    pub align: TextAlign,
    /// Horizontal padding in pixels.
    pub padding: u32,
}

/// Serialize [`Format`] as the old `OutputFormat` unit-variant
/// string, so spec JSON and cache keys are byte-identical to
/// `rupirate-og-image` 0.3. No serde derive on `Format` itself:
/// feature-dependent trait impls are a hazard.
mod format_serde {
    use serde::{Deserialize as _, Deserializer, Serializer};

    use crate::Format;

    pub fn serialize<S: Serializer>(format: &Format, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match format {
            Format::Png => "Png",
            Format::Jpeg { .. } => "Jpeg",
            Format::Gif => "Gif",
            Format::WebP => "WebP",
            Format::Bmp => "Bmp",
            Format::Tiff => "Tiff",
            Format::Ico => "Ico",
            Format::Svg => "Svg",
            Format::Avif => "Avif",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Format, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(match name.as_str() {
            "Png" => Format::Png,
            // Quality arrives in the spec's own `quality` field and
            // is folded in by `OgImage::from_spec`.
            "Jpeg" => Format::Jpeg { quality: 90 },
            "Gif" => Format::Gif,
            "WebP" => Format::WebP,
            "Bmp" => Format::Bmp,
            "Tiff" => Format::Tiff,
            "Ico" => Format::Ico,
            "Svg" => Format::Svg,
            "Avif" => Format::Avif,
            other => {
                return Err(serde::de::Error::unknown_variant(
                    other,
                    &[
                        "Png", "Jpeg", "Gif", "WebP", "Bmp", "Tiff", "Ico", "Svg", "Avif",
                    ],
                ))
            }
        })
    }
}

/// Serialize [`TextAlign`] as the old `Align` variant string.
mod align_serde {
    use serde::{Deserialize as _, Deserializer, Serializer};

    use crate::TextAlign;

    pub fn serialize<S: Serializer>(align: &TextAlign, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match align {
            TextAlign::Left => "Left",
            TextAlign::Center => "Center",
            TextAlign::Right => "Right",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<TextAlign, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(match name.as_str() {
            "Left" => TextAlign::Left,
            "Center" => TextAlign::Center,
            "Right" => TextAlign::Right,
            other => {
                return Err(serde::de::Error::unknown_variant(
                    other,
                    &["Left", "Center", "Right"],
                ))
            }
        })
    }
}

/// Renders Open Graph images: a 1200×630 (by default) image with a
/// title and an optional subtitle, over a solid colour or a
/// background image.
///
/// ```rust
/// use rupirate_image::og::OgImage;
///
/// let svg = OgImage::new()
///     .title("How Counting Started")
///     .subtitle("A story in six minutes")
///     .background("#1a1a2e")
///     .unwrap()
///     .to_svg()
///     .unwrap();
/// assert!(svg.contains("How Counting Started"));
/// ```
///
/// JPEG quality lives only in `Format::Jpeg { quality }`, set with
/// [`OgImage::format`]. There is no separate quality setting.
#[derive(Clone, Debug)]
pub struct OgImage {
    title: String,
    subtitle: Option<String>,
    width: u32,
    height: u32,
    background: [u8; 3],
    title_color: [u8; 3],
    subtitle_color: [u8; 3],
    font_path: Option<PathBuf>,
    title_size: f32,
    subtitle_size: f32,
    background_image: Option<PathBuf>,
    format: Format,
    align: TextAlign,
    padding: u32,
}

impl Default for OgImage {
    fn default() -> Self {
        Self::new()
    }
}

/// Remove `path` when it is a symlink (never its target), so cache
/// writes cannot be redirected outside the cache directory.
fn remove_symlink(path: &Path) {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        let _ = std::fs::remove_file(path);
    }
}

impl OgImage {
    /// A new image with the package defaults (1200×630, dark
    /// background `#1a1a2e`, 72/36px text, padding 96, PNG).
    pub fn new() -> Self {
        Self {
            title: String::new(),
            subtitle: None,
            width: 1200,
            height: 630,
            background: [0x1a, 0x1a, 0x2e],
            title_color: [0xff, 0xff, 0xff],
            subtitle_color: [0xe0, 0xe0, 0xe0],
            font_path: None,
            title_size: 72.0,
            subtitle_size: 36.0,
            background_image: None,
            format: Format::Png,
            align: TextAlign::Center,
            padding: 96,
        }
    }

    /// Build from the package config (bad colour values fall back
    /// to the defaults instead of failing startup).
    pub fn from_config(config: &OgImageConfig) -> Self {
        let mut og = Self::new();
        og.width = config.width.clamp(1, MAX_DIMENSION);
        og.height = config.height.clamp(1, MAX_DIMENSION);
        og.background = parse_hex_color(&config.background).unwrap_or([0x1a, 0x1a, 0x2e]);
        og.title_color = parse_hex_color(&config.title_color).unwrap_or([0xff, 0xff, 0xff]);
        og.subtitle_color = parse_hex_color(&config.subtitle_color).unwrap_or([0xe0, 0xe0, 0xe0]);
        if !config.font_path.is_empty() {
            let path = PathBuf::from(&config.font_path);
            if validate_user_path(&path).is_ok() {
                og.font_path = Some(path);
            }
        }
        og.title_size = sanitize_font_size(config.title_size);
        og.subtitle_size = sanitize_font_size(config.subtitle_size);
        og.format = config.output_format();
        og
    }

    /// Rebuild from a cached [`OgImageSpec`]. Paths in the spec are
    /// validated the same way as builder paths, so a tampered
    /// cache file cannot smuggle a `..` path into a render. The
    /// spec's `quality` field folds into `Format::Jpeg { quality }`
    /// (clamped to 1-100); for a non-JPEG format it is dropped, so
    /// a spec written with a non-JPEG format and quality ≠ 90
    /// re-emits quality 90 and its cache key changes — an orphaned
    /// cache entry, regenerated under the new key.
    pub fn from_spec(spec: &OgImageSpec) -> Result<Self, ImageError> {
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
        og.format = spec.format.with_quality(spec.quality.clamp(1, 100));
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
            quality: self.format.quality().unwrap_or(90),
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

    /// Width and height together.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.width = width.clamp(1, MAX_DIMENSION);
        self.height = height.clamp(1, MAX_DIMENSION);
        self
    }

    /// Background colour as `#rrggbb` (or `#rgb`).
    pub fn background(mut self, color: &str) -> Result<Self, ImageError> {
        self.background = parse_hex_color(color)?;
        Ok(self)
    }

    /// Title colour as `#rrggbb` (or `#rgb`).
    pub fn title_color(mut self, color: &str) -> Result<Self, ImageError> {
        self.title_color = parse_hex_color(color)?;
        Ok(self)
    }

    /// Subtitle colour as `#rrggbb` (or `#rgb`).
    pub fn subtitle_color(mut self, color: &str) -> Result<Self, ImageError> {
        self.subtitle_color = parse_hex_color(color)?;
        Ok(self)
    }

    /// Path to the TTF font used for raster rendering. An explicit
    /// font that cannot be read or parsed is an error, never a
    /// silent fallback.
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

    /// A background image, cover-fitted to the canvas and darkened
    /// (×0.45) so the title stays readable. Transparent areas
    /// flatten over black.
    pub fn background_image(mut self, path: impl Into<PathBuf>) -> Self {
        self.background_image = Some(path.into());
        self
    }

    /// Output format for [`OgImage::render`] and [`OgImage::save`]
    /// when the file extension does not name one. Only PNG, JPEG,
    /// WebP, and SVG render; anything else fails at render time
    /// with [`ImageError::UnsupportedFormat`]. JPEG quality lives
    /// in `Format::Jpeg { quality }`.
    pub fn format(mut self, format: Format) -> Self {
        self.format = format;
        self
    }

    /// Horizontal text alignment: left, center (the default), or
    /// right.
    pub fn align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    /// Horizontal padding in pixels between the text and the
    /// canvas edge (default 96). Text wraps inside
    /// `width - 2 * padding`.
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
    pub fn get_format(&self) -> Format {
        self.format
    }

    /// The configured text alignment.
    pub fn get_align(&self) -> TextAlign {
        self.align
    }
}

impl OgImage {
    /// Render in the configured format. Only PNG, JPEG, WebP, and
    /// SVG render; a configured GIF/BMP/TIFF/ICO/AVIF fails with
    /// [`ImageError::UnsupportedFormat`].
    pub fn render(&self) -> Result<Vec<u8>, ImageError> {
        self.render_as(self.format)
    }

    /// Render as a specific format (PNG, JPEG, WebP, or SVG),
    /// whatever format was configured.
    pub fn render_as(&self, format: Format) -> Result<Vec<u8>, ImageError> {
        match format {
            Format::Png | Format::Jpeg { .. } | Format::WebP => self.render_image()?.encode(format),
            Format::Svg => Ok(self.to_svg()?.into_bytes()),
            other => Err(ImageError::UnsupportedFormat(other.to_string())),
        }
    }

    /// Render as SVG text. Text is XML-escaped; a background image
    /// is embedded as a PNG data URI.
    pub fn to_svg(&self) -> Result<String, ImageError> {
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
            TextAlign::Left => (self.padding.to_string(), "start"),
            TextAlign::Center => ((self.width / 2).to_string(), "middle"),
            TextAlign::Right => (self.width.saturating_sub(self.padding).to_string(), "end"),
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
        if let Some(path) = &self.background_image {
            let uri = self.render_background(path)?.data_url(Format::Png)?;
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

    /// Render and write to a file, creating parent directories.
    /// Returns the path written. The extension names the format
    /// only when it is `png`, `jpg`, `jpeg`, `webp`, or `svg`
    /// (JPEG uses the configured format's quality, or 90);
    /// any other extension — `gif`, `bmp`, none — writes the
    /// configured format instead. This allowlist is narrower than
    /// [`Format::from_path`] on purpose: the preset renders only
    /// those four formats.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<PathBuf, ImageError> {
        let path = path.as_ref();
        let format = save_format_for_path(path, self.format);
        let bytes = self.render_as(format)?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        write_atomically(path, &bytes)?;
        Ok(path.to_path_buf())
    }

    /// SHA-256 over the spec JSON and, when a background image is
    /// set, its file contents (or its path when unreadable).
    /// Byte-identical to `rupirate-og-image` 0.3 for the same
    /// inputs, so cached files and URLs keep working.
    pub fn cache_key(&self) -> String {
        let spec_json = serde_json::to_string(&self.spec()).unwrap_or_default();
        let mut hasher = sha2::Sha256::new();
        hasher.update(spec_json.as_bytes());
        if let Some(path) = &self.background_image {
            // Validate and cap the read: cache_key runs before
            // render's own validation, and an unbounded fs::read
            // of a huge/growing/FIFO background would exhaust
            // memory just to compute a hash. Files within the cap
            // hash exactly as before; past it, the capped prefix
            // plus a marker stands in.
            let read = if validate_user_path(path).is_ok() {
                crate::text::read_capped(path, MAX_BACKGROUND_HASH_BYTES)
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "invalid background path",
                ))
            };
            match read {
                Ok(bytes) => {
                    hasher.update(sha2::Sha256::digest(&bytes));
                    if bytes.len() > MAX_BACKGROUND_HASH_BYTES {
                        hasher.update(b"rupirate:background-over-hash-cap");
                    }
                }
                Err(_) => {
                    hasher.update(path.to_string_lossy().as_bytes());
                }
            }
        }
        hex_encode(&hasher.finalize())
    }

    /// The cache file name for this image: `<cache_key>.<ext>`.
    pub fn cache_file_name(&self) -> String {
        format!("{}.{}", self.cache_key(), self.format.extension())
    }

    /// Write the image into `cache_dir` if it is not already
    /// there, with a `<hash>.json` spec sidecar the serving route
    /// uses to regenerate it. Returns the image path. The spec is
    /// written first and removed again when rendering fails, so a
    /// failed generate never leaves a regenerable spec without an
    /// image.
    pub fn generate_cached(&self, cache_dir: impl AsRef<Path>) -> Result<PathBuf, ImageError> {
        let cache_dir = cache_dir.as_ref();
        std::fs::create_dir_all(cache_dir)?;
        let file_name = self.cache_file_name();
        let image_path = cache_dir.join(&file_name);
        // A planted symlink in the cache dir must never be served
        // as the cached image or written through to its target.
        remove_symlink(&image_path);
        if image_path.is_file() {
            return Ok(image_path);
        }
        let spec_path = cache_dir.join(format!("{}.json", self.cache_key()));
        let spec_json = serde_json::to_string_pretty(&self.spec())
            .map_err(|e| ImageError::InvalidCacheEntry(e.to_string()))?;
        remove_symlink(&spec_path);
        write_atomically(&spec_path, spec_json.as_bytes())?;
        match self.render() {
            Ok(bytes) => {
                remove_symlink(&image_path);
                write_atomically(&image_path, &bytes)?;
                Ok(image_path)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&spec_path);
                Err(e)
            }
        }
    }

    /// The public URL for this image's cached file, under
    /// `base_url` (e.g. `https://example.com`):
    /// `{base}/og-image/{hash}.{ext}`.
    pub fn image_url(&self, base_url: &str) -> String {
        format!(
            "{}/og-image/{}",
            base_url.trim_end_matches('/'),
            self.cache_file_name()
        )
    }

    /// The `og:image`, `twitter:image`, and `twitter:card` meta
    /// tags for this image's cached file, for a page's `<head>`.
    /// The URL is escaped for the attribute.
    pub fn meta_tags(&self, base_url: &str) -> String {
        Self::meta_tags_for(&self.image_url(base_url))
    }

    /// The same three meta tags for an already-known image URL
    /// (for example an image rendered elsewhere, such as a
    /// Browsershot HTML screenshot, or an external image URL
    /// passed through unchanged).
    pub fn meta_tags_for(image_url: &str) -> String {
        let url = escape_xml(image_url);
        format!(
            "<meta property=\"og:image\" content=\"{url}\" />\n<meta property=\"twitter:image\" content=\"{url}\" />\n<meta name=\"twitter:card\" content=\"summary_large_image\" />\n"
        )
    }

    /// The text column width in pixels: canvas minus padding on
    /// both sides.
    fn inner_width(&self) -> u32 {
        self.width
            .saturating_sub(self.padding.saturating_mul(2))
            .max(1)
    }

    fn load_font(&self) -> Result<Font, ImageError> {
        match &self.font_path {
            Some(path) => Font::load(path),
            None => Font::system(),
        }
    }

    fn render_background(&self, path: &Path) -> Result<Image, ImageError> {
        validate_user_path(path)?;
        let image = Image::open_with_limits(
            path,
            Limits::new(MAX_BG_DIMENSION, MAX_BG_DIMENSION, MAX_BG_PIXELS),
        )?;
        Ok(image
            .cover(self.width, self.height)
            .flatten([0, 0, 0])
            .scale_rgb(0.45))
    }

    fn render_image(&self) -> Result<Image, ImageError> {
        validate_text(&self.title, self.subtitle.as_deref())?;
        let font = self.load_font()?;
        let mut image = match &self.background_image {
            Some(path) => self.render_background(path)?,
            None => Image::solid(self.width, self.height, self.background),
        };
        let inner = self.inner_width();
        let title_lines = font.wrap(&self.title, self.title_size, inner);
        let subtitle_lines = self
            .subtitle
            .as_deref()
            .map_or_else(Vec::new, |s| font.wrap(s, self.subtitle_size, inner));

        let line_gap = 14.0;
        let title_height =
            title_lines.len() as f32 * (font.line_height(self.title_size) + line_gap) - line_gap;
        let subtitle_height = subtitle_lines.len() as f32
            * (font.line_height(self.subtitle_size) + line_gap)
            - line_gap;
        let gap = if subtitle_lines.is_empty() { 0.0 } else { 28.0 };
        let block_height = title_height + gap + subtitle_height;
        let mut y = (self.height as f32 - block_height) / 2.0;

        for line in &title_lines {
            let x = self.line_x(font.measure(line, self.title_size));
            image = image.draw_text(
                line,
                x,
                y + font.ascent(self.title_size),
                &font,
                self.title_size,
                self.title_color,
            );
            y += font.line_height(self.title_size) + line_gap;
        }
        y += gap;
        for line in &subtitle_lines {
            let x = self.line_x(font.measure(line, self.subtitle_size));
            image = image.draw_text(
                line,
                x,
                y + font.ascent(self.subtitle_size),
                &font,
                self.subtitle_size,
                self.subtitle_color,
            );
            y += font.line_height(self.subtitle_size) + line_gap;
        }
        // Encode from RGB8, as the pre-merge preset did, so PNG /
        // JPEG / WebP bytes match the old pipeline for the same
        // pixels.
        Ok(Image::from_dynamic(image::DynamicImage::ImageRgb8(
            image.into_inner().to_rgb8(),
        )))
    }

    /// Left edge for a line of the given pixel width, per
    /// alignment.
    fn line_x(&self, line_width: f32) -> f32 {
        match self.align {
            TextAlign::Left => self.padding as f32,
            TextAlign::Center => (self.width as f32 - line_width) / 2.0,
            TextAlign::Right => self.width as f32 - self.padding as f32 - line_width,
        }
    }
}

/// The format [`OgImage::save`] writes for `path`: the extension
/// when it is one of the preset's renderable formats, otherwise
/// the configured format.
fn save_format_for_path(path: &Path, configured: Format) -> Format {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => Format::Png,
        "jpg" | "jpeg" => Format::Jpeg {
            quality: configured.quality().unwrap_or(90),
        },
        "webp" => Format::WebP,
        "svg" => Format::Svg,
        _ => configured,
    }
}

/// Parse `#rrggbb`, `rrggbb`, or `#rgb` into an RGB triple.
pub(crate) fn parse_hex_color(color: &str) -> Result<[u8; 3], ImageError> {
    let hex = color.strip_prefix('#').unwrap_or(color);
    let expanded;
    let hex = if hex.len() == 3 {
        expanded = hex.chars().flat_map(|c| [c, c]).collect::<String>();
        &expanded
    } else {
        hex
    };
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ImageError::InvalidColor(color.to_string()));
    }
    let channel = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&hex[range], 16).map_err(|_| ImageError::InvalidColor(color.to_string()))
    };
    Ok([channel(0..2)?, channel(2..4)?, channel(4..6)?])
}

/// `#rrggbb` for an RGB triple (lowercase, as spec JSON and SVG
/// have always written it).
pub(crate) fn rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// XML-escape text for SVG and meta tags, dropping C0 control
/// characters (except tab/newline/carriage return) that are
/// illegal in XML.
pub(crate) fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn validate_text(title: &str, subtitle: Option<&str>) -> Result<(), ImageError> {
    if title.chars().count() > MAX_TEXT_LEN {
        return Err(ImageError::TextTooLong(MAX_TEXT_LEN));
    }
    if let Some(s) = subtitle {
        if s.chars().count() > MAX_TEXT_LEN {
            return Err(ImageError::TextTooLong(MAX_TEXT_LEN));
        }
    }
    Ok(())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Character-count word wrap for SVG layout (no font metrics in
/// SVG text).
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

#[cfg(test)]
mod tests {
    use image::GenericImageView as _;

    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rupirate-og-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn tiny_png_bytes() -> Vec<u8> {
        let img = image::RgbImage::new(4, 4);
        let mut buf = std::io::Cursor::new(Vec::new());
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
        assert_eq!(parse_hex_color("#1a1a2e").unwrap(), [0x1a, 0x1a, 0x2e]);
        assert_eq!(parse_hex_color("ffffff").unwrap(), [0xff, 0xff, 0xff]);
        assert_eq!(parse_hex_color("#fff").unwrap(), [0xff, 0xff, 0xff]);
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
        let candidates = Font::system_candidates();
        if !candidates.iter().any(|p| p.exists()) {
            // No font on this machine: PNG rendering is honestly unavailable.
            return;
        }
        let png = OgImage::new()
            .title("How Counting Started")
            .subtitle("A story in six minutes")
            .render_as(Format::Png)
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
            .render_as(Format::Png)
            .unwrap_err();
        assert!(matches!(err, ImageError::FontUnreadable { .. }));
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
            .render_as(Format::Png)
            .unwrap_err();
        assert!(matches!(err, ImageError::InvalidPath(_)));
    }

    #[test]
    fn parent_dir_in_font_path_is_rejected() {
        let err = OgImage::new()
            .font("../secrets/font.ttf")
            .render_as(Format::Png)
            .unwrap_err();
        assert!(matches!(err, ImageError::InvalidPath(_)));
    }

    #[test]
    fn oversized_title_is_rejected() {
        let title: String = "x".repeat(MAX_TEXT_LEN + 1);
        let err = OgImage::new().title(title).to_svg().unwrap_err();
        assert!(matches!(err, ImageError::TextTooLong(_)));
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
        let err = OgImage::new()
            .font(&path)
            .render_as(Format::Png)
            .unwrap_err();
        assert!(matches!(err, ImageError::FontTooLarge(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extreme_aspect_background_does_not_explode_the_resize() {
        // A crafted 8192x1 background is tiny to decode, but the old
        // resize-then-crop code asked for a 5,160,960x630 resize (~9.7 GiB).
        // Crop-first must render it at canvas size instead.
        if !Font::system_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let dir = test_dir("bg-wide");
        let path = dir.join("wide.png");
        let img = image::RgbImage::new(8192, 1);
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&path, buf.into_inner()).unwrap();
        let png = OgImage::new()
            .title("ok")
            .background_image(&path)
            .render_as(Format::Png)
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
            .render_as(Format::Png);
        let _ = std::fs::remove_dir_all(&dir);
        if Font::system_candidates().iter().any(|p| p.exists()) {
            png.expect("background + font render");
        }
    }

    #[test]
    fn format_names_and_mime_types() {
        // The preset renders PNG/JPEG/WebP/SVG only; the unified
        // `Format` knows more, and `is_encodable` states the rule
        // the preset's render allowlist narrows further.
        assert_eq!(Format::from_name("png"), Some(Format::Png));
        assert_eq!(Format::from_name("JPG"), Some(Format::Jpeg { quality: 90 }));
        assert_eq!(
            Format::from_name("jpeg"),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(Format::from_name("webp"), Some(Format::WebP));
        assert_eq!(Format::from_name("svg"), Some(Format::Svg));
        assert_eq!(Format::from_name("gif"), Some(Format::Gif));
        assert_eq!(Format::Jpeg { quality: 90 }.extension(), "jpg");
        assert_eq!(Format::Jpeg { quality: 90 }.mime_type(), "image/jpeg");
        assert_eq!(Format::Svg.mime_type(), "image/svg+xml");
        assert!(Format::Svg.is_vector());
        assert!(!Format::Png.is_vector());
        assert!(!Format::Svg.is_encodable());
        assert!(matches!(
            OgImage::new().title("x").render_as(Format::Gif),
            Err(ImageError::UnsupportedFormat(_))
        ));
        assert!(matches!(
            OgImage::new().title("x").render_as(Format::Avif),
            Err(ImageError::UnsupportedFormat(_))
        ));
    }

    #[test]
    fn jpeg_and_webp_renders_have_the_right_magic_bytes() {
        if !Font::system_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let og = OgImage::new().title("How Counting Started");
        let jpeg = og
            .render_as(Format::Jpeg { quality: 90 })
            .expect("jpeg render");
        assert_eq!(&jpeg[0..3], b"\xff\xd8\xff");
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!(img.width(), 1200);
        assert_eq!(img.height(), 630);

        let webp = og.render_as(Format::WebP).expect("webp render");
        assert_eq!(&webp[0..4], b"RIFF");
        assert_eq!(&webp[8..12], b"WEBP");
        let img = image::load_from_memory(&webp).unwrap();
        assert_eq!(img.dimensions(), (1200, 630));
    }

    #[test]
    fn render_dispatches_on_the_configured_format() {
        if !Font::system_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let jpeg = OgImage::new()
            .title("x")
            .format(Format::Jpeg { quality: 90 })
            .render()
            .unwrap();
        assert_eq!(&jpeg[0..3], b"\xff\xd8\xff");

        let svg = OgImage::new()
            .title("x")
            .format(Format::Svg)
            .render()
            .unwrap();
        assert!(svg.starts_with(b"<svg"));
    }

    #[test]
    fn quality_lives_in_the_jpeg_format() {
        // `quality()`/`get_quality()`/`format_name()`/`align_name()`
        // died in the merge: quality is `Format::Jpeg { quality }`,
        // names parse through `Format::from_name` /
        // `TextAlign::from_name` (the command keeps its allowlist).
        assert_eq!(
            OgImage::new()
                .format(Format::Jpeg { quality: 42 })
                .get_format(),
            Format::Jpeg { quality: 42 }
        );
        assert_eq!(
            Format::Jpeg { quality: 90 }.with_quality(0),
            Format::Jpeg { quality: 1 }
        );
        assert_eq!(
            Format::Jpeg { quality: 90 }.with_quality(255),
            Format::Jpeg { quality: 100 }
        );
        assert_eq!(TextAlign::from_name("sideways"), None);
        assert_eq!(
            OgImage::new().align(TextAlign::Left).get_align(),
            TextAlign::Left
        );
    }

    #[test]
    fn subtitle_and_size_set_the_preset() {
        // `make()`/`description()` aliases died in the merge.
        let og = OgImage::new().subtitle("A story in six minutes");
        assert_eq!(og.get_subtitle(), Some("A story in six minutes"));
        let sized = OgImage::new().size(800, 400);
        assert_eq!((sized.get_width(), sized.get_height()), (800, 400));
    }

    #[test]
    fn svg_alignment_moves_the_text_anchor() {
        let left = OgImage::new()
            .title("Hi")
            .align(TextAlign::Left)
            .to_svg()
            .unwrap();
        assert!(left.contains("x=\"96\""));
        assert!(left.contains("text-anchor=\"start\""));
        let right = OgImage::new()
            .title("Hi")
            .align(TextAlign::Right)
            .to_svg()
            .unwrap();
        assert!(right.contains("x=\"1104\""));
        assert!(right.contains("text-anchor=\"end\""));
        let padded = OgImage::new()
            .title("Hi")
            .align(TextAlign::Left)
            .padding(40)
            .to_svg()
            .unwrap();
        assert!(padded.contains("x=\"40\""));
        // Padding wider than the canvas must not underflow the x position.
        let narrow = OgImage::new()
            .title("Hi")
            .size(100, 60)
            .padding(500)
            .align(TextAlign::Right)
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
        assert!(matches!(err, ImageError::Unreadable { .. }));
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
        // Quality 255 on a PNG spec is dropped (non-JPEG): the
        // re-emitted spec quality is 90. Documented exception.
        assert_eq!(og.spec().quality, 90);
        // Padding u32::MAX used to overflow `2 * padding` in inner_width.
        if Font::system_candidates().iter().any(|p| p.exists()) {
            og.render_as(Format::Png).expect("extreme padding renders");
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
        if Font::system_candidates().iter().any(|p| p.exists()) {
            og.render_as(Format::Png).expect("clamped render");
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
                .format(Format::Jpeg { quality: 90 })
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
                .format(Format::Jpeg { quality: 90 })
                .cache_file_name(),
            format!(
                "{}.jpg",
                OgImage::new()
                    .title("Hello")
                    .format(Format::Jpeg { quality: 90 })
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
        let mut buf = std::io::Cursor::new(Vec::new());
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
        if !Font::system_candidates().iter().any(|p| p.exists()) {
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
        assert!(matches!(err, ImageError::TextTooLong(_)));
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
            .format(Format::Jpeg { quality: 70 })
            .align(TextAlign::Right)
            .padding(12);
        let rebuilt = OgImage::from_spec(&og.spec()).unwrap();
        assert_eq!(rebuilt.cache_key(), og.cache_key());
        // A non-JPEG spec carrying quality != 90 (reachable via the
        // old `quality()` on PNG) re-emits quality 90, so its cache
        // key changes: the documented orphaned-entry exception.
        let mut spec = OgImage::new().title("Hi").format(Format::WebP).spec();
        spec.quality = 70;
        let rebuilt = OgImage::from_spec(&spec).unwrap();
        assert_eq!(rebuilt.spec().quality, 90);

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
        if !Font::system_candidates().iter().any(|p| p.exists()) {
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

    #[test]
    fn golden_spec_json_and_cache_keys_match_og_image_0_3() {
        // Golden fixtures captured from rupirate-og-image 0.3.0
        // before the merge: spec JSON and cache_key() must stay
        // byte-identical so cached files and URLs keep working.
        let cases: Vec<(OgImage, &str, &str)> = vec![
            (
                OgImage::new().title("Hello").subtitle("World"),
                r##"{"title":"Hello","subtitle":"World","width":1200,"height":630,"background":"#1a1a2e","title_color":"#ffffff","subtitle_color":"#e0e0e0","font_path":null,"title_size":72.0,"subtitle_size":36.0,"background_image":null,"format":"Png","quality":90,"align":"Center","padding":96}"##,
                "8f3258a83fe1d8d8770c5e4a969520919526c7c4bc550522f5a1f3d76932d15b",
            ),
            (
                OgImage::new()
                    .title("Hello")
                    .format(Format::Jpeg { quality: 42 }),
                r##"{"title":"Hello","subtitle":null,"width":1200,"height":630,"background":"#1a1a2e","title_color":"#ffffff","subtitle_color":"#e0e0e0","font_path":null,"title_size":72.0,"subtitle_size":36.0,"background_image":null,"format":"Jpeg","quality":42,"align":"Center","padding":96}"##,
                "12d995157d7f4861d0222117119ddf7116d01360137727ad71ef69019c95d010",
            ),
            (
                OgImage::new().title("Hello").format(Format::WebP),
                r##"{"title":"Hello","subtitle":null,"width":1200,"height":630,"background":"#1a1a2e","title_color":"#ffffff","subtitle_color":"#e0e0e0","font_path":null,"title_size":72.0,"subtitle_size":36.0,"background_image":null,"format":"WebP","quality":90,"align":"Center","padding":96}"##,
                "13111b81ab74f62942a356f24969d2bdc06af2e9a6c253bfc26adbb54fcae46d",
            ),
            (
                OgImage::new()
                    .title("Hello <World> & Friends")
                    .subtitle("A subtitle")
                    .format(Format::Svg)
                    .align(TextAlign::Left)
                    .padding(40)
                    .size(800, 400),
                r##"{"title":"Hello <World> & Friends","subtitle":"A subtitle","width":800,"height":400,"background":"#1a1a2e","title_color":"#ffffff","subtitle_color":"#e0e0e0","font_path":null,"title_size":72.0,"subtitle_size":36.0,"background_image":null,"format":"Svg","quality":90,"align":"Left","padding":40}"##,
                "79a31f93ec2ecb8ed5a49a4e03312f75fcea8a2443a61ed13ca3c0aab45a48da",
            ),
            (
                OgImage::new()
                    .title("T")
                    .subtitle("S")
                    .size(800, 400)
                    .background("#112233")
                    .unwrap()
                    .title_color("#ff0000")
                    .unwrap()
                    .subtitle_color("#00ff00")
                    .unwrap()
                    .title_size(48.5)
                    .subtitle_size(24.0)
                    .format(Format::Jpeg { quality: 42 })
                    .align(TextAlign::Right)
                    .padding(12),
                r##"{"title":"T","subtitle":"S","width":800,"height":400,"background":"#112233","title_color":"#ff0000","subtitle_color":"#00ff00","font_path":null,"title_size":48.5,"subtitle_size":24.0,"background_image":null,"format":"Jpeg","quality":42,"align":"Right","padding":12}"##,
                "c29f8df5c07485cf7d37b1857bb2fa613c0a0a957ea7eeb1811d9f75a2ff74ce",
            ),
        ];
        for (og, spec_json, key) in cases {
            assert_eq!(serde_json::to_string(&og.spec()).unwrap(), spec_json);
            assert_eq!(og.cache_key(), key);
            // Old spec JSON parses and rebuilds to the same key.
            let spec: OgImageSpec = serde_json::from_str(spec_json).unwrap();
            assert_eq!(OgImage::from_spec(&spec).unwrap().cache_key(), key);
        }
    }

    #[test]
    fn golden_svg_matches_og_image_0_3() {
        let svg = OgImage::new()
            .title("Hello <World> & Friends")
            .subtitle("A subtitle")
            .to_svg()
            .unwrap();
        assert_eq!(
            svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1200\" height=\"630\" viewBox=\"0 0 1200 630\">\n<rect width=\"1200\" height=\"630\" fill=\"#1a1a2e\"/>\n<text x=\"600\" y=\"308\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"72\" font-weight=\"bold\" fill=\"#ffffff\">Hello &lt;World&gt; &amp; Friends</text>\n<text x=\"600\" y=\"423\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"36\" fill=\"#e0e0e0\">A subtitle</text>\n</svg>\n"
        );
    }

    #[test]
    fn golden_png_matches_og_image_0_3() {
        // Captured from rupirate-og-image 0.3.0 with the DejaVu
        // Sans Bold system font; skipped where that exact font is
        // not the first candidate present.
        let first = Font::system_candidates().into_iter().next().unwrap();
        if !first.exists() {
            return;
        }
        let png = OgImage::new()
            .title("How Counting Started")
            .subtitle("A story in six minutes")
            .render_as(Format::Png)
            .unwrap();
        assert_eq!(png.len(), 35987);
        let mut hash: u64 = 1469598103934665603;
        for byte in &png {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(1099511628211);
        }
        assert_eq!(format!("{hash:016x}"), "d6db37aed1389351");
    }

    #[test]
    fn save_with_unrenderable_extension_uses_configured_format() {
        // The trap: `Format::from_path("x.gif")` is `Some(Gif)`,
        // but the preset must write its configured format, as
        // rupirate-og-image did.
        if !Font::system_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let dir = test_dir("save-gif");
        let path = OgImage::new().title("Hi").save(dir.join("og.gif")).unwrap();
        assert_eq!(&std::fs::read(&path).unwrap()[0..8], b"\x89PNG\r\n\x1a\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transparent_background_flattens_over_black() {
        if !Font::system_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let dir = test_dir("transparent-bg");
        let path = dir.join("red.png");
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 0]));
        image::DynamicImage::ImageRgba8(img)
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();
        let png = OgImage::new()
            .title("Hi")
            .background_image(&path)
            .render_as(Format::Png)
            .unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgb8();
        // Corner is far from the centered text: flattened over
        // black and darkened, not the old kept-RGB red.
        assert_eq!(*decoded.get_pixel(0, 0), image::Rgb([0, 0, 0]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_over_pixel_cap_is_rejected() {
        // 4200x4100 = 17.22M pixels > the 16,777,216 cap: rejected
        // from the header as TooLarge, before decoding.
        let dir = test_dir("bg-cap");
        let path = dir.join("huge.png");
        Image::solid(4200, 4100, [10, 20, 30])
            .save_as(&path, Format::Png)
            .unwrap();
        let err = OgImage::new()
            .title("Hi")
            .background_image(&path)
            .to_svg()
            .unwrap_err();
        assert!(matches!(err, ImageError::TooLarge { .. }), "{err:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn security_save_replaces_symlink_instead_of_following() {
        if !Font::system_candidates().iter().any(|p| p.exists()) {
            return;
        }
        let dir = test_dir("save-symlink");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"keep me").unwrap();
        let target = dir.join("og.png");
        std::os::unix::fs::symlink(&victim, &target).unwrap();
        OgImage::new().title("Hi").save(&target).unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
        assert!(!std::fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
