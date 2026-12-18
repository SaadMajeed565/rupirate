//! Regenerating image conversions.
//!
//! [`ConversionRegenerator`] is the regeneration concept: rebuild
//! conversions from stored originals, for every media or for one.
//! Start one with [`MediaLibrary::conversion_regenerator`].

use crate::library::{MediaLibrary, RegenerateReport};
use crate::media::Conversion;

/// Regenerates conversions from stored originals.
pub struct ConversionRegenerator<'a> {
    library: &'a MediaLibrary,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> ConversionRegenerator<'a> {
    pub(crate) fn new(library: &'a MediaLibrary) -> Self {
        Self { library }
    }

    /// Regenerate conversions for every stored image. Returns the
    /// number regenerated, or an error summarizing skipped media.
    pub async fn all(&self) -> laravel::Result<usize> {
        self.library.regenerate_conversions().await
    }

    /// Regenerate conversions for every stored image, reporting
    /// skipped media instead of failing on them.
    pub async fn report(&self) -> laravel::Result<RegenerateReport> {
        self.library.regenerate_conversions_report().await
    }

    /// Regenerate the named conversions of one media, resolved
    /// against the library's current conversion set. Returns how
    /// many conversions were written.
    pub async fn for_media(&self, id: i64, names: &[String]) -> laravel::Result<usize> {
        self.library
            .regenerate_conversions_for_media(id, names)
            .await
    }

    /// Regenerate the given conversion definitions for one media
    /// (the queued conversion job's entry point). Returns how many
    /// conversions were written.
    pub async fn with(&self, id: i64, conversions: &[Conversion]) -> laravel::Result<usize> {
        self.library
            .regenerate_conversions_with(id, conversions)
            .await
    }
}
