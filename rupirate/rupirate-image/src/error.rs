//! The error type every fallible operation returns.
//!
//! One error vocabulary for the whole package: manipulation,
//! optimization, text, and Open Graph failures are all
//! [`ImageError`] variants. No variant is feature-gated — the shape
//! of the enum does not change with the feature set, so matching
//! code compiles the same in every configuration. Codec and I/O
//! causes are kept as the error source, boxed so the enum itself
//! needs no codec dependency (an optimize-only install has no
//! `image` crate in its tree).

use std::path::PathBuf;
use std::time::Duration;

use thiserror::Error;

/// Errors that can occur while manipulating, optimizing, or
/// generating an image.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ImageError {
    /// The image could not be read.
    #[error("could not read image {path}: {source}")]
    Unreadable {
        /// The image path (`<bytes>` for in-memory input).
        path: String,
        /// The underlying error (a codec error, or an I/O error when
        /// the file itself could not be opened).
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The image could not be written.
    #[error("could not write image {path}: {source}")]
    Unwritable {
        /// The image path.
        path: String,
        /// The underlying error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The image could not be encoded. The underlying codec error is
    /// kept as the source, instead of being flattened into a string.
    #[error("could not encode image: {source}")]
    Encoding {
        /// The underlying error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The format is not one this operation supports: an unknown
    /// extension, a format the encoder cannot write (SVG, AVIF), a
    /// format the optimizer chain does not handle, or a format the
    /// Open Graph renderer does not produce. The string names the
    /// path or format that was rejected.
    #[error("unsupported image format: {0}")]
    UnsupportedFormat(String),
    /// An image operation received an invalid argument.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// The image is over the size limits (a decompression bomb or an
    /// oversized file). With the `manipulate` feature the limits are
    /// `Limits`.
    #[error("image {width}x{height} exceeds the size limits")]
    TooLarge {
        /// The image width in pixels.
        width: u32,
        /// The image height in pixels.
        height: u32,
    },
    /// A plain I/O error (writing a cached Open Graph image, reading
    /// a directory, and similar).
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// An optimizer binary could not be started (and it was
    /// required). With the `optimize` feature; a missing binary is
    /// normally skipped and reported, not an error.
    #[error("optimizer binary not found or not executable: {0}")]
    BinaryNotFound(String),
    /// An optimizer ran but exited with a non-zero status.
    #[error("optimizer {binary} failed with status {status}: {stderr}")]
    OptimizerFailed {
        /// The binary that failed.
        binary: String,
        /// The process exit status.
        status: std::process::ExitStatus,
        /// Anything the tool wrote to stderr.
        stderr: String,
    },
    /// An optimizer ran longer than the chain's timeout and was
    /// killed.
    #[error("optimizer {binary} timed out after {timeout:?}")]
    OptimizerTimeout {
        /// The binary that timed out.
        binary: String,
        /// The timeout that was exceeded.
        timeout: Duration,
    },
    /// A quality outside 0..=100 was passed to the optimizer chain.
    #[error("invalid quality {0}: expected 0..=100")]
    InvalidQuality(u8),
    /// A colour string was not `#rrggbb` or `#rgb`.
    #[error("invalid color {0:?}: expected #rrggbb or #rgb")]
    InvalidColor(String),
    /// No usable system font was found. With the `text` feature;
    /// set an explicit font path instead.
    #[error("no usable font found; set OG_IMAGE_FONT_PATH to a .ttf file")]
    FontNotFound,
    /// Font bytes were not a valid TrueType/OpenType font.
    #[error("font file is not a valid TrueType/OpenType font")]
    InvalidFont,
    /// An explicitly configured font file could not be read. An
    /// explicit font is a promise, not a hint: this fails loudly
    /// instead of silently rendering in a different font.
    #[error("font file {path:?} could not be read: {message}")]
    FontUnreadable {
        /// The font path.
        path: PathBuf,
        /// The underlying I/O error, as a message.
        message: String,
    },
    /// A font file was larger than the size cap.
    #[error("font file exceeds the {0} byte size limit")]
    FontTooLarge(usize),
    /// Title or subtitle text was longer than the length cap.
    #[error("title or subtitle exceeds the {0} character limit")]
    TextTooLong(usize),
    /// A user-supplied path was rejected (`..` or NUL).
    #[error("invalid path: {0}")]
    InvalidPath(String),
    /// A cached Open Graph spec could not be written or read back.
    #[error("invalid cache entry: {0}")]
    InvalidCacheEntry(String),
}

#[cfg(feature = "manipulate")]
impl From<image::ImageError> for ImageError {
    /// Wrap a codec error from the `image` crate. Operations in this
    /// crate map their failures to the more specific variants
    /// ([`ImageError::Unreadable`], [`ImageError::Unwritable`],
    /// [`ImageError::TooLarge`]) themselves; this conversion is for
    /// callers mixing this crate with direct `image` crate calls
    /// under one `?`.
    fn from(source: image::ImageError) -> Self {
        ImageError::Encoding {
            source: Box::new(source),
        }
    }
}

#[cfg(all(test, feature = "manipulate"))]
mod tests {
    use super::*;

    #[test]
    fn image_crate_errors_convert_and_keep_their_source() {
        let codec = image::ImageError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "bad pixels",
        ));
        let error = ImageError::from(codec);
        assert!(matches!(error, ImageError::Encoding { .. }));
        assert!(std::error::Error::source(&error).is_some());
    }
}
