use crate::color::Color;
use crate::error::{CodesError, Result};
use crate::png;

/// The largest output dimension, in pixels, either builder will
/// produce. A code larger than this is a denial-of-service vector
/// (the pixel buffer alone is tens of megabytes), not a use case;
/// SVG scales freely at any display size.
pub const MAX_SIZE: u32 = 4096;

/// The largest quiet-zone margin, in modules or bar units.
pub const MAX_MARGIN: u32 = 64;

/// Validates a requested pixel size.
pub(crate) fn check_size(size: u32, what: &str) -> Result<()> {
    if !(16..=MAX_SIZE).contains(&size) {
        return Err(CodesError::new(format!(
            "{what} must be between 16 and {MAX_SIZE} pixels"
        )));
    }
    Ok(())
}

/// Validates a quiet-zone margin.
pub(crate) fn check_margin(margin: u32) -> Result<()> {
    if margin > MAX_MARGIN {
        return Err(CodesError::new(format!(
            "margin must be at most {MAX_MARGIN} modules"
        )));
    }
    Ok(())
}

/// Foreground and background must differ enough for a scanner to
/// read. A transparent background skips the check, because what is
/// behind the code is the caller's surface.
pub(crate) fn check_contrast(foreground: Color, background: Option<Color>) -> Result<()> {
    // A translucent module color composites over whatever is
    // behind the image, so its scanned contrast is unknowable.
    // Colors must be opaque; transparency is the background's
    // job, through the builders' `transparent` method.
    if foreground.a != 255 || background.is_some_and(|background| background.a != 255) {
        return Err(CodesError::new(
            "code colors must be opaque; use transparent() for a transparent background",
        ));
    }
    if let Some(background) = background {
        if (foreground.luminance() - background.luminance()).abs() < 0.15 {
            return Err(CodesError::new(
                "the foreground and background colors are too close for a scanner to read",
            ));
        }
    }
    Ok(())
}

/// Escapes text for XML content. Human-readable barcode text is
/// caller input; it reaches the SVG only through here.
pub(crate) fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control characters even as
            // character references; drop them instead of emitting
            // a document parsers reject.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c if c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Renders a square module grid (`modules[y][x]`, `true` is dark)
/// to SVG. Consecutive dark modules in a row merge into one rect,
/// which keeps a dense code's SVG small.
#[allow(clippy::too_many_arguments)]
pub(crate) fn grid_svg(
    modules: &[Vec<bool>],
    size: u32,
    margin: u32,
    foreground: Color,
    background: Option<Color>,
    logo_svg: Option<&str>,
) -> String {
    let count = modules.len() as u32;
    let total = count + margin * 2;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{size}\" height=\"{size}\" viewBox=\"0 0 {total} {total}\" shape-rendering=\"crispEdges\">"
    );
    if let Some(background) = background {
        svg.push_str(&format!(
            "<rect width=\"{total}\" height=\"{total}\" fill=\"{}\"/>",
            background.to_hex()
        ));
    }
    svg.push_str(&format!("<path fill=\"{}\" d=\"", foreground.to_hex()));
    for (y, row) in modules.iter().enumerate() {
        let mut x = 0;
        while x < row.len() {
            if row[x] {
                let start = x;
                while x < row.len() && row[x] {
                    x += 1;
                }
                let run = x - start;
                svg.push_str(&format!(
                    "M{} {}h{}v1h-{}z",
                    start as u32 + margin,
                    y as u32 + margin,
                    run,
                    run
                ));
            } else {
                x += 1;
            }
        }
    }
    svg.push_str("\"/>");
    if let Some(logo) = logo_svg {
        svg.push_str(logo);
    }
    svg.push_str("</svg>");
    svg
}

