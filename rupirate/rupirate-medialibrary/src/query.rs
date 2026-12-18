//! Querying one model's media in one collection.
//!
//! [`MediaQuery`] binds the owner and collection once, so listing,
//! counting, reordering, and clearing do not repeat the same three
//! arguments on every call. Start one with [`MediaLibrary::media`].

use crate::library::MediaLibrary;
use crate::media::Media;

/// One model's media in one collection.
pub struct MediaQuery<'a> {
    library: &'a MediaLibrary,
    model_type: String,
    model_id: i64,
    collection: String,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> MediaQuery<'a> {
    pub(crate) fn new(
        library: &'a MediaLibrary,
        model_type: String,
        model_id: i64,
        collection: String,
    ) -> Self {
        Self {
            library,
            model_type,
            model_id,
            collection,
        }
    }

    /// All media in the collection, in order, capped at the
    /// configured list limit (`MEDIA_LIST_LIMIT`, default 1000).
    pub async fn all(&self) -> laravel::Result<Vec<Media>> {
        self.library
            .media_for(&self.model_type, self.model_id, &self.collection)
            .await
    }

    /// At most `limit` media, in order.
    pub async fn limited(&self, limit: u32) -> laravel::Result<Vec<Media>> {
        self.library
            .media_for_limited(&self.model_type, self.model_id, &self.collection, limit)
            .await
    }

    /// One page of media (`limit` rows starting at `offset`), in
    /// order. The page size is capped; page further with `offset`.
    pub async fn paged(&self, limit: u32, offset: u32) -> laravel::Result<Vec<Media>> {
        self.library
            .media_for_paged(
                &self.model_type,
                self.model_id,
                &self.collection,
                limit,
                offset,
            )
            .await
    }

    /// The first media in the collection, if any.
    pub async fn first(&self) -> laravel::Result<Option<Media>> {
        self.library
            .first_media(&self.model_type, self.model_id, &self.collection)
            .await
    }

    /// How many media the collection holds.
    pub async fn count(&self) -> laravel::Result<i64> {
        self.library
            .count_media(&self.model_type, self.model_id, &self.collection)
            .await
    }

    /// Whether the collection holds any media (upstream's
    /// `hasMedia`).
    pub async fn has_any(&self) -> laravel::Result<bool> {
        Ok(self.count().await? > 0)
    }

    /// The first media's URL, or the collection's fallback URL when
    /// the collection is empty.
    pub async fn url_or_fallback(&self) -> laravel::Result<Option<String>> {
        self.library
            .url_or_fallback(&self.model_type, self.model_id, &self.collection)
            .await
    }

    /// Reorder the collection: `ids` in the new order, position 0
    /// first. Ids outside this collection are ignored. Returns how
    /// many rows were updated.
    pub async fn reorder(&self, ids: &[i64]) -> laravel::Result<usize> {
        self.library
            .reorder(&self.model_type, self.model_id, &self.collection, ids)
            .await
    }

    /// Delete every media row and file in the collection. Returns
    /// the number of rows removed.
    pub async fn clear(&self) -> laravel::Result<i64> {
        self.library
            .clear_collection(&self.model_type, self.model_id, &self.collection)
            .await
    }
}
