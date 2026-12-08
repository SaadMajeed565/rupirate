//! Custom URL, path, and file-name generators.
//!
//! The library's defaults reproduce the historical layout exactly:
//! files under `<root>/<media id>/`, conversions under
//! `<root>/<media id>/conversions/`, URLs as
//! `<url_prefix>/<media id>/<file_name>`, and conversion files named
//! `{conversion}-{file_name}`. Register a replacement with
//! `MediaLibrary::with_url_generator`, `with_path_generator`, or
//! `with_file_name_generator`.

use std::path::{Path, PathBuf};

use crate::media::{percent_encode_segment, sanitize_file_name, Conversion, Media};

/// Builds public URLs for media files and their conversions.
///
/// The `file_name` argument is the already-resolved stored file name
/// (from the [`FileNameGenerator`], so a conversion's extension
/// matches its bytes); `conversion` is the conversion name when the
/// URL is for a conversion, else `None`.
pub trait UrlGenerator: Send + Sync {
    /// The public URL of `media`'s file `file_name`, or of one of its
    /// conversions. `url_prefix` is the library's configured prefix
    /// (e.g. `/storage/media`).
    fn url(
        &self,
        url_prefix: &str,
        media: &Media,
        file_name: &str,
        conversion: Option<&str>,
    ) -> String;
}

/// The default URL generator: `<prefix>/<id>/<file>` and
/// `<prefix>/<id>/conversions/<file>`, with the file name
/// percent-encoded.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultUrlGenerator;

impl UrlGenerator for DefaultUrlGenerator {
    fn url(
        &self,
        url_prefix: &str,
        media: &Media,
        file_name: &str,
        conversion: Option<&str>,
    ) -> String {
        let file_name = percent_encode_segment(&sanitize_file_name(file_name));
        match conversion {
            Some(_) => format!("{}/{}/conversions/{}", url_prefix, media.id, file_name),
            None => format!("{}/{}/{}", url_prefix, media.id, file_name),
        }
    }
}

/// Lays media files out under a disk root.
pub trait PathGenerator: Send + Sync {
    /// Directory holding one media's original file.
    fn media_dir(&self, root: &Path, media_id: i64) -> PathBuf;
    /// Directory holding one media's conversions.
    fn conversions_dir(&self, root: &Path, media_id: i64) -> PathBuf;
}

/// The default path generator: `<root>/<id>/` and
/// `<root>/<id>/conversions/`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultPathGenerator;

impl PathGenerator for DefaultPathGenerator {
    fn media_dir(&self, root: &Path, media_id: i64) -> PathBuf {
        root.join(media_id.to_string())
    }

    fn conversions_dir(&self, root: &Path, media_id: i64) -> PathBuf {
        self.media_dir(root, media_id).join("conversions")
    }
}

/// Names stored files.
pub trait FileNameGenerator: Send + Sync {
    /// The stored file name of the original file.
    fn file_name(&self, media: &Media) -> String;
    /// The stored file name of a conversion, with an extension
    /// matching the output bytes (see
    /// [`Conversion::file_name_for`]).
    fn conversion_file_name(
        &self,
        conversion: &Conversion,
        original_file_name: &str,
        original_mime: Option<&str>,
    ) -> String;
}

/// The default file-name generator: the original file name as stored,
/// and `{conversion}-{stem}.{ext}` for conversions.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultFileNameGenerator;

impl FileNameGenerator for DefaultFileNameGenerator {
    fn file_name(&self, media: &Media) -> String {
        sanitize_file_name(&media.file_name)
    }

    fn conversion_file_name(
        &self,
        conversion: &Conversion,
        original_file_name: &str,
        original_mime: Option<&str>,
    ) -> String {
        conversion.file_name_for(original_file_name, original_mime)
    }
}
