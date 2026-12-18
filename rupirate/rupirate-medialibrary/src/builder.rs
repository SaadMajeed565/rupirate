//! Building a configured [`MediaLibrary`].
//!
//! Configuration is its own concept: `MediaLibrary::builder(&config)`
//! collects conversions, collections, disks, generators, and hooks,
//! and `build()` returns the library. The `with_*` methods on
//! `MediaLibrary` itself remain as deprecated shims and do the same thing.

use std::path::PathBuf;

use crate::collections::Collection;
use crate::config::MediaLibraryConfig;
use crate::generators::{FileNameGenerator, PathGenerator, UrlGenerator};
use crate::library::MediaLibrary;
use crate::media::Conversion;

/// Builder for a configured [`MediaLibrary`]. Start one with
/// [`MediaLibrary::builder`].
pub struct MediaLibraryBuilder {
    library: MediaLibrary,
}

#[allow(deprecated)] // delegates to the flat engine methods
impl MediaLibraryBuilder {
    pub(crate) fn new(config: &MediaLibraryConfig) -> Self {
        Self {
            library: MediaLibrary::new(config),
        }
    }

    /// Replace the conversions generated for images (default:
    /// `thumb` 150x150 and `preview` 800x800).
    pub fn conversions(mut self, conversions: Vec<Conversion>) -> Self {
        self.library = self.library.with_conversions(conversions);
        self
    }

    /// Register a conversion set for one model type + collection,
    /// replacing the global set for that pair.
    pub fn conversions_for(
        mut self,
        model_type: impl Into<String>,
        collection: impl Into<String>,
        conversions: Vec<Conversion>,
    ) -> Self {
        self.library = self
            .library
            .with_conversions_for(model_type, collection, conversions);
        self
    }

    /// Store conversions under a separate disk root.
    pub fn conversions_disk(mut self, root: impl Into<PathBuf>) -> Self {
        self.library = self.library.with_conversions_disk(root);
        self
    }

    /// Store one collection's files under its own disk root.
    pub fn collection_disk(
        mut self,
        collection: impl Into<String>,
        root: impl Into<PathBuf>,
    ) -> Self {
        self.library = self.library.with_collection_disk(collection, root);
        self
    }

    /// Register collection rules, replacing any previous set.
    pub fn collections(mut self, collections: Vec<Collection>) -> Self {
        self.library = self.library.with_collections(collections);
        self
    }

    /// Register (or replace) the rules for one collection.
    pub fn collection(mut self, collection: Collection) -> Self {
        self.library = self.library.with_collection(collection);
        self
    }

    /// Generate responsive width variants at these widths.
    pub fn responsive_widths(mut self, widths: Vec<u32>) -> Self {
        self.library = self.library.with_responsive_widths(widths);
        self
    }

    /// Replace the URL generator.
    pub fn url_generator<G: UrlGenerator + 'static>(mut self, generator: G) -> Self {
        self.library = self.library.with_url_generator(generator);
        self
    }

    /// Replace the path generator.
    pub fn path_generator<G: PathGenerator + 'static>(mut self, generator: G) -> Self {
        self.library = self.library.with_path_generator(generator);
        self
    }

    /// Replace the file-name generator.
    pub fn file_name_generator<G: FileNameGenerator + 'static>(mut self, generator: G) -> Self {
        self.library = self.library.with_file_name_generator(generator);
        self
    }

    /// Apply an image optimizer to generated conversion bytes.
    pub fn image_optimizer<F: Fn(&[u8]) -> Vec<u8> + Send + Sync + 'static>(
        mut self,
        optimizer: F,
    ) -> Self {
        self.library = self.library.with_image_optimizer(optimizer);
        self
    }

    /// Allow URL fetches to reach private / loopback hosts. Default
    /// `false` (the SSRF guard); only enable for a trusted source.
    pub fn allow_private_url_hosts(mut self, allow: bool) -> Self {
        self.library = self.library.with_url_fetch_allow_private_hosts(allow);
        self
    }

    /// Finish building the library.
    pub fn build(self) -> MediaLibrary {
        self.library
    }
}
