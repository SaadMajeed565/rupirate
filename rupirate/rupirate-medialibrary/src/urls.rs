//! Public URLs for media files.
//!
//! [`MediaUrls`] is the URL concept: original and conversion URLs,
//! collection fallbacks, and responsive variants. Start one with
//! [`MediaLibrary::urls`].

use crate::library::MediaLibrary;
use crate::media::Media;

/// Builds public URLs for media and their conversions.
pub struct MediaUrls<'a> {
    library: &'a MediaLibrary,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> MediaUrls<'a> {
    pub(crate) fn new(library: &'a MediaLibrary) -> Self {
        Self { library }
    }

    /// The original file's URL.
    pub fn original(&self, media: &Media) -> String {
        self.library.url(media, None)
    }

    /// One conversion's URL, by conversion name.
    pub fn conversion(&self, media: &Media, conversion: &str) -> String {
        self.library.url(media, Some(conversion))
    }

    /// The original's URL, or a conversion's when `conversion` is
    /// `Some(name)`.
    pub fn url(&self, media: &Media, conversion: Option<&str>) -> String {
        self.library.url(media, conversion)
    }

    /// The fallback URL registered for a collection, if any.
    pub fn fallback(&self, collection: &str) -> Option<&str> {
        self.library.fallback_url(collection)
    }

    /// The first media's URL in a collection, or the collection's
    /// fallback URL when the model has no media there.
    pub async fn first_or_fallback(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
    ) -> laravel::Result<Option<String>> {
        self.library
            .url_or_fallback(model_type, model_id, collection)
            .await
    }

    /// The `srcset` value for a media's responsive variants, or
    /// `None` when no variants were generated.
    pub fn responsive_srcset(&self, media: &Media) -> Option<String> {
        self.library.responsive_srcset(media)
    }

    /// One responsive variant's URL, falling back to the original's
    /// URL when no variant was generated at that width.
    pub fn responsive(&self, media: &Media, width: u32) -> String {
        self.library.responsive_url(media, width)
    }
}
