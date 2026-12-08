use laravel::config::Section;

/// Configuration for the feed package.
#[derive(Clone, Section)]
pub struct FeedConfig {
    /// Default format served when no `?format=` is given and the feed
    /// has no format of its own. `rss`, `atom`, or `json`; anything else
    /// falls back to RSS.
    #[env("FEED_DEFAULT_FORMAT", default = "rss")]
    pub default_format: String,
}
