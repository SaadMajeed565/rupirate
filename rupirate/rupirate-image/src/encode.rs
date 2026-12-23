//! Encoding and saving: bytes, files, base64, and data URIs.
//!
//! Re-encoding never carries metadata across: EXIF (including GPS),
//! ICC profiles, and text chunks from the source file are dropped,
//! because the pixels are decoded and written fresh. That is a
//! privacy feature for user uploads, and a limitation when you
//! wanted the metadata kept.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ExtendedColorType};

use crate::{Format, Image, ImageError};

impl Image {
    /// Encode to bytes in `format`. JPEG uses the format's quality
    /// (clamped to 1–100); WebP encodes losslessly (the `image`
    /// crate's WebP encoder has no quality setting). ICO fails when
    /// the image is larger than 256x256. SVG and AVIF are not
    /// encodable from pixels ([`Format::is_encodable`]) and fail
    /// with [`ImageError::UnsupportedFormat`]. A codec failure is
    /// [`ImageError::Encoding`] with the codec error as its source.
    pub fn encode(&self, format: Format) -> Result<Vec<u8>, ImageError> {
        let Some(image_format) = format.to_image_format() else {
            return Err(ImageError::UnsupportedFormat(format.to_string()));
        };
        let mut buffer = std::io::Cursor::new(Vec::new());
        let result = match format {
            Format::Jpeg { quality } => {
                let rgb = self.inner.to_rgb8();
                let mut encoder = JpegEncoder::new_with_quality(&mut buffer, quality.clamp(1, 100));
                encoder.encode(&rgb, rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
            }
            Format::Ico => {
                // The ICO decoder only accepts an embedded RGBA PNG, so
                // encode from RGBA8 even when the image has no alpha.
                let rgba = self.inner.to_rgba8();
                DynamicImage::ImageRgba8(rgba).write_to(&mut buffer, image::ImageFormat::Ico)
            }
            _ => self.inner.write_to(&mut buffer, image_format),
        };
        result.map_err(|source| ImageError::Encoding {
            source: Box::new(source),
        })?;
        Ok(buffer.into_inner())
    }

    /// Encode to a base64 string (no prefix) in `format`.
    pub fn encode_base64(&self, format: Format) -> Result<String, ImageError> {
        Ok(base64_encode(&self.encode(format)?))
    }

    /// Encode to a data URI (`data:image/png;base64,...`) in
    /// `format`, ready to embed in HTML or JSON.
    pub fn data_url(&self, format: Format) -> Result<String, ImageError> {
        Ok(format!(
            "data:{};base64,{}",
            format.mime_type(),
            self.encode_base64(format)?
        ))
    }

    /// Write to a file, inferring the format from its extension
    /// (`.png`, `.jpg`/`.jpeg`, `.gif`, `.webp`, `.bmp`,
    /// `.tiff`/`.tif`, `.ico`). The format comes from the
    /// extension, not from the image's original format, so saving
    /// a PNG as `.jpg` re-encodes it as JPEG at quality 90. A path
    /// with no usable extension, or an `.svg`/`.avif` extension,
    /// fails with [`ImageError::UnsupportedFormat`]; use
    /// [`Image::save_as`] when the extension should not decide, or
    /// to name a JPEG quality.
    ///
    /// The write is atomic: the image is encoded first, written to
    /// a temporary file in the same directory, then renamed over
    /// the target, so a failed encode or write never leaves a
    /// truncated file behind and readers never see a half-written
    /// image. An existing target's permissions are kept. A symlink
    /// at the target is replaced, not followed.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ImageError> {
        let path = path.as_ref();
        let format = Format::from_path(path)
            .ok_or_else(|| ImageError::UnsupportedFormat(path.display().to_string()))?;
        self.save_as(path, format)
    }

