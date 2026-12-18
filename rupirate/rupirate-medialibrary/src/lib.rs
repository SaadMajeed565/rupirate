//! Media Library — attach files and image conversions to any model.
//!
//! A `MediaLibrary` service stores files under a disk root, records one
//! `media` row per file (polymorphic over the owning model, like Spatie
//! Media Library), and generates image conversions (thumbnails,
//! previews) with the `image` crate. Conversions are full
//! manipulation chains (crop, format, quality, watermark, ...),
//! collections have rules, and queued conversions run on the
//! framework queue.
//!
//! `MediaLibrary` is the entry point, not the whole API: adding is
//! [`MediaAdder`] (`library.adder(...)`), querying one collection
//! is [`MediaQuery`] (`library.media(...)`), URLs are [`MediaUrls`],
//! file access is [`MediaFiles`], row editing is [`MediaEditor`],
//! regeneration is [`ConversionRegenerator`], and configuration is
//! [`MediaLibraryBuilder`] (`MediaLibrary::builder(...)`).

pub mod adder;
pub mod builder;
pub mod collections;
pub mod commands;
pub mod config;
pub mod download;
pub mod editor;
pub mod events;
pub mod files;
pub mod generators;
pub mod jobs;
pub mod library;
pub mod media;
pub mod provider;
pub mod query;
pub mod regenerator;
pub mod render;
pub mod urls;

pub use adder::MediaAdder;
pub use builder::MediaLibraryBuilder;
pub use collections::Collection;
pub use config::MediaLibraryConfig;
pub use editor::MediaEditor;
pub use events::{MediaAdded, MediaConversionsRegenerated, MediaDeleted};
pub use files::MediaFiles;
pub use generators::{
    DefaultFileNameGenerator, DefaultPathGenerator, DefaultUrlGenerator, FileNameGenerator,
    PathGenerator, UrlGenerator,
};
pub use jobs::{GenerateMediaConversions, QueuedConversion, QueuedWatermark};
pub use library::{MediaLibrary, RegenerateReport};
pub use media::{
    Conversion, ConversionFit, Media, Watermark, WatermarkPosition, MAX_CONVERSION_DIMENSION,
    MAX_CONVERSION_PIXELS, MAX_EFFECT_SIGMA, MAX_WATERMARK_BYTES,
};
pub use provider::MediaLibraryServiceProvider;
pub use query::MediaQuery;
pub use regenerator::ConversionRegenerator;
pub use urls::MediaUrls;
