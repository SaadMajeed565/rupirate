//! Editing existing media rows.
//!
//! [`MediaEditor`] is the row-editing concept: find, copy, move,
//! reorder inputs, custom properties, delete, and clear. Start one
//! with [`MediaLibrary::editor`].
//!
//! Authorization is the application's job: the editor performs no
//! ownership checks, so check the caller owns the model before
//! exposing copy, move, or delete.

use crate::library::MediaLibrary;
use crate::media::Media;

/// Finds and edits existing media rows.
pub struct MediaEditor<'a> {
    library: &'a MediaLibrary,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl<'a> MediaEditor<'a> {
    pub(crate) fn new(library: &'a MediaLibrary) -> Self {
        Self { library }
    }

    /// One media row by id.
    pub async fn find(&self, id: i64) -> laravel::Result<Option<Media>> {
        self.library.find(id).await
    }

    /// One media row by UUID.
    pub async fn find_by_uuid(&self, uuid: &str) -> laravel::Result<Option<Media>> {
        self.library.find_by_uuid(uuid).await
    }

    /// Copy a media to another model or collection (upstream's
    /// `copyMedia`). The copy is a new row with a new UUID; name,
    /// file name, MIME type, and custom properties carry over, and
    /// conversions are generated fresh under the target
    /// collection's rules. Returns `None` when the source media
    /// does not exist.
    pub async fn copy_to(
        &self,
        id: i64,
        model_type: &str,
        model_id: i64,
        collection: &str,
    ) -> laravel::Result<Option<Media>> {
        self.library
            .copy_media_to(id, model_type, model_id, collection)
            .await
    }

    /// Move a media to another model or collection (upstream's
    /// `moveMedia`). The row keeps its id and UUID; when the target
    /// collection lives on a different disk root, the files move
    /// with it. Returns `None` when the media does not exist.
    pub async fn move_to(
        &self,
        id: i64,
        model_type: &str,
        model_id: i64,
        collection: &str,
    ) -> laravel::Result<Option<Media>> {
        self.library
            .move_media_to(id, model_type, model_id, collection)
            .await
    }

    /// Set a media's sort position (`order_column`). Returns
    /// whether a row was updated.
    pub async fn set_order(&self, media_id: i64, order: i64) -> laravel::Result<bool> {
        self.library.set_order(media_id, order).await
    }

    /// Replace a media's custom properties wholesale. Returns
    /// whether a row was updated.
    pub async fn set_custom_properties(
        &self,
        media_id: i64,
        properties: Option<serde_json::Value>,
    ) -> laravel::Result<bool> {
        self.library
            .set_custom_properties(media_id, properties)
            .await
    }

    /// Set one custom property, merging it into the existing JSON
    /// object. Returns whether a row was updated. Concurrent
    /// updates are last-writer-wins.
    pub async fn update_custom_property(
        &self,
        media_id: i64,
        key: &str,
        value: serde_json::Value,
    ) -> laravel::Result<bool> {
        self.library
            .update_custom_property(media_id, key, value)
            .await
    }

    /// Delete a media row and its files. Returns whether a row was
    /// deleted.
    pub async fn delete(&self, id: i64) -> laravel::Result<bool> {
        self.library.delete_media(id).await
    }

    /// Delete every media row and its files. Only the directories
    /// of rows in the `media` table are removed; unrelated files in
    /// the disk root are left alone. Returns the number of rows
    /// removed.
    pub async fn clear_all(&self) -> laravel::Result<i64> {
        self.library.clear_all().await
    }
}
