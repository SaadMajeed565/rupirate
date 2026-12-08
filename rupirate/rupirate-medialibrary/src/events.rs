//! Events the media library dispatches, so applications can react to
//! media changes without wrapping every call.
//!
//! Events carry the `Media` row (or, for deletions, the row as it was
//! before deletion) — never file bytes. A listener that fails does not
//! fail the media operation: dispatch failures are logged and the
//! operation continues. An event with no listeners dispatches
//! successfully, so applications that do not listen pay nothing.
//!
//! ```no_run
//! use laravel::event::Event;
//! use rupirate_medialibrary::MediaAdded;
//!
//! async fn on_media_added(event: Event<MediaAdded>) {
//!     // e.g. index the new media for search, or warm a CDN cache.
//!     let _ = event.media.id;
//! }
//! ```

use laravel::event::Event;

use crate::media::Media;

/// Fired after a media file is attached successfully (row, original
/// file, and synchronous conversions all stored).
#[derive(Clone, Debug, Event)]
pub struct MediaAdded {
    /// The media that was added.
    pub media: Media,
}

/// Fired after a media row and its files are deleted.
#[derive(Clone, Debug, Event)]
pub struct MediaDeleted {
    /// The media as it was before deletion.
    pub media: Media,
}

/// Fired after a media's conversions are (re)generated — by
/// `regenerate_conversions`, by the queued conversion job, or by an
/// explicit `regenerate_conversions_for_media` call.
#[derive(Clone, Debug, Event)]
pub struct MediaConversionsRegenerated {
    /// The media whose conversions were regenerated.
    pub media: Media,
    /// The conversion names that were (re)generated.
    pub conversions: Vec<String>,
}
