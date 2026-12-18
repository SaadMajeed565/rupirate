//! The one format vocabulary for the whole package.
//!
//! [`Format`] is the superset every stage speaks: manipulation
//! encodes the raster formats, the optimizer chain additionally
//! handles SVG and AVIF files, and the Open Graph renderer produces
//! PNG/JPEG/WebP/SVG. [`Format::is_encodable`] and
//! [`Format::is_optimizable`] state which operations accept which
//! formats; asking the encoder for SVG or AVIF is an
//! [`crate::ImageError::UnsupportedFormat`] error, never a panic.
//!
//! Detection is hand-rolled magic-byte sniffing, so it works in
//! every feature configuration — including an optimize-only install
//! with no codec stack.

use std::io::Read as _;
use std::path::Path;

use crate::ImageError;

/// An image format.
///
/// The WebP variant is spelled `WebP` (the `image` crate's
/// spelling). JPEG quality lives only here, in
/// `Format::Jpeg { quality }` — there is no separate chain-state
/// quality setting anywhere in the package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Format {
    /// PNG, lossless.
    #[default]
    Png,
    /// JPEG, lossy. `quality` runs 1-100.
    Jpeg {
        /// JPEG quality, 1-100 (ignored for other formats).
        quality: u8,
    },
    /// GIF. Manipulation decodes/encodes the first frame only; the
    /// optimizer chain handles animated GIFs whole.
    Gif,
    /// WebP. The `image` crate encodes WebP losslessly; there is no
    /// quality setting.
    WebP,
    /// BMP, uncompressed.
    Bmp,
    /// TIFF. Encoded by the `image` crate; no compression options
    /// are exposed.
    Tiff,
    /// ICO. Images over 256x256 cannot be encoded as ICO, because
    /// the ICO format cannot hold them.
    Ico,
    /// SVG, vector. Not encodable from pixels (the Open Graph
    /// renderer generates SVG text); optimizable via svgo.
    Svg,
    /// AVIF. Not encodable or decodable here (that needs a heavy
    /// codec this crate does not enable); optimizable via
    /// avifdec + avifenc.
    Avif,
}

