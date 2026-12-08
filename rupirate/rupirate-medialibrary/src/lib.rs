//! Media Library — attach files and image conversions to any model.
//!
//! A `MediaLibrary` service stores files under a disk root, records one
//! `media` row per file (polymorphic over the owning model, like Spatie
//! Media Library), and generates image conversions (thumbnails,
//! previews) with the `image` crate. Conversions are full
//! manipulation chains (crop, format, quality, watermark, ...),
//! collections have rules, and queued conversions run on the
//! framework queue.

pub mod collections;
pub mod commands;
pub mod config;
pub mod download;
pub mod events;
pub mod generators;
pub mod jobs;
pub mod library;
pub mod media;
pub mod provider;
pub mod render;

pub use collections::Collection;
pub use config::MediaLibraryConfig;
pub use events::{MediaAdded, MediaConversionsRegenerated, MediaDeleted};
pub use generators::{
    DefaultFileNameGenerator, DefaultPathGenerator, DefaultUrlGenerator, FileNameGenerator,
    PathGenerator, UrlGenerator,
};
pub use jobs::{GenerateMediaConversions, QueuedConversion, QueuedWatermark};
pub use library::{MediaLibrary, RegenerateReport};
pub use media::{Conversion, ConversionFit, Media, Watermark, WatermarkPosition};
pub use provider::MediaLibraryServiceProvider;
