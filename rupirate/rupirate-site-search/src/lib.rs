//! Site Search — crawl a site's pages and search them.
//!
//! Spatie `spatie/laravel-site-search` style: crawl a site (or index
//! non-model documents by hand) into an in-memory inverted index and
//! search it, with highlighted snippets and section deep links.
//!
//! Where this fits next to the framework: Laravel Rust ships full
//! model search (`laravel::search` — `#[model(searchable)]`, database
//! and Meilisearch/Typesense engines, sync on model writes). Use that
//! for searching your own models. This crate covers what model search
//! does not: crawling rendered pages (yours or a static site's),
//! indexing page text and headings, and searching content that has no
//! model or database row behind it.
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
#[allow(deprecated)]
pub use search::Searchable;
pub use search::{
    tokenize, Document, Indexable, Profiles, SearchPage, SearchResult, SectionEntry, SiteSearch,
    STOPWORDS,
};
