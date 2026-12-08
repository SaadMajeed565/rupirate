//! The media library service: attach files to models, store them on disk,
//! generate image conversions, and look them up again.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use laravel::db;

use crate::collections::Collection;
use crate::config::MediaLibraryConfig;
use crate::download::fetch_url;
use crate::events::{MediaAdded, MediaConversionsRegenerated, MediaDeleted};
use crate::generators::{
    DefaultFileNameGenerator, DefaultPathGenerator, DefaultUrlGenerator, FileNameGenerator,
    PathGenerator, UrlGenerator,
};
use crate::jobs::{GenerateMediaConversions, QueuedConversion};
use crate::media::{
    decode_image, default_conversions, detect_mime, generate_conversion_from_image_with_mime,
    generate_responsive_variant, is_image_mime, is_renderable_mime, mime_to_image_format,
    resolve_mime_type, responsive_file_name, sanitize_file_name, Conversion, Media,
};
use crate::render::{render_preview, scratch_prefix_for};

use std::io::{Error, ErrorKind};

fn disk_root(root: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    root.canonicalize()
}

/// Ensure `dir` exists as a real directory under `root`, not a symlink escape.
fn ensure_media_subdirectory(root: &Path, dir: &Path) -> std::io::Result<()> {
    if dir
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "media path is a symlink",
        ));
    }
    std::fs::create_dir_all(dir)?;
    let root_canon = disk_root(root)?;
    let dir_canon = dir.canonicalize()?;
    if !dir_canon.starts_with(&root_canon) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "media path escapes disk root",
        ));
    }
    Ok(())
}

fn read_under_root(root: &Path, path: &Path) -> std::io::Result<Vec<u8>> {
    if path
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "refusing to read symlink",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "invalid media file path"))?;
    let root_canon = disk_root(root)?;
    let parent_canon = parent.canonicalize()?;
    if !parent_canon.starts_with(&root_canon) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "media path escapes disk root",
        ));
    }
    std::fs::read(path)
}

/// Write `bytes` to a brand-new file, refusing to follow a symlink at
/// the destination: `create_new` fails when the path already exists,
/// including when it is a (dangling) symlink, so a pre-planted link can
/// never redirect an upload onto another file (M2). A stale regular
/// file from a previous incarnation of the id (the database was reset
/// without clearing the disk) is removed first, so a fresh attach does
/// not fail on leftovers; a symlink is never removed or followed — the
/// write fails instead. Used for the original file and its conversions
/// in `add_media`, where both paths are fresh.
fn write_new_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if path
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "refusing to write through symlink",
        ));
    }
    let _ = std::fs::remove_file(path);
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

/// Overwrite a file that may already exist (regeneration), refusing to
/// follow a symlink at the destination. This is check-then-write (L6):
/// a local attacker able to swap the path between the check and the
/// write already has filesystem write access.
fn write_file_no_symlink(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if path
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "refusing to write through symlink",
        ));
    }
    std::fs::write(path, bytes)
}

/// Maximum length of a metadata string (`model_type`, `collection`,
/// `name`): 255 characters, matching the column convention other
/// crates use (L2).
const MAX_METADATA_CHARS: usize = 255;

/// Maximum file-name length: 255 bytes, the filesystem limit (L2).
const MAX_FILE_NAME_BYTES: usize = 255;

/// Rows read per page when sweeping the whole `media` table
/// (`clear_all`, `regenerate_conversions_report`): the table is never
/// loaded into memory in one `SELECT *` (issue a).
const PAGE_SIZE: i64 = 500;

/// The result of re-generating conversions: how many conversions were
/// (re)generated, and which media were skipped with why.
#[derive(Debug, Clone, Default)]
pub struct RegenerateReport {
    /// Conversions (re)generated.
    pub regenerated: usize,
    /// Media skipped (unreadable original, bad conversions directory,
    /// failed database update).
    pub skipped: usize,
    /// `(media id, reason)` for every skipped media.
    pub failures: Vec<(i64, String)>,
}

/// What one variant-generation pass wrote: the conversion names and
/// the responsive width map (`"320" -> file name`).
#[derive(Debug, Default)]
struct GeneratedVariants {
    names: Vec<String>,
    responsive: serde_json::Map<String, serde_json::Value>,
}

/// Options for one variant-generation pass.
struct VariantOptions<'a> {
    /// `None` means every applicable conversion; `Some(names)` means
    /// exactly those names (the queued job).
    only: Option<&'a [String]>,
    /// Generate responsive variants too (only on a full pass).
    include_responsive: bool,
    /// Overwrite existing files (regeneration) instead of requiring
    /// fresh paths (a new attach).
    overwrite: bool,
    /// Skip conversions marked `queued()` (a new attach defers them
    /// to the job).
    skip_queued: bool,
}

/// An image-optimizer hook: conversion bytes in, optimized bytes out.
type ImageOptimizerHook = Arc<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

/// Attach files to any model and generate image conversions for them.
///
/// Files live under `disk_root/<media id>/`, conversions under
/// `disk_root/<media id>/conversions/`, and one `media` row per file
/// records the owning model (`model_type` / `model_id`), the collection,
/// and the generated conversions.
///
/// Authorization is the application's job (M5): this library performs
/// no ownership checks. Any holder of a `MediaLibrary` can read or
/// delete any model's media by id, so an app must check the caller
/// owns the model before exposing add, read, or delete — for example
/// by wrapping its upload handlers in the framework's `Authenticated`
/// guard. (Spatie PHP does no auth either.)
pub struct MediaLibrary {
    root: PathBuf,
    url_prefix: String,
    disk: String,
    max_file_bytes: u64,
    list_limit: u32,
    conversions: Vec<Conversion>,
    conversions_root: Option<PathBuf>,
    collection_disks: HashMap<String, PathBuf>,
    collections: Vec<Collection>,
    model_conversions: Vec<(String, String, Vec<Conversion>)>,
    responsive_widths: Vec<u32>,
    url_generator: Arc<dyn UrlGenerator>,
    path_generator: Arc<dyn PathGenerator>,
    file_name_generator: Arc<dyn FileNameGenerator>,
    image_optimizer: Option<ImageOptimizerHook>,
    allow_private_hosts: bool,
}

impl MediaLibrary {
    pub fn new(config: &MediaLibraryConfig) -> Self {
        Self {
            root: PathBuf::from(&config.disk_root),
            url_prefix: config.url_prefix.trim_end_matches('/').to_string(),
            disk: config.disk.clone(),
            max_file_bytes: config.max_file_bytes.max(1),
            list_limit: config.list_limit.max(1),
            conversions: default_conversions(),
            conversions_root: None,
            collection_disks: HashMap::new(),
            collections: Vec::new(),
            model_conversions: Vec::new(),
            responsive_widths: Vec::new(),
            url_generator: Arc::new(DefaultUrlGenerator),
            path_generator: Arc::new(DefaultPathGenerator),
            file_name_generator: Arc::new(DefaultFileNameGenerator),
            image_optimizer: None,
            allow_private_hosts: false,
        }
    }