    /// Write to a file in an explicit `format`, whatever the file
    /// extension says. The write is atomic, like [`Image::save`]. A
    /// failed encode or write is [`ImageError::Unwritable`] with the
    /// path and the underlying error as its source.
    pub fn save_as(&self, path: impl AsRef<Path>, format: Format) -> Result<(), ImageError> {
        let path = path.as_ref();
        let bytes = self.encode(format).map_err(|error| match error {
            ImageError::Encoding { source } => ImageError::Unwritable {
                path: path.display().to_string(),
                source,
            },
            other => other,
        })?;
        write_atomically(path, &bytes).map_err(|source| ImageError::Unwritable {
            path: path.display().to_string(),
            source: Box::new(source),
        })
    }

    /// Write back to the file the image was opened from, in the
    /// format its extension names. Fails with
    /// [`ImageError::InvalidArgument`] when the image did not come
    /// from a file ([`Image::from_bytes`], [`Image::new`], and
    /// friends).
    /// The write is atomic, like [`Image::save`].
    pub fn save_in_place(&self) -> Result<(), ImageError> {
        let path = self.source_path.as_deref().ok_or_else(|| {
            ImageError::InvalidArgument(
                "image was not opened from a file, so there is nowhere to save it in place"
                    .to_string(),
            )
        })?;
        self.save(path)
    }

    /// The file the image was opened from, when it was opened
    /// from one.
    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }
}

