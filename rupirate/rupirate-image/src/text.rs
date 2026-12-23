//! Text rendering: the generic primitive behind the Open Graph
//! preset, available on its own with the `text` feature.
//!
//! [`Font`] loads a TrueType/OpenType font (explicit path, bytes,
//! or system discovery), measures and wraps text, and
//! [`Image::draw_text`] rasterizes one line onto an image with
//! kerning and coverage blending. Font sizes are sanitized to
//! 8–512px everywhere, so a hostile size from config or a cache
//! spec cannot panic the glyph rasterizer.

use std::path::{Path, PathBuf};

use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont as _};

use crate::{Image, ImageError};

/// Font files larger than this are not read (crafted TTF DoS).
pub(crate) const MAX_FONT_BYTES: usize = 16 * 1024 * 1024;

/// Read at most `cap + 1` bytes of `path`, so an oversized,
/// growing, or FIFO file is refused by the caller's length check
/// without being loaded whole first.
pub(crate) fn read_capped(path: &Path, cap: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((cap as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Horizontal text alignment inside a canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// Text starts at the left padding edge.
    Left,
    /// The default: text centered on the canvas.
    #[default]
    Center,
    /// Text ends at the right padding edge.
    Right,
}

impl TextAlign {
    /// Parse `left`, `center`/`centre`, or `right`
    /// (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "center" | "centre" => Some(Self::Center),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

impl std::fmt::Display for TextAlign {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        })
    }
}

/// A loaded TrueType/OpenType font, ready to measure, wrap, and
/// draw text.
pub struct Font {
    inner: FontVec,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font").finish_non_exhaustive()
    }
}

impl Font {
    /// Load a font from an explicit path. An explicitly configured
    /// font is a promise, not a hint: when it cannot be read,
    /// parsed, or is over the 16MiB cap, this fails loudly
    /// ([`ImageError::FontUnreadable`], [`ImageError::InvalidFont`],
    /// [`ImageError::FontTooLarge`]) instead of silently rendering
    /// in a different font. Paths containing `..` or NUL are
    /// rejected with [`ImageError::InvalidPath`].
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        let path = path.as_ref();
        validate_user_path(path)?;
        // Enforce the cap while reading: fs::read first would load
        // a huge/growing/FIFO font whole before from_bytes refused.
        let bytes = read_capped(path, MAX_FONT_BYTES).map_err(|e| ImageError::FontUnreadable {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        Self::from_bytes(bytes)
    }

    /// Load a font from bytes already in memory, under the same
    /// 16MiB cap.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, ImageError> {
        if bytes.len() > MAX_FONT_BYTES {
            return Err(ImageError::FontTooLarge(MAX_FONT_BYTES));
        }
        let inner = FontVec::try_from_vec(bytes).map_err(|_| ImageError::InvalidFont)?;
        Ok(Self { inner })
    }

    /// Discover a system font from the usual locations (DejaVu Sans
    /// on Linux, Helvetica on macOS, Arial on Windows). Unreadable,
    /// oversized, or unparsable candidates are skipped;
    /// [`ImageError::FontNotFound`] when none works.
    pub fn system() -> Result<Self, ImageError> {
        for path in Self::system_candidates() {
            let Ok(bytes) = read_capped(&path, MAX_FONT_BYTES) else {
                continue;
            };
            if bytes.len() > MAX_FONT_BYTES {
                continue;
            }
            if let Ok(font) = FontVec::try_from_vec(bytes) {
                return Ok(Self { inner: font });
            }
        }
        Err(ImageError::FontNotFound)
    }