    /// Replace the conversions generated for images (default: `thumb`
    /// 150x150 and `preview` 800x800). Duplicate conversion names are
    /// dropped (the first wins) and empty names are dropped (L4): two
    /// conversions with the same name would silently overwrite each
    /// other on disk and in the `conversions` JSON.
    pub fn with_conversions(mut self, conversions: Vec<Conversion>) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.conversions = conversions
            .into_iter()
            .filter(|c| !c.name.trim().is_empty())
            .filter(|c| seen.insert(c.name.clone()))
            .collect();
        self
    }

    pub fn conversions(&self) -> &[Conversion] {
        &self.conversions
    }

    /// Store conversions under a separate disk root instead of under
    /// the media's own disk (upstream's `conversions_disk`). When
    /// unset, conversions live under the media's disk root.
    pub fn with_conversions_disk(mut self, root: impl Into<PathBuf>) -> Self {
        self.conversions_root = Some(root.into());
        self
    }

    /// The conversions disk root, if one was configured.
    pub fn conversions_disk(&self) -> Option<&Path> {
        self.conversions_root.as_deref()
    }

    /// Store one collection's files under its own disk root (upstream's
    /// per-collection disks). Rows in that collection record
    /// `disk = "collection:<name>"`.
    pub fn with_collection_disk(
        mut self,
        collection: impl Into<String>,
        root: impl Into<PathBuf>,
    ) -> Self {
        self.collection_disks.insert(collection.into(), root.into());
        self
    }

    /// The disk root configured for `collection`, if any.
    pub fn collection_disk(&self, collection: &str) -> Option<&Path> {
        self.collection_disks.get(collection).map(|p| p.as_path())
    }

    /// Register collection rules (single-file, accepted MIME types,
    /// fallback URL), replacing any previously registered set.
    pub fn with_collections(mut self, collections: Vec<Collection>) -> Self {
        self.collections = collections;
        self
    }

    /// Register (or replace) the rules for one collection.
    pub fn with_collection(mut self, collection: Collection) -> Self {
        self.collections.retain(|c| c.name != collection.name);
        self.collections.push(collection);
        self
    }

    /// The rules registered for `collection`, if any.
    pub fn collection(&self, collection: &str) -> Option<&Collection> {
        self.collections.iter().find(|c| c.name == collection)
    }

    /// Register a conversion set for one model type + collection
    /// (upstream's per-model conversions). It replaces the global set
    /// for that pair entirely; see [`MediaLibrary::conversions_for`]
    /// for the precedence.
    pub fn with_conversions_for(
        mut self,
        model_type: impl Into<String>,
        collection: impl Into<String>,
        conversions: Vec<Conversion>,
    ) -> Self {
        let model_type: String = model_type.into();
        let collection: String = collection.into();
        let mut seen = std::collections::HashSet::new();
        let conversions: Vec<Conversion> = conversions
            .into_iter()
            .filter(|c| !c.name.trim().is_empty())
            .filter(|c| seen.insert(c.name.clone()))
            .collect();
        self.model_conversions
            .retain(|(m, c, _)| !(m == &model_type && c == &collection));
        self.model_conversions
            .push((model_type, collection, conversions));
        self
    }

    /// The conversions that apply to a media of `model_type` in
    /// `collection`, in precedence order:
    ///
    /// 1. an exact `(model_type, collection)` registration wins;
    /// 2. otherwise the global conversions whose collection list is
    ///    empty or contains the collection.
    pub fn conversions_for(&self, model_type: &str, collection: &str) -> Vec<Conversion> {
        if let Some((_, _, set)) = self
            .model_conversions
            .iter()
            .find(|(m, c, _)| m == model_type && c == collection)
        {
            return set.clone();
        }
        self.conversions
            .iter()
            .filter(|c| c.applies_to_collection(collection))
            .cloned()
            .collect()
    }

    /// Generate responsive width variants for images at these widths
    /// (e.g. `[320, 640, 1024]`). Widths at or above the original are
    /// skipped (no upscaling). Empty by default: no variants.
    pub fn with_responsive_widths(mut self, widths: Vec<u32>) -> Self {
        let mut widths: Vec<u32> = widths.into_iter().filter(|w| *w > 0).collect();
        widths.sort_unstable();
        widths.dedup();
        self.responsive_widths = widths;
        self
    }

    /// The configured responsive widths.
    pub fn responsive_widths(&self) -> &[u32] {
        &self.responsive_widths
    }

    /// Replace the URL generator (default: `<prefix>/<id>/<file>`).
    pub fn with_url_generator<G: UrlGenerator + 'static>(mut self, generator: G) -> Self {
        self.url_generator = Arc::new(generator);
        self
    }

    /// Replace the path generator (default: `<root>/<id>/`).
    pub fn with_path_generator<G: PathGenerator + 'static>(mut self, generator: G) -> Self {
        self.path_generator = Arc::new(generator);
        self
    }

    /// Replace the file-name generator (default: the stored file name,
    /// `{conversion}-{stem}.{ext}` for conversions).
    pub fn with_file_name_generator<G: FileNameGenerator + 'static>(
        mut self,
        generator: G,
    ) -> Self {
        self.file_name_generator = Arc::new(generator);
        self
    }

    /// Apply an image optimizer to generated conversion and responsive
    /// bytes (bytes in, optimized bytes out). No inter-package
    /// dependency: wire the workspace's `rupirate-image-optimizer`
    /// crate into this hook from the application. When unset, bytes
    /// are stored as generated.
    pub fn with_image_optimizer<F: Fn(&[u8]) -> Vec<u8> + Send + Sync + 'static>(
        mut self,
        optimizer: F,
    ) -> Self {
        self.image_optimizer = Some(Arc::new(optimizer));
        self
    }

    /// Allow `add_media_from_url` to fetch private / loopback hosts.
    /// Default `false` (the SSRF guard). Only enable for a source the
    /// application trusts, or for tests against a local server.
    pub fn with_url_fetch_allow_private_hosts(mut self, allow: bool) -> Self {
        self.allow_private_hosts = allow;
        self
    }

    /// The disk root media files are stored under (for tests / tooling).
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn media_root_for_collection(&self, collection: &str) -> &Path {
        self.collection_disks
            .get(collection)
            .map(|p| p.as_path())
            .unwrap_or(&self.root)
    }

    fn conversions_root_for_collection(&self, collection: &str) -> &Path {
        self.conversions_root
            .as_deref()
            .unwrap_or_else(|| self.media_root_for_collection(collection))
    }

    fn disk_name_for_collection(&self, collection: &str) -> String {
        if self.collection_disks.contains_key(collection) {
            format!("collection:{collection}")
        } else {
            self.disk.clone()
        }
    }

    fn collection_def(&self, collection: &str) -> Option<&Collection> {
        self.collections.iter().find(|c| c.name == collection)
    }

    fn media_dir_for(&self, collection: &str, id: i64) -> PathBuf {
        self.path_generator
            .media_dir(self.media_root_for_collection(collection), id)
    }

    fn conversions_dir_for(&self, collection: &str, id: i64) -> PathBuf {
        self.path_generator
            .conversions_dir(self.conversions_root_for_collection(collection), id)
    }

    fn media_dir_for_media(&self, media: &Media) -> PathBuf {
        self.media_dir_for(&media.collection_name, media.id)
    }

    fn conversions_dir_for_media(&self, media: &Media) -> PathBuf {
        self.conversions_dir_for(&media.collection_name, media.id)
    }

    /// Remove a media's directories (originals and conversions).
    /// The conversions directory is removed first, and the per-id
    /// directory under the conversions root is removed too when the
    /// conversions live on a separate disk.
    fn remove_media_dirs(&self, media: &Media) -> std::io::Result<()> {
        let mut dirs = vec![
            self.conversions_dir_for_media(media),
            self.media_dir_for_media(media),
            self.path_generator.media_dir(
                self.conversions_root_for_collection(&media.collection_name),
                media.id,
            ),
        ];
        // Deepest first, so a conversions directory inside a per-id
        // directory is removed before its parent.
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        dirs.dedup();
        for dir in dirs {
            if dir.exists() {
                std::fs::remove_dir_all(&dir)?;
            }
        }
        Ok(())
    }

    /// One page of the whole `media` table by id cursor, for sweeps
    /// that must not load the table in one query (issue a).
    async fn media_page_after(&self, after_id: i64, limit: i64) -> laravel::Result<Vec<Media>> {
        db::query!(
            "SELECT id, uuid, model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, custom_properties, responsive_images, order_column, created_at, updated_at FROM media WHERE id > {after_id} ORDER BY id LIMIT {limit}"
        )
        .select_as::<Media>()
        .await
    }

    /// Dispatch an event best-effort: a listener failure must not fail
    /// the media operation.
    async fn emit<E: Send + Sync + 'static>(&self, event: E, label: &str) {
        if let Err(error) = laravel::event::dispatch(event).await {
            log::warn!("medialibrary: {label} dispatch failed: {error}");
        }
    }

    fn apply_optimizer(&self, bytes: &[u8]) -> Vec<u8> {
        match &self.image_optimizer {
            Some(hook) => hook(bytes),
            None => bytes.to_vec(),
        }
    }

    /// The stored file name of one of a media's conversions, with an
    /// extension matching the output bytes. Falls back to the
    /// historical `{name}-{file_name}` shape when the conversion is
    /// not in the applicable set (e.g. it was removed from the
    /// configuration after the file was generated).
    fn conversion_file_name_for(&self, media: &Media, name: &str) -> String {
        let conversions = self.conversions_for(&media.model_type, &media.collection_name);
        match conversions.iter().find(|c| c.name == name) {
            Some(conversion) => self.file_name_generator.conversion_file_name(
                conversion,
                &media.file_name,
                media.mime_type.as_deref(),
            ),
            None => format!(
                "{}-{}",
                sanitize_file_name(name),
                sanitize_file_name(&media.file_name)
            ),
        }
    }

    /// Decode the source image for variant generation: raster images
    /// decode directly; PDFs/videos render a preview frame from the
    /// stored original on disk. Returns `Ok(None)` when no variants
    /// apply (a non-image, an unrenderable type, or a renderer
    /// failure — the attach still succeeds, with no conversions).
    /// Returns `Err` when the bytes sniff as an image but cannot be
    /// decoded (issue b): the attach fails instead of storing a
    /// broken image with empty conversions.
    async fn source_image(
        &self,
        bytes: &[u8],
        mime: Option<&str>,
        original_path: &Path,
        media_dir: &Path,
        media_id: i64,
    ) -> Result<Option<image::DynamicImage>, String> {
        if is_image_mime(mime) {
            match decode_image(bytes) {
                Ok(img) => Ok(Some(img)),
                Err(e) => {
                    // Fail the attach only when the sniffed content is
                    // an image format this crate can decode (a corrupt
                    // PNG/JPEG/... is a real error). Other image types
                    // (AVIF, ICO, QOI, ...) are stored without
                    // conversions, like SVG.
                    if detect_mime(bytes)
                        .as_deref()
                        .is_some_and(|m| mime_to_image_format(m).is_some())
                    {
                        Err(format!("stored image could not be decoded: {e}"))
                    } else {
                        // Sniffed non-image (e.g. text claimed as an
                        // image): keep the historical behaviour —
                        // store with no conversions.
                        Ok(None)
                    }
                }
            }
        } else if is_renderable_mime(mime) {
            // The render runs an external process (pdftoppm/ffmpeg)
            // and can take seconds, so it runs on a blocking thread
            // instead of stalling the async executor. A render failure
            // (or a dropped blocking task) means no conversions; the
            // attach still succeeds.
            let original_path = original_path.to_path_buf();
            let mime_owned = mime.unwrap_or("").to_string();
            let scratch = scratch_prefix_for(media_dir, media_id);
            let rendered = tokio::task::spawn_blocking(move || {
                render_preview(&original_path, &mime_owned, &scratch)
            })
            .await
            .ok()
            .flatten();
            let Some(rendered) = rendered else {
                return Ok(None);
            };
            match decode_image(&rendered) {
                Ok(img) => Ok(Some(img)),
                Err(_) => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    /// Generate and write conversion + responsive files for one media.
    /// Individual conversion failures are skipped (a bad conversion
    /// must not fail the attach); a failure to create the conversions
    /// directory propagates. The eight parameters are the variant
    /// pass's inputs, so the too-many-arguments lint is allowed here
    /// by design.
    #[allow(clippy::too_many_arguments)]
    fn write_variants(
        &self,
        id: i64,
        collection: &str,
        file_name: &str,
        mime: Option<&str>,
        img: &image::DynamicImage,
        conversions: &[Conversion],
        options: &VariantOptions<'_>,
    ) -> laravel::Result<GeneratedVariants> {
        let conversions_dir = self.conversions_dir_for(collection, id);
        let conversions_root = self.conversions_root_for_collection(collection);
        ensure_media_subdirectory(conversions_root, &conversions_dir)
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        let mut outcome = GeneratedVariants::default();
        for conversion in conversions {
            if conversion.queued && options.skip_queued {
                continue;
            }
            if let Some(only) = options.only {
                if !only.iter().any(|name| name == &conversion.name) {
                    continue;
                }
            }
            let Ok(out) = generate_conversion_from_image_with_mime(img, conversion, mime) else {
                continue;
            };
            let out = self.apply_optimizer(&out);
            let path = conversions_dir.join(
                self.file_name_generator
                    .conversion_file_name(conversion, file_name, mime),
            );
            let written = if options.overwrite {
                write_file_no_symlink(&path, &out).is_ok()
            } else {
                write_new_file(&path, &out).is_ok()
            };
            if written {
                outcome.names.push(conversion.name.clone());
            }
        }
        if options.include_responsive {
            for &width in &self.responsive_widths {
                if width >= img.width() {
                    continue;
                }
                let Ok(out) = generate_responsive_variant(img, width, mime) else {
                    continue;
                };
                let out = self.apply_optimizer(&out);
                let name = responsive_file_name(width, file_name, mime);
                let path = conversions_dir.join(&name);
                let written = if options.overwrite {
                    write_file_no_symlink(&path, &out).is_ok()
                } else {
                    write_new_file(&path, &out).is_ok()
                };
                if written {
                    outcome
                        .responsive
                        .insert(width.to_string(), serde_json::Value::String(name));
                }
            }
        }
        Ok(outcome)
    }

    /// Remove a media row and its files, used to roll back a failed
    /// `add_media` (M1). Best effort: failures are ignored because the
    /// caller is already handling an error. Files go first, so a
    /// failure cannot leave files with no row behind on a retry.
    async fn rollback_media(&self, id: i64, collection: &str) {
        let dir = self.media_dir_for(collection, id);
        let conversions_dir = self.conversions_dir_for(collection, id);
        let conv_per_id = self
            .path_generator
            .media_dir(self.conversions_root_for_collection(collection), id);
        for d in [conversions_dir, dir, conv_per_id] {
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = db::query!("DELETE FROM media WHERE id = {id}")
            .delete()
            .await;
    }

    /// Attach a file to a model. `name` is the display name without
    /// extension; `file_name` is the stored file name (with extension).
    /// Image files get the configured conversions generated.
    ///
    /// Metadata strings are capped at 255 characters and the file name
    /// at 255 bytes (L2). The stored MIME type is verified against the
    /// bytes (M4): a claim in a different family than the sniffed
    /// content is rejected, and no claim stores the sniffed type.
    /// The eight arguments are the media's identity; they mirror the
    /// public `add_media` API, so the too-many-arguments lint is
    /// allowed here by design.
    #[allow(clippy::too_many_arguments)]
    pub async fn add_media(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        name: &str,
        file_name: &str,
        bytes: &[u8],
        mime_type: Option<&str>,
    ) -> laravel::Result<Media> {
        self.add_media_inner(
            model_type, model_id, collection, name, file_name, bytes, mime_type, None,
        )
        .await
    }

    /// Attach a file with arbitrary JSON custom properties (alt text,
    /// uploaded-by, ...). Otherwise identical to [`MediaLibrary::add_media`].
    #[allow(clippy::too_many_arguments)]
    pub async fn add_media_with_properties(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        name: &str,
        file_name: &str,
        bytes: &[u8],
        mime_type: Option<&str>,
        custom_properties: serde_json::Value,
    ) -> laravel::Result<Media> {
        self.add_media_inner(
            model_type,
            model_id,
            collection,
            name,
            file_name,
            bytes,
            mime_type,
            Some(custom_properties),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn add_media_inner(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        name: &str,
        file_name: &str,
        bytes: &[u8],
        mime_type: Option<&str>,
        custom_properties: Option<serde_json::Value>,
    ) -> laravel::Result<Media> {
        if bytes.len() as u64 > self.max_file_bytes {
            return Err(laravel::Error::msg(format!(
                "media file exceeds the {} byte limit",
                self.max_file_bytes
            )));
        }
        for (label, value) in [
            ("model_type", model_type),
            ("collection", collection),
            ("name", name),
        ] {
            if value.chars().count() > MAX_METADATA_CHARS {
                return Err(laravel::Error::msg(format!(
                    "media {label} exceeds {MAX_METADATA_CHARS} characters"
                )));
            }
        }
        // SECURITY (Phase 3): the stored file name is joined onto the
        // media directory — sanitize it to one segment first, so a
        // caller-supplied `../` can never escape the media root. The
        // sanitized name is what is stored in the database.
        let file_name = sanitize_file_name(file_name);
        if file_name.len() > MAX_FILE_NAME_BYTES {
            return Err(laravel::Error::msg(format!(
                "media file_name exceeds {MAX_FILE_NAME_BYTES} bytes"
            )));
        }
        let file_name = file_name.as_str();
        // M4: verify the claimed MIME against the content before
        // anything is stored.
        let mime = resolve_mime_type(mime_type, bytes).map_err(laravel::Error::msg)?;
        // Collection rules: a registered allow-list rejects other types.
        if let Some(def) = self.collection_def(collection) {
            if !def.accepts(mime.as_deref()) {
                return Err(laravel::Error::msg(format!(
                    "MIME type {} is not accepted in collection {collection}",
                    mime.as_deref().unwrap_or("unknown")
                )));
            }
        }
        let size = bytes.len() as i64;
        let now = laravel::now().timestamp();
        let uuid = uuid::Uuid::new_v4().to_string();
        let disk = self.disk_name_for_collection(collection);
        let custom_properties_json = custom_properties.as_ref().map(|v| v.to_string());
        let id: Option<i64> = db::query!(
            "INSERT INTO media (uuid, model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, custom_properties, responsive_images, order_column, created_at, updated_at) VALUES ({uuid}, {model_type}, {model_id}, {collection}, {name}, {file_name}, {mime}, {disk}, {size}, '[]', {custom_properties_json}, NULL, 0, {now}, {now}) RETURNING id"
        )
        .insert_returning_id()
        .await?;
        let id = id.ok_or_else(|| laravel::Error::msg("media insert returned no id"))?;
        let media = self
            .find(id)
            .await?
            .ok_or_else(|| laravel::Error::msg("media row disappeared after insert"))?;
        // The on-disk name of the original comes from the file-name
        // generator (default: the stored file name); the database
        // keeps the sanitized input name.
        let stored_file_name = self.file_name_generator.file_name(&media);

        let dir = self.media_dir_for(collection, id);
        let disk_root = self.media_root_for_collection(collection);
        let conversions = self.conversions_for(model_type, collection);
        // M1: the whole disk phase runs in one failure scope — any
        // error rolls the row and the files back, so a failed attach
        // never leaves a row or a file behind.
        match async {
            ensure_media_subdirectory(disk_root, &dir)
                .map_err(|e| laravel::Error::msg(e.to_string()))?;
            write_new_file(&dir.join(&stored_file_name), bytes)
                .map_err(|e| laravel::Error::msg(e.to_string()))?;
            let original_path = dir.join(&stored_file_name);
            let source = self
                .source_image(bytes, mime.as_deref(), &original_path, &dir, id)
                .await
                .map_err(laravel::Error::msg)?;
            let mut outcome = GeneratedVariants::default();
            if let Some(img) = source {
                outcome = self.write_variants(
                    id,
                    collection,
                    file_name,
                    mime.as_deref(),
                    &img,
                    &conversions,
                    &VariantOptions {
                        only: None,
                        include_responsive: true,
                        overwrite: false,
                        skip_queued: true,
                    },
                )?;
            }
            let conversions_json =
                serde_json::to_string(&outcome.names).unwrap_or_else(|_| "[]".to_string());
            let responsive_json = if outcome.responsive.is_empty() {
                None
            } else {
                Some(serde_json::Value::Object(outcome.responsive).to_string())
            };
            let now = laravel::now().timestamp();
            db::query!("UPDATE media SET conversions = {conversions_json}, responsive_images = {responsive_json}, updated_at = {now} WHERE id = {id}")
                .update()
                .await?;
            Ok(())
        }
        .await
        {
            Ok(()) => {}
            Err(err) => {
                self.rollback_media(id, collection).await;
                return Err(err);
            }
        };

        // Single-file collection: the new media replaces the model's
        // previous media in the collection. Best-effort: the new media
        // is already stored, so a failure here is logged, not fatal.
        if self
            .collection_def(collection)
            .is_some_and(|c| c.single_file)
        {
            if let Ok(others) = self.media_for(model_type, model_id, collection).await {
                for other in others {
                    if other.id != id {
                        if let Err(e) = self.delete_media(other.id).await {
                            log::warn!(
                                "medialibrary: single-file collection {collection}: could not remove old media {}: {e}",
                                other.id
                            );
                        }
                    }
                }
            }
        }

        let media = self
            .find(id)
            .await?
            .ok_or_else(|| laravel::Error::msg("media row disappeared after insert"))?;

        // Queued conversions run on the queue, not in the request.
        // The job carries the conversion definitions, so it
        // regenerates exactly what was configured here even if the
        // application later changes its conversion set. A dispatch
        // failure is logged, not fatal: the conversions can still be
        // generated later with `media:regenerate`.
        let queued: Vec<QueuedConversion> = conversions
            .iter()
            .filter(|c| c.queued)
            .map(QueuedConversion::from)
            .collect();
        if !queued.is_empty() {
            let job = GenerateMediaConversions {
                media_id: id,
                conversions: queued,
            };
            if let Err(e) = laravel::queue::dispatch(job).await {
                log::warn!("medialibrary: failed to dispatch conversion job for media {id}: {e}");
            }
        }

        self.emit(
            MediaAdded {
                media: media.clone(),
            },
            "MediaAdded",
        )
        .await;
        Ok(media)
    }

    /// Attach a file fetched from an HTTP(S) URL. The file name comes
    /// from the URL path; the MIME type from the response's
    /// `Content-Type` (verified against the bytes, as in `add_media`).
    /// Only `http(s)` URLs are accepted, private hosts are rejected
    /// unless `with_url_fetch_allow_private_hosts` was set, the
    /// download is capped at `MEDIA_MAX_FILE_BYTES`, and the request
    /// times out after 10 seconds (30 seconds total with redirects).
    pub async fn add_media_from_url(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        name: &str,
        url: &str,
    ) -> laravel::Result<Media> {
        let fetched = fetch_url(url, self.max_file_bytes, self.allow_private_hosts).await?;
        let file_name =
            file_name_with_extension(&fetched.file_name, fetched.content_type.as_deref());
        self.add_media_inner(
            model_type,
            model_id,
            collection,
            name,
            &file_name,
            &fetched.bytes,
            fetched.content_type.as_deref(),
            None,
        )
        .await
    }

    /// Attach a file from base64 data: either raw base64, or a data
    /// URI (`data:image/png;base64,...` — the MIME type in the URI
    /// wins over `mime_type` when both are given). The eight arguments
    /// mirror the `add_media` family, so the too-many-arguments lint
    /// is allowed here by design.
    #[allow(clippy::too_many_arguments)]
    pub async fn add_media_from_base64(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        name: &str,
        file_name: &str,
        data: &str,
        mime_type: Option<&str>,
    ) -> laravel::Result<Media> {
        let (bytes, data_mime) = decode_base64_data(data)?;
        let mime = data_mime.as_deref().or(mime_type);
        self.add_media_inner(
            model_type, model_id, collection, name, file_name, &bytes, mime, None,
        )
        .await
    }

    /// Attach a file read from disk at `path` (a trusted path supplied
    /// by the application, not user input). The file name comes from
    /// the path; the bytes go through the same MIME sniffing and size
    /// limits as `add_media`.
    pub async fn add_media_from_disk(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        name: &str,
        path: &Path,
        mime_type: Option<&str>,
    ) -> laravel::Result<Media> {
        let bytes = std::fs::read(path)
            .map_err(|e| laravel::Error::msg(format!("could not read {}: {e}", path.display())))?;
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_string());
        self.add_media_inner(
            model_type, model_id, collection, name, &file_name, &bytes, mime_type, None,
        )
        .await
    }

    /// Replace a media's custom properties wholesale. Returns whether
    /// a row was updated.
    pub async fn set_custom_properties(
        &self,
        media_id: i64,
        properties: Option<serde_json::Value>,
    ) -> laravel::Result<bool> {
        let json = properties.as_ref().map(|v| v.to_string());
        let now = laravel::now().timestamp();
        let updated = db::query!(
            "UPDATE media SET custom_properties = {json}, updated_at = {now} WHERE id = {media_id}"
        )
        .update()
        .await?;
        Ok(updated > 0)
    }

    /// Set one custom property, merging it into the existing JSON
    /// object (a non-object value is replaced by an object holding
    /// just this key). Returns whether a row was updated.
    pub async fn update_custom_property(
        &self,
        media_id: i64,
        key: &str,
        value: serde_json::Value,
    ) -> laravel::Result<bool> {
        let Some(media) = self.find(media_id).await? else {
            return Ok(false);
        };
        let mut map = media
            .custom_properties
            .as_ref()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        map.insert(key.to_string(), value);
        self.set_custom_properties(media_id, Some(serde_json::Value::Object(map)))
            .await
    }

    /// Set a media's sort position (`order_column`). Returns whether a
    /// row was updated.
    pub async fn set_order(&self, media_id: i64, order: i64) -> laravel::Result<bool> {
        let now = laravel::now().timestamp();
        let updated = db::query!(
            "UPDATE media SET order_column = {order}, updated_at = {now} WHERE id = {media_id}"
        )
        .update()
        .await?;
        Ok(updated > 0)
    }

    /// Reorder a model's media in a collection: `ids` in the new
    /// order, position 0 first. Ids that do not belong to this
    /// model + collection are ignored. Returns how many rows were
    /// updated.
    pub async fn reorder(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        ids: &[i64],
    ) -> laravel::Result<usize> {
        let now = laravel::now().timestamp();
        let mut updated = 0usize;
        for (position, id) in ids.iter().enumerate() {
            let position = position as i64;
            let n = db::query!("UPDATE media SET order_column = {position}, updated_at = {now} WHERE id = {id} AND model_type = {model_type} AND model_id = {model_id} AND collection_name = {collection}")
                .update()
                .await?;
            updated += n as usize;
        }
        Ok(updated)
    }

    /// All media of a model in a collection, in insertion order, capped
    /// at the configured list limit (`MEDIA_LIST_LIMIT`, default 1000).
    /// Use `media_for_paged` for more rows (L3).
    pub async fn media_for(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
    ) -> laravel::Result<Vec<Media>> {
        self.media_for_limited(model_type, model_id, collection, self.list_limit)
            .await
    }

    /// All media of a model in a collection, in insertion order, capped
    /// at `limit` rows.
    pub async fn media_for_limited(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        limit: u32,
    ) -> laravel::Result<Vec<Media>> {
        self.media_for_paged(model_type, model_id, collection, limit, 0)
            .await
    }

    /// One page of a model's media in a collection (`limit` rows
    /// starting at `offset`), in insertion order.
    pub async fn media_for_paged(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
        limit: u32,
        offset: u32,
    ) -> laravel::Result<Vec<Media>> {
        let limit = limit as i64;
        let offset = offset as i64;
        db::query!(
            "SELECT id, uuid, model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, custom_properties, responsive_images, order_column, created_at, updated_at FROM media WHERE model_type = {model_type} AND model_id = {model_id} AND collection_name = {collection} ORDER BY order_column, id LIMIT {limit} OFFSET {offset}"
        )
        .select_as::<Media>()
        .await
    }

    /// The first media of a model in a collection, if any.
    pub async fn first_media(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
    ) -> laravel::Result<Option<Media>> {
        Ok(self
            .media_for_limited(model_type, model_id, collection, 1)
            .await?
            .into_iter()
            .next())
    }

    /// One media row by id.
    pub async fn find(&self, id: i64) -> laravel::Result<Option<Media>> {
        db::query!("SELECT id, uuid, model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, custom_properties, responsive_images, order_column, created_at, updated_at FROM media WHERE id = {id}")
            .select_one_as()
            .await
    }

    /// One media row by UUID (`None` when the row has no UUID — rows
    /// created before the 2026-12-06 migration have none).
    pub async fn find_by_uuid(&self, uuid: &str) -> laravel::Result<Option<Media>> {
        db::query!("SELECT id, uuid, model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, custom_properties, responsive_images, order_column, created_at, updated_at FROM media WHERE uuid = {uuid}")
            .select_one_as()
            .await
    }

    /// Delete a media row and its files from disk. Returns whether a row
    /// was deleted. Files are removed first, so a failure leaves the
    /// row and a retry works (issue c).
    pub async fn delete_media(&self, id: i64) -> laravel::Result<bool> {
        let Some(media) = self.find(id).await? else {
            return Ok(false);
        };
        self.remove_media_dirs(&media)
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        let deleted = db::query!("DELETE FROM media WHERE id = {id}")
            .delete()
            .await?;
        if deleted > 0 {
            self.emit(MediaDeleted { media }, "MediaDeleted").await;
        }
        Ok(deleted > 0)
    }

    /// Delete all media rows and files for one model + collection.
    /// Only the directories of rows in that collection are removed
    /// (the H1-safe clear semantics). Returns the number of rows
    /// removed.
    pub async fn clear_collection(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
    ) -> laravel::Result<i64> {
        let mut removed = 0i64;
        let mut after = 0i64;
        loop {
            let limit = PAGE_SIZE;
            let page = db::query!(
                "SELECT id, uuid, model_type, model_id, collection_name, name, file_name, mime_type, disk, size, conversions, custom_properties, responsive_images, order_column, created_at, updated_at FROM media WHERE model_type = {model_type} AND model_id = {model_id} AND collection_name = {collection} AND id > {after} ORDER BY id LIMIT {limit}"
            )
            .select_as::<Media>()
            .await?;
            if page.is_empty() {
                break;
            }
            let page_len = page.len();
            for media in &page {
                self.remove_media_dirs(media)
                    .map_err(|e| laravel::Error::msg(e.to_string()))?;
                after = media.id;
            }
            for media in &page {
                let id = media.id;
                removed += db::query!("DELETE FROM media WHERE id = {id}")
                    .delete()
                    .await? as i64;
                self.emit(
                    MediaDeleted {
                        media: media.clone(),
                    },
                    "MediaDeleted",
                )
                .await;
            }
            if page_len < PAGE_SIZE as usize {
                break;
            }
        }
        Ok(removed)
    }

    /// Public URL of a media file, or of one of its conversions. File
    /// names are percent-encoded (L1), so `?`, `#`, and spaces cannot
    /// inject a query string or fragment into the URL. The conversion
    /// file name's extension matches the output bytes (a JPEG
    /// original's thumbnail links to `.jpg`).
    pub fn url(&self, media: &Media, conversion: Option<&str>) -> String {
        match conversion {
            Some(name) => {
                let name = sanitize_file_name(name);
                let file_name = self.conversion_file_name_for(media, &name);
                self.url_generator
                    .url(&self.url_prefix, media, &file_name, Some(&name))
            }
            None => {
                let file_name = self.file_name_generator.file_name(media);
                self.url_generator
                    .url(&self.url_prefix, media, &file_name, None)
            }
        }
    }

    /// The fallback URL registered for a collection, if any.
    pub fn fallback_url(&self, collection: &str) -> Option<&str> {
        self.collection_def(collection)
            .and_then(|c| c.fallback_url.as_deref())
    }

    /// The URL of the first media of a model in a collection, or the
    /// collection's fallback URL when the model has no media there
    /// (`None` when there is neither).
    pub async fn url_or_fallback(
        &self,
        model_type: &str,
        model_id: i64,
        collection: &str,
    ) -> laravel::Result<Option<String>> {
        if let Some(media) = self.first_media(model_type, model_id, collection).await? {
            return Ok(Some(self.url(&media, None)));
        }
        Ok(self.fallback_url(collection).map(str::to_string))
    }

    /// The `srcset` value for a media's responsive variants
    /// (`"<url> 320w, <url> 640w"`), or `None` when no variants were
    /// generated.
    pub fn responsive_srcset(&self, media: &Media) -> Option<String> {
        let widths = media.responsive_widths();
        if widths.is_empty() {
            return None;
        }
        Some(
            widths
                .iter()
                .map(|w| format!("{} {w}w", self.responsive_url(media, *w)))
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    /// The URL of one responsive variant. Falls back to the original's
    /// URL when no variant was generated at that width.
    pub fn responsive_url(&self, media: &Media, width: u32) -> String {
        match media.responsive_file(width) {
            Some(file_name) => self.url_generator.url(
                &self.url_prefix,
                media,
                file_name,
                Some(&format!("responsive-{width}w")),
            ),
            None => self.url(media, None),
        }
    }

    /// Read a stored file's bytes (original or conversion).
    pub fn read(&self, media: &Media, conversion: Option<&str>) -> std::io::Result<Vec<u8>> {
        match conversion {
            Some(name) => {
                let name = sanitize_file_name(name);
                let file_name = self.conversion_file_name_for(media, &name);
                let path = self.conversions_dir_for_media(media).join(file_name);
                read_under_root(
                    self.conversions_root_for_collection(&media.collection_name),
                    &path,
                )
            }
            None => {
                let file_name = self.file_name_generator.file_name(media);
                let path = self.media_dir_for_media(media).join(&file_name);
                read_under_root(
                    self.media_root_for_collection(&media.collection_name),
                    &path,
                )
            }
        }
    }

    /// Delete every media row and its files. Returns the number of rows removed.
    ///
    /// Only the directories of rows in the `media` table are removed —
    /// unrelated files sitting in the disk root are left alone, and the
    /// root directory itself is removed only when it ends up empty
    /// (H1). Refuses when the disk root is a symlink. Files are
    /// deleted before the rows, so a failure leaves the rows untouched
    /// and a re-run can finish the job. The table is swept by id
    /// cursor in pages of 500, never loaded in one query (issue a).
    pub async fn clear_all(&self) -> laravel::Result<i64> {
        if self
            .root
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(laravel::Error::msg(
                "media disk root is a symlink; refusing to clear",
            ));
        }
        let mut removed = 0i64;
        let mut after = 0i64;
        loop {
            let page = self.media_page_after(after, PAGE_SIZE).await?;
            if page.is_empty() {
                break;
            }
            let page_len = page.len();
            for media in &page {
                self.remove_media_dirs(media)
                    .map_err(|e| laravel::Error::msg(e.to_string()))?;
                after = media.id;
            }
            for media in &page {
                let id = media.id;
                removed += db::query!("DELETE FROM media WHERE id = {id}")
                    .delete()
                    .await? as i64;
            }
            if page_len < PAGE_SIZE as usize {
                break;
            }
        }
        // Each disk root is removed only when it ends up empty.
        let _ = std::fs::remove_dir(&self.root);
        if let Some(root) = &self.conversions_root {
            let _ = std::fs::remove_dir(root);
        }
        for root in self.collection_disks.values() {
            let _ = std::fs::remove_dir(root);
        }
        Ok(removed)
    }

    /// Regenerate one media's conversions from its stored original.
    /// `conversions` is the set to generate from; `only`: `None`
    /// means every conversion in that set, `Some(names)` means
    /// exactly those. When `merge` is true the new names are unioned
    /// into the stored list (the queued job); otherwise the stored
    /// list is replaced (a full regeneration). Returns the names
    /// written this run, or a reason string when the media was
    /// skipped. Also bumps `updated_at` (issue d).
    async fn regenerate_one(
        &self,
        media: &Media,
        conversions: &[Conversion],
        only: Option<&[String]>,
        merge: bool,
    ) -> Result<Vec<String>, String> {
        let bytes = self
            .read(media, None)
            .map_err(|e| format!("original file could not be read: {e}"))?;
        let media_dir = self.media_dir_for_media(media);
        let original_path = media_dir.join(self.file_name_generator.file_name(media));
        let source = self
            .source_image(
                &bytes,
                media.mime_type.as_deref(),
                &original_path,
                &media_dir,
                media.id,
            )
            .await?;
        let Some(img) = source else {
            return Err("original is not a decodable image".to_string());
        };
        let outcome = self
            .write_variants(
                media.id,
                &media.collection_name,
                &media.file_name,
                media.mime_type.as_deref(),
                &img,
                conversions,
                &VariantOptions {
                    only,
                    include_responsive: only.is_none(),
                    overwrite: true,
                    skip_queued: false,
                },
            )
            .map_err(|e| e.to_string())?;
        let names = if merge {
            let mut names = media.conversions.clone().unwrap_or_default();
            for name in &outcome.names {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            names
        } else {
            outcome.names.clone()
        };
        let responsive = if merge {
            let mut map = media
                .responsive_images
                .as_ref()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            map.extend(outcome.responsive.clone());
            map
        } else {
            outcome.responsive.clone()
        };
        let conversions_json = serde_json::to_string(&names).unwrap_or_else(|_| "[]".to_string());
        let responsive_json = if responsive.is_empty() {
            None
        } else {
            Some(serde_json::Value::Object(responsive.clone()).to_string())
        };
        let now = laravel::now().timestamp();
        let id = media.id;
        db::query!("UPDATE media SET conversions = {conversions_json}, responsive_images = {responsive_json}, updated_at = {now} WHERE id = {id}")
            .update()
            .await
            .map_err(|e| e.to_string())?;
        let mut updated = media.clone();
        updated.conversions = Some(names);
        updated.responsive_images = if responsive.is_empty() {
            None
        } else {
            Some(serde_json::Value::Object(responsive))
        };
        updated.updated_at = laravel::now().into();
        self.emit(
            MediaConversionsRegenerated {
                media: updated,
                conversions: outcome.names.clone(),
            },
            "MediaConversionsRegenerated",
        )
        .await;
        Ok(outcome.names)
    }

    /// Re-generate conversions for every stored image from its
    /// original, skipping media that cannot be regenerated and
    /// reporting them instead of aborting the run (M3). The table is
    /// swept by id cursor in pages of 500 (issue a).
    pub async fn regenerate_conversions_report(&self) -> laravel::Result<RegenerateReport> {
        let mut report = RegenerateReport::default();
        let mut after = 0i64;
        loop {
            let page = self.media_page_after(after, PAGE_SIZE).await?;
            if page.is_empty() {
                break;
            }
            let page_len = page.len();
            for media in page {
                after = media.id;
                if !is_image_mime(media.mime_type.as_deref())
                    && !is_renderable_mime(media.mime_type.as_deref())
                {
                    continue;
                }
                match self
                    .regenerate_one(
                        &media,
                        &self.conversions_for(&media.model_type, &media.collection_name),
                        None,
                        false,
                    )
                    .await
                {
                    Ok(names) => report.regenerated += names.len(),
                    Err(reason) => {
                        report.skipped += 1;
                        report.failures.push((media.id, reason));
                    }
                }
            }
            if page_len < PAGE_SIZE as usize {
                break;
            }
        }
        Ok(report)
    }

    /// Re-generate conversions for every stored image from its original.
    /// Returns the number of conversions (re)generated, or an error
    /// summarising the media that were skipped (M3).
    pub async fn regenerate_conversions(&self) -> laravel::Result<usize> {
        let report = self.regenerate_conversions_report().await?;
        if report.skipped == 0 {
            return Ok(report.regenerated);
        }
        let details = report
            .failures
            .iter()
            .map(|(id, why)| format!("{id}: {why}"))
            .collect::<Vec<_>>()
            .join("; ");
        Err(laravel::Error::msg(format!(
            "regenerated {} conversion(s), skipped {} media: {details}",
            report.regenerated, report.skipped
        )))
    }

    /// Re-generate the named conversions of one media row (the queued
    /// conversion job calls this). Returns how many conversions were
    /// written. The stored conversion list gains the new names; other
    /// names are left alone.
    pub async fn regenerate_conversions_for_media(
        &self,
        id: i64,
        names: &[String],
    ) -> laravel::Result<usize> {
        let Some(media) = self.find(id).await? else {
            return Err(laravel::Error::msg(format!("media {id} not found")));
        };
        let conversions = self.conversions_for(&media.model_type, &media.collection_name);
        let written = self
            .regenerate_one(&media, &conversions, Some(names), true)
            .await
            .map_err(laravel::Error::msg)?;
        Ok(written.len())
    }

    /// Re-generate the given conversions of one media row (the queued
    /// conversion job calls this with the definitions from its
    /// payload). Returns how many conversions were written. The
    /// stored conversion list gains the new names; other names are
    /// left alone.
    pub async fn regenerate_conversions_with(
        &self,
        id: i64,
        conversions: &[Conversion],
    ) -> laravel::Result<usize> {
        let Some(media) = self.find(id).await? else {
            return Err(laravel::Error::msg(format!("media {id} not found")));
        };
        let written = self
            .regenerate_one(&media, conversions, None, true)
            .await
            .map_err(laravel::Error::msg)?;
        Ok(written.len())
    }
}

/// Decode base64 data: raw base64, or a data URI
/// (`data:image/png;base64,...` — the URI's MIME type is returned
/// alongside the bytes). Whitespace in the payload is ignored.
fn decode_base64_data(data: &str) -> laravel::Result<(Vec<u8>, Option<String>)> {
    use base64::Engine as _;
    let (payload, mime) = if let Some(rest) = data.trim_start().strip_prefix("data:") {
        let Some((header, payload)) = rest.split_once(',') else {
            return Err(laravel::Error::msg("invalid data URI: missing comma"));
        };
        let mime = header
            .split(';')
            .next()
            .filter(|m| !m.is_empty())
            .map(str::to_string);
        (payload, mime)
    } else {
        (data, None)
    };
    let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&cleaned)
        .map_err(|e| laravel::Error::msg(format!("invalid base64 data: {e}")))?;
    Ok((bytes, mime))
}

/// Append an extension from the MIME type when a file name has none
/// (a URL path ending in `/photo` with `Content-Type: image/png`
/// becomes `photo.png`).
fn file_name_with_extension(file_name: &str, mime: Option<&str>) -> String {
    if file_name.contains('.') {
        return file_name.to_string();
    }
    let ext = mime.and_then(|m| match m.to_ascii_lowercase().as_str() {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "application/pdf" => Some("pdf"),
        "text/plain" => Some("txt"),
        _ => None,
    });
    match ext {
        Some(ext) => format!("{file_name}.{ext}"),
        None => file_name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_sanitized_to_one_segment() {
        // SECURITY (Phase 3): add_media joins file_name onto the media
        // directory — a ../ in the name must not escape it.
        assert_eq!(sanitize_file_name("photo.png"), "photo.png");
        assert_eq!(sanitize_file_name("../../evil.png"), "evil.png");
        assert_eq!(sanitize_file_name("/etc/passwd"), "passwd");
        assert_eq!(sanitize_file_name("..\\evil.png"), "evil.png");
        assert_eq!(sanitize_file_name("a/b/c.png"), "c.png");
        assert_eq!(sanitize_file_name(""), "file");
        assert_eq!(sanitize_file_name(".."), "file");
        assert_eq!(sanitize_file_name("/"), "file");
        assert_eq!(sanitize_file_name("...png"), "...png");
        assert_eq!(sanitize_file_name("photo\0.exe.png"), "photo.exe.png");
        assert_eq!(sanitize_file_name("\0\0"), "file");
    }

    #[test]
    fn base64_data_decodes_raw_and_data_uri() {
        let (bytes, mime) = decode_base64_data("aGVsbG8=").unwrap();
        assert_eq!(bytes, b"hello");
        assert!(mime.is_none());
        let (bytes, mime) = decode_base64_data("data:image/png;base64,aGVsbG8=").unwrap();
        assert_eq!(bytes, b"hello");
        assert_eq!(mime.as_deref(), Some("image/png"));
        assert!(decode_base64_data("!!!").is_err());
        assert!(decode_base64_data("data:image/png;base64").is_err());
    }

    #[test]
    fn url_file_names_gain_an_extension_from_mime() {
        assert_eq!(
            file_name_with_extension("photo", Some("image/png")),
            "photo.png"
        );
        assert_eq!(
            file_name_with_extension("photo.jpg", Some("image/png")),
            "photo.jpg"
        );
        assert_eq!(
            file_name_with_extension("file", Some("application/pdf")),
            "file.pdf"
        );
        assert_eq!(
            file_name_with_extension("file", Some("application/octet-stream")),
            "file"
        );
    }
}
