use std::path::Path;

/// An image encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Png,
    Jpeg {
        /// Quality 1–100 (ignored for other formats).
        quality: u8,
    },
    Gif,
    WebP,
    Bmp,
    /// TIFF. Encoded by the `image` crate; no compression options are
    /// exposed.
    Tiff,
    /// ICO. Only images up to 256x256 encode: larger ones fail with an
    /// error, because the ICO format cannot hold them.
    Ico,
}

impl Format {
    /// Parse a format name: `png`, `jpg`/`jpeg`, `gif`, `webp`, `bmp`,
    /// `tif`/`tiff`, `ico` (case-insensitive). JPEG without a quality
    /// uses 90.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "png" => Format::Png,
            "jpg" | "jpeg" => Format::Jpeg { quality: 90 },
            "gif" => Format::Gif,
            "webp" => Format::WebP,
            "bmp" => Format::Bmp,
            "tif" | "tiff" => Format::Tiff,
            "ico" => Format::Ico,
            _ => return None,
        })
    }

    /// Detect the format of image bytes from their magic bytes, or
    /// `None` when the bytes are not a format this crate encodes.
    /// Detection looks at content, not at any file name, so a PNG
    /// renamed to `.jpg` still detects as PNG.
    pub fn detect(bytes: impl AsRef<[u8]>) -> Option<Self> {
        let format = image::guess_format(bytes.as_ref()).ok()?;
        Self::from_image_format(format)
    }

    /// Map an `image` crate format to this crate's format, or `None`
    /// when this crate does not encode it (for example AVIF, QOI, or
    /// PNM).
    pub fn from_image_format(format: image::ImageFormat) -> Option<Self> {
        Some(match format {
            image::ImageFormat::Png => Format::Png,
            image::ImageFormat::Jpeg => Format::Jpeg { quality: 90 },
            image::ImageFormat::Gif => Format::Gif,
            image::ImageFormat::WebP => Format::WebP,
            image::ImageFormat::Bmp => Format::Bmp,
            image::ImageFormat::Tiff => Format::Tiff,
            image::ImageFormat::Ico => Format::Ico,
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
        }
    }

    /// The JPEG quality, or `None` for formats without one.
    pub fn quality(self) -> Option<u8> {
        match self {
            Format::Jpeg { quality } => Some(quality),
            _ => None,
        }
    }

    /// The same format with a different JPEG quality.
    pub fn with_quality(self, quality: u8) -> Self {
        match self {
            Format::Jpeg { .. } => Format::Jpeg {
                quality: quality.clamp(1, 100),
            },
            other => other,
        }
    }

    pub(crate) fn to_image_format(self) -> image::ImageFormat {
        match self {
            Format::Png => image::ImageFormat::Png,
            Format::Jpeg { .. } => image::ImageFormat::Jpeg,
            Format::Gif => image::ImageFormat::Gif,
            Format::WebP => image::ImageFormat::WebP,
            Format::Bmp => image::ImageFormat::Bmp,
            Format::Tiff => image::ImageFormat::Tiff,
            Format::Ico => image::ImageFormat::Ico,
        }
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
    }

    #[test]
    fn detect_reads_content_not_names() {
        let png = image::DynamicImage::new_rgb8(4, 4);
        let mut bytes = std::io::Cursor::new(Vec::new());
        png.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        assert_eq!(Format::detect(bytes.get_ref()), Some(Format::Png));
        assert_eq!(Format::detect(b"not an image"), None);
    }
}
