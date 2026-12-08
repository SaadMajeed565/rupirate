use laravel::config::Section;

/// Configuration for the site-search package.
#[derive(Clone, Section)]
pub struct SiteSearchConfig {
    /// How much more a title match is worth than a content match.
    #[env("SITE_SEARCH_TITLE_BOOST", default = 3)]
    pub title_boost: u32,
    /// Maximum results returned by a search.
    #[env("SITE_SEARCH_RESULTS_LIMIT", default = 10)]
    pub results_limit: usize,
    /// Minimum term length to index (shorter terms are ignored).
    #[env("SITE_SEARCH_MIN_TERM_LENGTH", default = 2)]
    pub min_term_length: usize,
    /// Default path for `site-search:save` / loading the index.
    #[env(
        "SITE_SEARCH_INDEX_PATH",
        default = "storage/app/site-search-index.json"
    )]
    pub index_path: String,
    /// Default path for saved crawl profiles.
    #[env(
        "SITE_SEARCH_PROFILES_PATH",
        default = "storage/app/site-search-profiles.json"
    )]
    pub profiles_path: String,
    /// Maximum pages one crawl fetches.
    #[env("SITE_SEARCH_MAX_CRAWL_PAGES", default = 10000)]
    pub max_crawl_pages: usize,
    /// User-Agent sent by crawls.
    #[env("SITE_SEARCH_CRAWL_USER_AGENT", default = "rupirate-site-search")]
    pub crawl_user_agent: String,
}