impl Format {
    /// Parse a format name: `png`, `jpg`/`jpeg`/`jpe`/`jfif`,
    /// `gif`, `webp`, `bmp`, `tif`/`tiff`, `ico`, `svg`, `avif`
    /// (case-insensitive, with an optional leading dot and
    /// surrounding whitespace, so `".JPG "` parses). JPEG without a
    /// quality uses 90.
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim().trim_start_matches('.');
        Some(match name.to_ascii_lowercase().as_str() {
            "png" => Format::Png,
            "jpg" | "jpeg" | "jpe" | "jfif" => Format::Jpeg { quality: 90 },
            "gif" => Format::Gif,
            "webp" => Format::WebP,
            "bmp" => Format::Bmp,
            "tif" | "tiff" => Format::Tiff,
            "ico" => Format::Ico,
            "svg" => Format::Svg,
            "avif" => Format::Avif,
            _ => return None,
        })
    }

    /// Detect the format of image bytes from their magic bytes, or
    /// `None` when the bytes match no known format. Detection looks
    /// at content, not at any file name, so a PNG renamed to `.jpg`
    /// still detects as PNG. A detected JPEG reports quality 90,
    /// because detection cannot read the quality it was encoded
    /// with. SVG has no magic bytes, so it is detected from a
    /// leading `<svg` tag or an XML declaration followed by `<svg`
    /// within the first kilobyte.
    pub fn detect(bytes: impl AsRef<[u8]>) -> Option<Self> {
        let bytes = bytes.as_ref();
        if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
            return Some(Format::Jpeg { quality: 90 });
        }
        if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
            return Some(Format::Png);
        }
        if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
            return Some(Format::Gif);
        }
        if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Some(Format::WebP);
        }
        if bytes.len() >= 12
            && &bytes[4..8] == b"ftyp"
            && (&bytes[8..12] == b"avif" || &bytes[8..12] == b"avis")
        {
            return Some(Format::Avif);
        }
        if bytes.len() >= 4 && bytes[..4] == [0x00, 0x00, 0x01, 0x00] {
            return Some(Format::Ico);
        }
        if bytes.len() >= 4 && ((&bytes[..4] == b"II*\0") || (&bytes[..4] == b"MM\0*")) {
            return Some(Format::Tiff);
        }
        // The two-byte BMP magic is weak: a text file starting with
        // "BM" would detect as BMP. Validate the header first.
        if bytes.starts_with(b"BM") && is_plausible_bmp(bytes) {
            return Some(Format::Bmp);
        }
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
        let head = head
            .trim_start_matches('\u{feff}')
            .trim_start_matches(|c: char| c.is_whitespace());
        if head.starts_with("<svg") {
            return Some(Format::Svg);
        }
        if head.starts_with("<?xml") && head.contains("<svg") {
            return Some(Format::Svg);
        }
        None
    }

    /// Detect the format of the file at `path`: sniff the contents
    /// first, so a JPEG saved as `.png` is still a JPEG. SVG has no
    /// magic bytes, so it falls back to the `.svg` extension. A
    /// file whose contents match no format (including a known
    /// extension with wrong contents, such as text saved as
    /// `.webp`) is [`ImageError::UnsupportedFormat`]; a file that
    /// cannot be opened is [`ImageError::Unreadable`].
    pub fn detect_path(path: impl AsRef<Path>) -> Result<Self, ImageError> {
        let path = path.as_ref();
        let unreadable = |source: std::io::Error| ImageError::Unreadable {
            path: path.display().to_string(),
            source: Box::new(source),
        };
        let mut file = std::fs::File::open(path).map_err(unreadable)?;
        let mut head = Vec::new();
        file.by_ref()
            .take(1024)
            .read_to_end(&mut head)
            .map_err(unreadable)?;
        if let Some(format) = Self::detect(&head) {
            return Ok(format);
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "svg" {
            return Ok(Format::Svg);
        }
        Err(ImageError::UnsupportedFormat(path.display().to_string()))
    }

    /// Map an `image` crate format to this crate's format, or
    /// `None` when this crate does not handle it (for example QOI
    /// or PNM). AVIF maps to [`Format::Avif`]: detected and
    /// optimizable, but not encodable here.
    #[cfg(feature = "manipulate")]
    pub fn from_image_format(format: image::ImageFormat) -> Option<Self> {
        Some(match format {
            image::ImageFormat::Png => Format::Png,
            image::ImageFormat::Jpeg => Format::Jpeg { quality: 90 },
            image::ImageFormat::Gif => Format::Gif,
            image::ImageFormat::WebP => Format::WebP,
            image::ImageFormat::Bmp => Format::Bmp,
            image::ImageFormat::Tiff => Format::Tiff,
            image::ImageFormat::Ico => Format::Ico,
            image::ImageFormat::Avif => Format::Avif,
            _ => return None,
        })
    }

    /// Guess the format from a file path's extension.
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        path.as_ref()
            .extension()
            .and_then(|extension| extension.to_str())
            .and_then(Format::from_name)
    }

    /// The file extension for this format.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg { .. } => "jpg",
            Format::Gif => "gif",
            Format::WebP => "webp",
            Format::Bmp => "bmp",
            Format::Tiff => "tiff",
            Format::Ico => "ico",
            Format::Svg => "svg",
            Format::Avif => "avif",
        }
    }

    /// Every file extension for this format, lower-case, without
    /// the dot (`jpg` and `jpeg` for JPEG, `tif` and `tiff` for
    /// TIFF).
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Png => &["png"],
            Format::Jpeg { .. } => &["jpg", "jpeg"],
            Format::Gif => &["gif"],
            Format::WebP => &["webp"],
            Format::Bmp => &["bmp"],
            Format::Tiff => &["tif", "tiff"],
            Format::Ico => &["ico"],
            Format::Svg => &["svg"],
            Format::Avif => &["avif"],
        }
    }

    /// The MIME type for this format, for HTTP responses and data
    /// URIs.
    pub fn mime_type(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg { .. } => "image/jpeg",
            Format::Gif => "image/gif",
            Format::WebP => "image/webp",
            Format::Bmp => "image/bmp",
            Format::Tiff => "image/tiff",
            Format::Ico => "image/x-icon",
            Format::Svg => "image/svg+xml",
            Format::Avif => "image/avif",
        }
    }

    /// The JPEG quality, or `None` for formats without one.
    pub fn quality(self) -> Option<u8> {
        match self {
            Format::Jpeg { quality } => Some(quality),
            _ => None,
        }
    }

    /// The same format with a different JPEG quality. Non-JPEG
    /// formats come back unchanged.
    pub fn with_quality(self, quality: u8) -> Self {
        match self {
            Format::Jpeg { .. } => Format::Jpeg {
                quality: quality.clamp(1, 100),
            },
            other => other,
        }
    }

    /// True when decoded pixels can be encoded in this format
    /// (`Image::encode`, with the `manipulate` feature). SVG and
    /// AVIF are not encodable here.
    pub fn is_encodable(self) -> bool {
        !matches!(self, Format::Svg | Format::Avif)
    }

    /// True when the optimizer chain (`optimize` feature) handles
    /// files in this format: JPEG, PNG, GIF, SVG, WebP, and AVIF.
    /// BMP, TIFF, and ICO have no optimizer tool.
    pub fn is_optimizable(self) -> bool {
        matches!(
            self,
            Format::Jpeg { .. }
                | Format::Png
                | Format::Gif
                | Format::Svg
                | Format::WebP
                | Format::Avif
        )
    }

    /// True only for SVG: the vector format, which needs no font
    /// file to render and no codec to detect.
    pub fn is_vector(self) -> bool {
        matches!(self, Format::Svg)
    }

    #[cfg(feature = "manipulate")]
    pub(crate) fn to_image_format(self) -> Option<image::ImageFormat> {
        Some(match self {
            Format::Png => image::ImageFormat::Png,
            Format::Jpeg { .. } => image::ImageFormat::Jpeg,
            Format::Gif => image::ImageFormat::Gif,
            Format::WebP => image::ImageFormat::WebP,
            Format::Bmp => image::ImageFormat::Bmp,
            Format::Tiff => image::ImageFormat::Tiff,
            Format::Ico => image::ImageFormat::Ico,
            Format::Svg | Format::Avif => return None,
        })
    }
}

