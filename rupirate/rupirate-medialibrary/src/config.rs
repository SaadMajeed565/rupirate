use laravel::config::Section;

/// Configuration for the media library.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct MediaLibraryConfig {
    /// Filesystem directory media files are stored under, relative to the
    /// application base path (or absolute).
    #[env("MEDIA_DISK_ROOT", default = "storage/app/media")]
    pub disk_root: String,

    /// URL prefix media files are served from (the app serves `disk_root`
    /// at this prefix, e.g. via the `public` disk or a route).
    #[env("MEDIA_URL_PREFIX", default = "/storage/media")]
    pub url_prefix: String,

    /// Name of the disk recorded on each media row.
    #[env("MEDIA_DISK", default = "local")]
    pub disk: String,

    /// Maximum accepted upload size in bytes. Larger payloads are rejected
    /// before they are written to disk or the database (default: 20 MiB).
    #[env("MEDIA_MAX_FILE_BYTES", default = 20_971_520)]
    pub max_file_bytes: u64,

    /// Maximum rows `media_for` returns in one call (default: 1000).
    /// Use `media_for_paged` for more rows (L3).
    #[env("MEDIA_LIST_LIMIT", default = 1000)]
    pub list_limit: u32,
}
