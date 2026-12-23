use laravel::config::Section;

/// Configuration for the sluggable package.
///
/// These settings build the injected [`Slugs`](crate::Slugs) service.
/// A model's [`SlugOptions`](crate::SlugOptions) carry their own
/// settings and do not read this configuration, so two models can
/// slugify differently while the service keeps one application-wide
/// default for previews and imports.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct SluggableConfig {
    /// Separator joining slug words: `-`, `_`, or `.`. Anything else
    /// fails the boot, because it would break the URLs slugs live in.
    #[env("SLUGGABLE_SEPARATOR", default = "-")]
    pub separator: String,

    /// Maximum slug length in characters. `0` means the default cap (250).
    #[env("SLUGGABLE_MAX_LENGTH", default = 250)]
    pub max_length: usize,

    /// Whether accents are transliterated to ASCII (`café` becomes
    /// `cafe`). When false, slugs keep their letters as they are.
    #[env("SLUGGABLE_TRANSLITERATE", default = true)]
    pub transliterate: bool,

    /// Whether the default reserved words (`admin`, `login`, `api`,
    /// and friends) are refused as slugs.
    #[env("SLUGGABLE_RESERVED_DEFAULTS", default = true)]
    pub reserved_defaults: bool,

    /// Extra reserved words, comma-separated, on top of the defaults.
    /// Each word is slugified before it is reserved, so
    /// `Admin Panel, checkout` reserves `admin-panel` and `checkout`.
    #[env("SLUGGABLE_RESERVED", default = "")]
    pub reserved: String,
}