/// Write `bytes` to `path` atomically: encode-then-rename, so the
/// target is never truncated or half-written. The temporary file is
/// created with `create_new` under an unpredictable-enough name in
/// the target's directory and removed again on any failure.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_string());
    let mut attempt = 0u32;
    let (temporary, mut file) = loop {
        attempt += 1;
        if attempt > 100 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "could not create a temporary file for the atomic save",
            ));
        }
        let candidate = directory.join(format!(
            ".{file_name}.rupirate-tmp-{}-{attempt}",
            std::process::id()
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        // 0600 from creation: the target's permissions are applied
        // only after the write, so a default-umask temp would
        // briefly expose a private image world-readable.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        // Keep an existing target's permissions across the rename.
        #[cfg(unix)]
        if let Ok(metadata) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&temporary, metadata.permissions());
        }
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// Standard base64 with padding. Hand-written so this crate needs no
/// extra dependency for one encoding.
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0] as u32;
        let b = *chunk.get(1).unwrap_or(&0) as u32;
        let c = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (a << 16) | (b << 8) | c;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Image;

    #[test]
    fn base64_matches_the_rfc_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn data_url_carries_the_mime_type() {
        let uri = Image::solid(4, 4, [255, 0, 0])
            .data_url(Format::Png)
            .unwrap();
        assert!(uri.starts_with("data:image/png;base64,iVBOR"), "{uri}");
        let uri = Image::solid(4, 4, [255, 0, 0])
            .data_url(Format::Jpeg { quality: 80 })
            .unwrap();
        assert!(uri.starts_with("data:image/jpeg;base64,/9j/"), "{uri}");
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rupirate-image-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_is_atomic_and_keeps_the_old_file_on_failure() {
        let dir = temp_dir("atomic");
        let path = dir.join("photo.ico");
        std::fs::write(&path, b"keep me").unwrap();
        // ICO over 256x256 fails to encode; the old file is untouched
        // and no temporary file is left behind.
        assert!(Image::solid(300, 300, [1, 2, 3]).save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(leftovers.len(), 1);
        // A good save replaces the content and leaves no temp file.
        Image::solid(32, 32, [1, 2, 3]).save(&path).unwrap();
        assert_eq!(Image::open(&path).unwrap().dimensions(), (32, 32));
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(leftovers.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_in_place_round_trips_through_the_source_file() {
        let dir = temp_dir("in-place");
        let path = dir.join("photo.png");
        Image::solid(40, 30, [9, 8, 7]).save(&path).unwrap();
        let image = Image::open(&path).unwrap().grayscale();
        assert_eq!(image.source_path(), Some(path.as_path()));
        image.save_in_place().unwrap();
        let back = Image::open(&path).unwrap();
        assert_eq!(back.dimensions(), (40, 30));
        assert_eq!(back.pixel(0, 0)[0], back.pixel(0, 0)[1]);
        // An image that never came from a file has nowhere to go.
        assert!(Image::solid(4, 4, [0, 0, 0]).save_in_place().is_err());
        assert_eq!(Image::solid(4, 4, [0, 0, 0]).source_path(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn re_encoding_strips_exif_metadata() {
        // A JPEG carrying an EXIF segment (orientation 6, the GPS
        // carrier in real photos) re-encodes with no Exif marker.
        let jpeg = Image::solid(40, 20, [200, 30, 30])
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&crate::orientation::exif_app1(6, true));
        with_exif.extend_from_slice(&jpeg[2..]);
        assert!(with_exif.windows(4).any(|window| window == b"Exif"));
        let re_encoded = Image::from_bytes_oriented(&with_exif)
            .unwrap()
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        assert!(!re_encoded.windows(4).any(|window| window == b"Exif"));
        assert_eq!(crate::Orientation::from_bytes(&re_encoded), None);
    }

    fn temp_dir_manipulation(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rupirate-image-manipulation-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn save_is_atomic_via_the_open_path() {
        let dir = temp_dir_manipulation("atomic");
        let path = dir.join("photo.ico");
        std::fs::write(&path, b"keep me").unwrap();
        assert!(Image::solid(300, 300, [1, 2, 3]).save(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        Image::solid(32, 32, [1, 2, 3]).save(&path).unwrap();
        assert_eq!(Image::open(&path).unwrap().dimensions(), (32, 32));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encode_failure_keeps_the_codec_source() {
        let error = Image::solid(300, 300, [1, 2, 3])
            .encode(Format::Ico)
            .unwrap_err();
        assert!(matches!(error, ImageError::Encoding { .. }), "{error:?}");
        assert!(std::error::Error::source(&error).is_some());
    }

    #[test]
    fn save_in_place_and_base64_variants() {
        let dir = temp_dir_manipulation("in-place");
        let path = dir.join("photo.png");
        Image::solid(40, 30, [9, 8, 7]).save(&path).unwrap();
        let image = Image::open(&path).unwrap().grayscale();
        assert_eq!(image.source_path(), Some(path.as_path()));
        image.save_in_place().unwrap();
        assert_eq!(Image::open(&path).unwrap().dimensions(), (40, 30));
        assert!(Image::solid(4, 4, [0, 0, 0]).save_in_place().is_err());
        let uri = Image::solid(4, 4, [255, 0, 0])
            .data_url(Format::Png)
            .unwrap();
        assert!(uri.starts_with("data:image/png;base64,"));
        let raw = Image::solid(4, 4, [255, 0, 0])
            .encode_base64(Format::Png)
            .unwrap();
        assert!(!raw.contains("data:"));
        assert_eq!(uri.strip_prefix("data:image/png;base64,").unwrap(), raw);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn re_encoding_strips_exif_via_from_bytes_oriented() {
        let jpeg = Image::solid(40, 20, [200, 30, 30])
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        let mut with_exif = jpeg[..2].to_vec();
        with_exif.extend_from_slice(&crate::orientation::exif_app1(6, true));
        with_exif.extend_from_slice(&jpeg[2..]);
        assert!(with_exif.windows(4).any(|window| window == b"Exif"));
        let re_encoded = Image::from_bytes_oriented(&with_exif)
            .unwrap()
            .encode(Format::Jpeg { quality: 90 })
            .unwrap();
        assert!(!re_encoded.windows(4).any(|window| window == b"Exif"));
    }

    #[test]
    fn svg_and_avif_are_not_encodable() {
        for format in [Format::Svg, Format::Avif] {
            assert!(matches!(
                Image::solid(4, 4, [0, 0, 0]).encode(format).unwrap_err(),
                ImageError::UnsupportedFormat(_)
            ));
        }
        // save("x.svg") errors the same way, via the extension.
        assert!(matches!(
            Image::solid(4, 4, [0, 0, 0])
                .save("/tmp/rupirate-image-out.svg")
                .unwrap_err(),
            ImageError::UnsupportedFormat(_)
        ));
    }
}