/// Renders a square module grid to PNG pixels. The requested size
/// is a target: modules scale by a whole number of pixels, so the
/// image is the largest whole-module size that fits, never a
/// blurred fraction.
pub(crate) fn grid_png(
    modules: &[Vec<bool>],
    size: u32,
    margin: u32,
    foreground: Color,
    background: Option<Color>,
) -> (u32, Vec<u8>) {
    let total = modules.len() as u32 + margin * 2;
    let scale = (size / total).max(1);
    let dimension = total * scale;
    let bg = background.unwrap_or(Color::rgba(0, 0, 0, 0));
    let mut pixels = vec![0u8; dimension as usize * dimension as usize * 4];
    for y in 0..dimension {
        for x in 0..dimension {
            let module_x = x / scale;
            let module_y = y / scale;
            let dark = module_x >= margin
                && module_y >= margin
                && modules
                    .get((module_y - margin) as usize)
                    .and_then(|row| row.get((module_x - margin) as usize))
                    .copied()
                    .unwrap_or(false);
            let color = if dark { foreground } else { bg };
            let at = (y as usize * dimension as usize + x as usize) * 4;
            pixels[at..at + 4].copy_from_slice(&[color.r, color.g, color.b, color.a]);
        }
    }
    (dimension, pixels)
}

/// Renders a 1D bar pattern (`true` is a bar) to SVG, with the
/// human-readable text under the bars when asked.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bars_svg(
    bars: &[bool],
    width: u32,
    height: u32,
    margin: u32,
    foreground: Color,
    background: Option<Color>,
    text: Option<&str>,
) -> String {
    let units = bars.len() as u32 + margin * 2;
    let text_units = if text.is_some() { 12 } else { 0 };
    let view_height = 100 + text_units;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{}\" viewBox=\"0 0 {units} {view_height}\" shape-rendering=\"crispEdges\">",
        height + if text.is_some() { height / 6 } else { 0 }
    );
    if let Some(background) = background {
        svg.push_str(&format!(
            "<rect width=\"{units}\" height=\"{view_height}\" fill=\"{}\"/>",
            background.to_hex()
        ));
    }
    svg.push_str(&format!("<path fill=\"{}\" d=\"", foreground.to_hex()));
    let mut x = 0;
    while x < bars.len() {
        if bars[x] {
            let start = x;
            while x < bars.len() && bars[x] {
                x += 1;
            }
            let run = x - start;
            svg.push_str(&format!(
                "M{} 0h{}v100h-{}z",
                start as u32 + margin,
                run,
                run
            ));
        } else {
            x += 1;
        }
    }
    svg.push_str("\"/>");
    if let Some(text) = text {
        // Monospace glyphs are about 0.6em wide; shrink the font
        // so a long content fits the bar width instead of
        // overflowing the viewBox and clipping.
        let fit = f64::from(units) / (0.6 * text.chars().count().max(1) as f64);
        let font_size = fit.min(10.0);
        svg.push_str(&format!(
            "<text x=\"{}\" y=\"110\" font-family=\"monospace\" font-size=\"{font_size:.1}\" text-anchor=\"middle\" fill=\"{}\">{}</text>",
            units / 2,
            foreground.to_hex(),
            escape_xml(text)
        ));
    }
    svg.push_str("</svg>");
    svg
}

/// Renders a 1D bar pattern to PNG pixels. Bar units scale by a
/// whole number of pixels, like the QR grid.
pub(crate) fn bars_png(
    bars: &[bool],
    width: u32,
    height: u32,
    margin: u32,
    foreground: Color,
    background: Option<Color>,
) -> (u32, u32, Vec<u8>) {
    let units = bars.len() as u32 + margin * 2;
    let scale = (width / units).max(1);
    let dimension = units * scale;
    let bg = background.unwrap_or(Color::rgba(0, 0, 0, 0));
    let mut pixels = vec![0u8; dimension as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..dimension {
            let unit = x / scale;
            let dark =
                unit >= margin && bars.get((unit - margin) as usize).copied().unwrap_or(false);
            let color = if dark { foreground } else { bg };
            let at = (y as usize * dimension as usize + x as usize) * 4;
            pixels[at..at + 4].copy_from_slice(&[color.r, color.g, color.b, color.a]);
        }
    }
    (dimension, height, pixels)
}

pub(crate) fn encode_png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    png::encode_rgba(width, height, pixels)
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn audit_escape_xml_drops_invalid_control_refs() {
        let out = escape_xml("a\u{1}b\u{1f}c\td");
        assert!(!out.contains("&#1;"), "{out}");
        assert!(!out.contains("&#31;"), "{out}");
        assert!(out.contains("a"), "{out}");
    }
}