    /// Font locations [`Font::system`] tries, in order.
    pub fn system_candidates() -> Vec<PathBuf> {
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

    /// Pixel width of `text` at `size` (sanitized to 8–512).
    pub fn measure(&self, text: &str, size: f32) -> f32 {
        let size = sanitize_font_size(size);
        let scaled = self.inner.as_scaled(PxScale::from(size));
        text.chars()
            .map(|c| scaled.h_advance(self.inner.glyph_id(c)))
            .sum()
    }

    /// Word-wrap `text` so no line is wider than `max_width`
    /// pixels at `size`. A single word wider than the limit stays
    /// on its own line (it is clipped when drawn, never split).
    pub fn wrap(&self, text: &str, size: f32, max_width: u32) -> Vec<String> {
        let size = sanitize_font_size(size);
        let limit = max_width as f32;
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut current = String::new();
            for word in paragraph.split_whitespace() {
                let candidate = if current.is_empty() {
                    word.to_string()
                } else {
                    format!("{current} {word}")
                };
                if self.measure(&candidate, size) <= limit || current.is_empty() {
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

    /// Line height in pixels at `size` (sanitized to 8–512).
    pub fn line_height(&self, size: f32) -> f32 {
        self.inner
            .as_scaled(PxScale::from(sanitize_font_size(size)))
            .height()
    }

    /// Ascent in pixels at `size`: the distance from the baseline
    /// to the top of the line. [`Image::draw_text`] takes a
    /// baseline, so a line whose top is at `y` draws at
    /// `y + font.ascent(size)`.
    pub fn ascent(&self, size: f32) -> f32 {
        self.inner
            .as_scaled(PxScale::from(sanitize_font_size(size)))
            .ascent()
    }
}

impl Image {
    /// Draw one line of `text` with its baseline at (`x`,
    /// `baseline_y`), in `rgb` at font `size` (sanitized to
    /// 8–512). Glyphs are coverage-blended with kerning; parts
    /// outside the image are clipped, never a panic. An RGB8 image
    /// stays RGB8; any other image becomes RGBA8, with alpha
    /// blended toward opaque where glyphs land.
    pub fn draw_text(
        mut self,
        text: &str,
        x: f32,
        baseline_y: f32,
        font: &Font,
        size: f32,
        rgb: [u8; 3],
    ) -> Self {
        let size = sanitize_font_size(size);
        if let image::DynamicImage::ImageRgb8(buffer) = &mut self.inner {
            let (width, height) = buffer.dimensions();
            for_each_glyph_pixel(
                text,
                font,
                size,
                x,
                baseline_y,
                width,
                height,
                |px, py, c| {
                    let pixel = buffer.get_pixel_mut(px, py);
                    for i in 0..3 {
                        pixel[i] = (pixel[i] as f32 * (1.0 - c) + rgb[i] as f32 * c) as u8;
                    }
                },
            );
            return self;
        }
        let mut rgba = self.inner.to_rgba8();
        let (width, height) = rgba.dimensions();
        for_each_glyph_pixel(
            text,
            font,
            size,
            x,
            baseline_y,
            width,
            height,
            |px, py, c| {
                let pixel = rgba.get_pixel_mut(px, py);
                for i in 0..3 {
                    pixel[i] = (pixel[i] as f32 * (1.0 - c) + rgb[i] as f32 * c) as u8;
                }
                pixel[3] = (pixel[3] as f32 * (1.0 - c) + 255.0 * c) as u8;
            },
        );
        self.inner = image::DynamicImage::ImageRgba8(rgba);
        self
    }
}

/// Rasterize `text` with its baseline at (`x`, `y`), calling
/// `paint(px, py, coverage)` for every covered pixel inside a
/// `width` x `height` canvas. Kerning is applied between glyphs.
#[allow(clippy::too_many_arguments)]
fn for_each_glyph_pixel(
    text: &str,
    font: &Font,
    size: f32,
    x: f32,
    y: f32,
    width: u32,
    height: u32,
    mut paint: impl FnMut(u32, u32, f32),
) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    let scale = PxScale::from(size);
    let scaled = font.inner.as_scaled(scale);
    let mut cursor_x = x;
    let mut prev: Option<ab_glyph::GlyphId> = None;
    for c in text.chars() {
        let id = font.inner.glyph_id(c);
        if let Some(previous) = prev {
            cursor_x += scaled.kern(previous, id);
        }
        let glyph = id.with_scale_and_position(scale, ab_glyph::Point { x: cursor_x, y });
        if let Some(outlined) = font.inner.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px < 0 || py < 0 || px as u32 >= width || py as u32 >= height {
                    return;
                }
                paint(px as u32, py as u32, coverage);
            });
        }
        cursor_x += scaled.h_advance(id);
        prev = Some(id);
    }
}