/// Whether bytes starting with the BMP magic carry a plausible BMP
/// header: reserved bytes zero, a known DIB header size, and a
/// pixel-data offset inside the file. The magic alone is only two
/// letters.
fn is_plausible_bmp(bytes: &[u8]) -> bool {
    if bytes.len() < 26 || bytes[6..10] != [0, 0, 0, 0] {
        return false;
    }
    let data_offset = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
    let dib_size = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    matches!(dib_size, 12 | 16 | 40 | 52 | 56 | 108 | 124)
        && data_offset >= 14 + dib_size as usize
        && data_offset <= bytes.len()
}

impl std::str::FromStr for Format {
    type Err = String;

    /// Parse a format name, like [`Format::from_name`].
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::from_name(name).ok_or_else(|| format!("unknown image format: {name}"))
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Format::Png => "png",
            Format::Jpeg { .. } => "jpeg",
            Format::Gif => "gif",
            Format::WebP => "webp",
            Format::Bmp => "bmp",
            Format::Tiff => "tiff",
            Format::Ico => "ico",
            Format::Svg => "svg",
            Format::Avif => "avif",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths_parse() {
        assert_eq!(Format::from_name("tif"), Some(Format::Tiff));
        assert_eq!(Format::from_name("TIFF"), Some(Format::Tiff));
        assert_eq!(Format::from_name("ico"), Some(Format::Ico));
        assert_eq!(Format::from_path("icon.ico"), Some(Format::Ico));
        assert_eq!(Format::from_path("scan.tif"), Some(Format::Tiff));
        assert_eq!(Format::Tiff.extension(), "tiff");
        assert_eq!(Format::Ico.extension(), "ico");
        assert_eq!(Format::Tiff.to_string(), "tiff");
        // SVG and AVIF joined the one vocabulary in 0.5.
        assert_eq!(Format::from_name("svg"), Some(Format::Svg));
        assert_eq!(Format::from_name("avif"), Some(Format::Avif));
        assert_eq!(Format::Svg.mime_type(), "image/svg+xml");
        assert_eq!(Format::Avif.mime_type(), "image/avif");
        assert_eq!(Format::Jpeg { quality: 90 }.extensions(), &["jpg", "jpeg"]);
        assert!(!Format::Svg.is_encodable());
        assert!(!Format::Avif.is_encodable());
        assert!(Format::Png.is_encodable());
        assert!(Format::Svg.is_optimizable());
        assert!(Format::Avif.is_optimizable());
        assert!(!Format::Bmp.is_optimizable());
        assert!(Format::Svg.is_vector());
        assert!(!Format::Png.is_vector());
    }

