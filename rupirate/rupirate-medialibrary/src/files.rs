//! Stored files on disk.
//!
//! [`MediaFiles`] is the file-access concept: read a media's bytes
//! back, or resolve the path an application serves or streams from.
//! Start one with [`MediaLibrary::files`].

use std::path::PathBuf;

use crate::library::MediaLibrary;
use crate::media::Media;

/// Reads stored media files from disk.
pub struct MediaFiles<'a> {
    library: &'a MediaLibrary,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> MediaFiles<'a> {
    pub(crate) fn new(library: &'a MediaLibrary) -> Self {
        Self { library }
    }

    /// The original file's bytes.
    pub fn read_original(&self, media: &Media) -> std::io::Result<Vec<u8>> {
        self.library.read(media, None)
    }

    /// One conversion's bytes, by conversion name.
    pub fn read_conversion(&self, media: &Media, conversion: &str) -> std::io::Result<Vec<u8>> {
        self.library.read(media, Some(conversion))
    }

    /// The original's bytes, or a conversion's when `conversion` is
    /// `Some(name)`.
    pub fn read(&self, media: &Media, conversion: Option<&str>) -> std::io::Result<Vec<u8>> {
        self.library.read(media, conversion)
    }

    /// The on-disk path of the original file (upstream's `getPath`).
    pub fn original_path(&self, media: &Media) -> PathBuf {
        self.library.path_for(media, None)
    }

    /// The on-disk path of one conversion (upstream's
    /// `getPath(conversion)`).
    pub fn conversion_path(&self, media: &Media, conversion: &str) -> PathBuf {
        self.library.path_for(media, Some(conversion))
    }

    /// Whether the original file (or a conversion's file) exists on
    /// disk.
    pub fn exists(&self, media: &Media, conversion: Option<&str>) -> bool {
        self.library.path_for(media, conversion).is_file()
    }
}