/// Font sizes from config, a cache spec, or the builder are clamped
/// to 8–512px. A huge size (e.g. `1e30` in a tampered cache spec,
/// or `OG_IMAGE_TITLE_SIZE=1e30`) panics inside the glyph
/// rasterizer, so non-finite values fall back to 8 instead of
/// reaching it.
pub(crate) fn sanitize_font_size(size: f32) -> f32 {
    if size.is_finite() {
        size.clamp(8.0, 512.0)
    } else {
        8.0
    }
}

/// Reject paths that can escape intended directories (`..`) or
/// embed NUL.
pub(crate) fn validate_user_path(path: &Path) -> Result<(), ImageError> {
    let lossy = path.to_string_lossy();
    if lossy.contains('\0') {
        return Err(ImageError::InvalidPath("path must not contain NUL".into()));
    }
    for component in path.components() {
        if component == std::path::Component::ParentDir {
            return Err(ImageError::InvalidPath("path must not contain ..".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system_font() -> Option<Font> {
        Font::system().ok()
    }

    #[test]
    fn text_align_parses() {
        assert_eq!(TextAlign::from_name("left"), Some(TextAlign::Left));
        assert_eq!(TextAlign::from_name("RIGHT"), Some(TextAlign::Right));
        assert_eq!(TextAlign::from_name("centre"), Some(TextAlign::Center));
        assert_eq!(TextAlign::from_name("middle"), None);
        assert_eq!(TextAlign::default(), TextAlign::Center);
    }

    #[test]
    fn explicit_missing_font_is_an_error_not_a_silent_fallback() {
        let err = Font::load("/nonexistent/font.ttf").unwrap_err();
        assert!(matches!(err, ImageError::FontUnreadable { .. }));
        let err = Font::load("../secrets/font.ttf").unwrap_err();
        assert!(matches!(err, ImageError::InvalidPath(_)));
        assert!(matches!(
            Font::from_bytes(vec![0u8; 32]).unwrap_err(),
            ImageError::InvalidFont
        ));
    }

    #[test]
    fn draw_text_changes_pixels_and_clips() {
        let Some(font) = system_font() else { return };
        let image = Image::solid(200, 80, [0, 0, 0]).draw_text(
            "Hello",
            10.0,
            50.0,
            &font,
            40.0,
            [255, 255, 255],
        );
        assert_eq!(image.dimensions(), (200, 80));
        let changed = (0..80).any(|y| (0..200).any(|x| image.pixel(x, y)[0] > 0));
        assert!(changed, "glyphs landed");
        // Partly and fully off-canvas text clips, never panics.
        let image = Image::solid(50, 50, [0, 0, 0])
            .draw_text("Hello", -30.0, 25.0, &font, 40.0, [255, 0, 0])
            .draw_text("Hello", 500.0, 500.0, &font, 40.0, [255, 0, 0])
            .draw_text("Hello", f32::NAN, f32::INFINITY, &font, 1e30, [255, 0, 0]);
        assert_eq!(image.dimensions(), (50, 50));
    }

    #[test]
    fn measure_and_wrap_use_font_metrics() {
        let Some(font) = system_font() else { return };
        assert!(font.measure("Hello", 40.0) > font.measure("Hi", 40.0));
        assert!(font.line_height(40.0) > 0.0);
        assert!(font.ascent(40.0) > 0.0);
        let lines = font.wrap("one two three four five six", 40.0, 120);
        assert!(lines.len() >= 2);
        for line in &lines {
            assert!(font.measure(line, 40.0) <= 120.0 || !line.contains(' '));
        }
    }
}