    #[test]
    fn detect_reads_content_not_names() {
        assert_eq!(
            Format::detect([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
            Some(Format::Png)
        );
        assert_eq!(Format::detect(b"not an image"), None);
        // A text file starting with the BMP magic letters is not a BMP.
        assert_eq!(Format::detect(b"BM this is just text, not a bitmap"), None);
        // SVG and AVIF bytes now detect instead of returning None.
        assert_eq!(
            Format::detect(b"<svg xmlns=\"http://www.w3.org/2000/svg\">"),
            Some(Format::Svg)
        );
        assert_eq!(
            Format::detect(b"<?xml version=\"1.0\"?>\n<svg width=\"1\">"),
            Some(Format::Svg)
        );
        assert_eq!(
            Format::detect(b"\x00\x00\x00\x20ftypavif\x00\x00\x00\x00"),
            Some(Format::Avif)
        );
        assert_eq!(Format::detect(b"GIF89aXXXX"), Some(Format::Gif));
        assert_eq!(
            Format::detect([0xFF, 0xD8, 0xFF, 0xE0]),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(
            Format::detect(b"RIFF\x40\x00\x00\x00WEBPVP8 "),
            Some(Format::WebP)
        );
        assert_eq!(Format::detect(b"II*\0rest"), Some(Format::Tiff));
        assert_eq!(Format::detect([0x00, 0x00, 0x01, 0x00]), Some(Format::Ico));
    }

    #[test]
    fn names_tolerate_dots_case_and_space() {
        use std::str::FromStr as _;
        assert_eq!(
            Format::from_name(".JPG "),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(
            Format::from_name(" jfif"),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(Format::from_str("webp"), Ok(Format::WebP));
        assert_eq!(Format::from_str("svg"), Ok(Format::Svg));
        assert_eq!(Format::from_str("avif"), Ok(Format::Avif));
        assert!(Format::from_str("qoi").is_err());
        assert_eq!(Format::Png.mime_type(), "image/png");
        assert_eq!(Format::Jpeg { quality: 1 }.mime_type(), "image/jpeg");
        assert_eq!(Format::Ico.mime_type(), "image/x-icon");
        // with_quality clamps and leaves other formats alone.
        assert_eq!(
            Format::Jpeg { quality: 90 }.with_quality(0),
            Format::Jpeg { quality: 1 }
        );
        assert_eq!(Format::Png.with_quality(50), Format::Png);
    }

    #[test]
    fn format_defaults_and_quality_accessors() {
        use std::str::FromStr as _;
        assert_eq!(
            Format::from_name(".JPG "),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(
            Format::from_name(" jfif"),
            Some(Format::Jpeg { quality: 90 })
        );
        assert_eq!(Format::from_str("webp"), Ok(Format::WebP));
        assert_eq!(Format::default(), Format::Png);
        assert_eq!(
            Format::Jpeg { quality: 90 }.with_quality(0),
            Format::Jpeg { quality: 1 }
        );
        assert_eq!(Format::Png.with_quality(50), Format::Png);
        assert_eq!(Format::Jpeg { quality: 42 }.quality(), Some(42));
        assert_eq!(Format::Png.quality(), None);
    }

    #[test]
    fn detect_rejects_a_bmp_prefix_without_a_header() {
        // A text file starting with the BMP magic letters is not a BMP.
        assert_eq!(Format::detect(b"BM this is just text, not a bitmap"), None);
        assert_eq!(Format::detect(b"not an image"), None);
        assert_eq!(
            Format::detect([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
            Some(Format::Png)
        );
    }
}
