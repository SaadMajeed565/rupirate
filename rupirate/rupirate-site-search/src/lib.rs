//! Site Search — index content and search it.
//!
//! Spatie `spatie/laravel-site-search` style: crawl a site (or index
//! documents by hand) into an in-memory inverted index and search it.
//!
//! ```rust
//! use rupirate_site_search::{Document, SiteSearch};
//!
//! let search = SiteSearch::new();
//! search.index(Document::new("post-1", "Hello World", "The body…", "/posts/1"));
//! let results = search.search("hello");
//! ```

pub mod commands;
pub mod config;
pub mod crawl;
pub mod html;
pub mod http;
pub mod provider;
pub mod search;

pub use config::SiteSearchConfig;
pub use crawl::{CrawlConfig, CrawlError, CrawlOutcome, SearchProfile};
pub use html::ExtractedPage;
pub use provider::SiteSearchServiceProvider;
pub use search::{Document, SearchPage, SearchResult, Searchable, SectionEntry, SiteSearch};
