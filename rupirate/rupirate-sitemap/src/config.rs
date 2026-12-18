use laravel::config::Section;

/// The crawler's default User-Agent: the crate name and the running
/// crate version, so it can never go stale against `Cargo.toml`.
pub const DEFAULT_USER_AGENT: &str = concat!("rupirate-sitemap/", env!("CARGO_PKG_VERSION"));

/// Configuration for the sitemap package.
#[derive(Clone, Section)]
pub struct SitemapConfig {
    /// Base URL the sitemap is built for (also the crawl start).
    #[env("SITEMAP_BASE_URL", default = "http://localhost")]
    pub base_url: String,
    /// Default change frequency for URLs added without one.
    #[env("SITEMAP_DEFAULT_CHANGEFREQ", default = "weekly")]
    pub default_changefreq: String,
    /// Default priority for URLs added without one.
    #[env("SITEMAP_DEFAULT_PRIORITY", default = 0.5)]
    pub default_priority: f32,
    /// Default output path for `sitemap:generate`.
    #[env("SITEMAP_PATH", default = "public/sitemap.xml")]
    pub path: String,
    /// Maximum pages the crawler visits.
    #[env("SITEMAP_CRAWL_MAX_PAGES", default = 200)]
    pub crawl_max_pages: usize,
    /// XSL stylesheet URL for human-readable sitemaps in browsers.
    /// Unset means no stylesheet.
    #[env("SITEMAP_STYLESHEET")]
    pub stylesheet: Option<String>,
    /// Maximum URLs per file before `save` splits the sitemap into
    /// chunk files with an index. `0` disables splitting.
    #[env("SITEMAP_MAX_TAGS_PER_SITEMAP", default = 0)]
    pub max_tags_per_sitemap: usize,
    /// Per-request timeout in seconds for the crawler.
    #[env("SITEMAP_CRAWL_TIMEOUT_SECS", default = 10)]
    pub crawl_timeout_secs: u64,
    /// Concurrent requests the crawler makes (Spatie defaults to 10).
    #[env("SITEMAP_CRAWL_CONCURRENCY", default = 10)]
    pub crawl_concurrency: usize,
    /// How deep the crawler follows links (`0` = no limit). The seed
    /// page is depth 0.
    #[env("SITEMAP_CRAWL_MAX_DEPTH", default = 0)]
    pub crawl_max_depth: usize,
    /// Whether the crawler honours `robots.txt` (Spatie respects it by
    /// default).
    #[env("SITEMAP_RESPECT_ROBOTS", default = true)]
    pub respect_robots: bool,
    /// User-Agent sent by the crawler.
    #[env("SITEMAP_USER_AGENT", default = DEFAULT_USER_AGENT.to_string())]
    pub user_agent: String,
    /// Serve the shared sitemap index at `GET /sitemap-index.xml`.
    #[env("SITEMAP_SERVE_INDEX", default = false)]
    pub serve_index: bool,
}
