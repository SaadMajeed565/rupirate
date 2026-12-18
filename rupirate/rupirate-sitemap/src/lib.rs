//! Sitemap — XML sitemaps for Laravel Rust.
//!
//! Spatie `spatie/laravel-sitemap` style: build a sitemap by hand, or
//! crawl the site and generate one.
//!
//! ```rust
//! use rupirate_sitemap::{Changefreq, Sitemap, Url};
//!
//! let sitemap = Sitemap::new("https://example.com")
//!     .add_url("/")
//!     .add(Url::new("https://example.com/about").changefreq(Changefreq::Monthly).priority(0.8));
//! let xml = sitemap.to_xml().unwrap();
//! ```

pub mod commands;
pub mod config;
pub mod crawler;
pub mod http;
pub mod provider;
pub mod robots;
pub mod sitemap;
pub mod tags;

pub use config::{SitemapConfig, DEFAULT_USER_AGENT};
pub use crawler::{
    crawl, crawl_with_options, CrawlOptions, CrawlProfile, CrawlReport, CrawledPage, HasCrawledFn,
    ShouldCrawlFn, SitemapGenerator,
};
pub use provider::SitemapServiceProvider;
pub use robots::RobotsRules;
pub use sitemap::{
    Changefreq, GroupedReport, IssueSeverity, Sitemap, SitemapError, SitemapIndex, SitemapTag,
    Sitemapable, Url, ValidationIssue, MAX_SITEMAP_BYTES, MAX_URLS_PER_SITEMAP,
};
pub use tags::{
    Alternate, Image, News, Video, NEWS_ACCESS_REGISTRATION, NEWS_ACCESS_SUBSCRIPTION,
    NEWS_GENRE_BLOG, NEWS_GENRE_OPINION, NEWS_GENRE_OP_ED, NEWS_GENRE_PRESS_RELEASE,
    NEWS_GENRE_SATIRE, NEWS_GENRE_USER_GENERATED, VIDEO_OPTION_NO, VIDEO_OPTION_YES,
    VIDEO_PLATFORM_MOBILE, VIDEO_PLATFORM_TV, VIDEO_PLATFORM_WEB,
};
