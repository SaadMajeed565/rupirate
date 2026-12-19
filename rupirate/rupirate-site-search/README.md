# rupirate-site-search

[![crates.io](https://img.shields.io/crates/v/rupirate-site-search.svg)](https://crates.io/crates/rupirate-site-search)
[![downloads](https://img.shields.io/crates/d/rupirate-site-search.svg)](https://crates.io/crates/rupirate-site-search)
[![license](https://img.shields.io/crates/l/rupirate-site-search.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-site-search/LICENSE)
[![docs.rs](https://docs.rs/rupirate-site-search/badge.svg)](https://docs.rs/rupirate-site-search)

Site Search adds search to a Laravel Rust site. You point it at a site and it crawls the pages into an in-memory inverted index, or you index documents by hand, and either way you get ranked results with highlighted snippets and section deep links. Crawled pages, static content, and records with no model behind them are what this package covers.

**Note:** For searching your own models, use the framework's built-in model search (`laravel::search`) instead. It syncs with model writes and has database and Meilisearch/Typesense engines. This package is for crawled pages and content with no model or database row behind it.

## Features

- Crawl a site with same-origin and path-subtree rules, `robots.txt`, and SSRF protection.
- An in-memory inverted index with title boost, English stopwords, and ANDed terms.
- Search profiles saved to a file, with `site-search:crawl` and `site-search:create-profile` commands.
- Highlighted snippets with escaped HTML, section deep links, and pagination.
- Custom properties on documents, and heading entries with anchors.
- JSON persistence for the index, plus a `GET /search?q=...` route.
- Index any non-model record yourself through the `Indexable` trait.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["site_search"] }
```

```bash
cargo add rupirate --features site_search
```

Or install the crate directly:

```toml
[dependencies]
rupirate-site-search = "0.3.1"
```

Examples use the facade paths (`rupirate::site_search::`). If you installed the crate directly, use `rupirate_site_search::` instead.

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::site_search::SiteSearchServiceProvider);
});
```

No migration is needed. The index lives in memory. The provider registers the `SiteSearch` service, the `site-search:*` commands, and a `GET /search` route. Use `site-search:save` and `site-search:load` to persist the index across restarts.

## Quick Start

Index documents by hand and search them:

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn search_blog() -> Vec<String> {
    let search = SiteSearch::new();
    search.index(
        Document::new("post-1", "Hello World", "The body.", "/posts/1").kind("post"),
    );
    search.index(
        Document::new("post-2", "Goodbye World", "Another body.", "/posts/2").kind("post"),
    );

    search
        .search("hello")
        .iter()
        .map(|hit| format!("{} ({}) - {}", hit.document.title, hit.score, hit.url_with_anchor()))
        .collect()
}
```

Or crawl a site and let the package index its pages. Crawling is blocking work, so run it from a command or a blocking thread:

```rust
use rupirate::site_search::{CrawlConfig, CrawlError, SiteSearch};

pub fn crawl_blog(search: &SiteSearch) -> Result<usize, CrawlError> {
    let outcome = search.crawl(&CrawlConfig::new("https://example.com/blog")?)?;
    Ok(outcome.pages_indexed)
}
```

Results come back best first. Each hit carries the document, a score, a plain snippet, a highlighted snippet, and the anchor of the first matching section when there is one.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `SITE_SEARCH_TITLE_BOOST` | `3` | How much more a title match is worth than a content match. |
| `SITE_SEARCH_RESULTS_LIMIT` | `10` | Maximum results returned by a search. |
| `SITE_SEARCH_MIN_TERM_LENGTH` | `2` | Minimum term length to index. Shorter terms are ignored. |
| `SITE_SEARCH_INDEX_PATH` | `storage/app/site-search-index.json` | Default path for saving and loading the index. |
| `SITE_SEARCH_PROFILES_PATH` | `storage/app/site-search-profiles.json` | Default path for saved crawl profiles. |
| `SITE_SEARCH_MAX_CRAWL_PAGES` | `10000` | Maximum pages one crawl fetches. |
| `SITE_SEARCH_CRAWL_USER_AGENT` | `rupirate-site-search` | User-Agent sent by crawls. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-site-search/DOCUMENTATION.md) for the full guide: indexing, ranking, snippets, crawling rules, profiles, commands, and the HTTP route.

## Limitations

- The index is in-memory per process. A restart loses it unless you saved it, and two processes do not share an index.
- Search is exact-token only: no stemming, no prefix matches, no typo tolerance, and no accent folding.
- There is no Meilisearch driver and no database driver. The store is the in-memory index plus JSON files.
- Only English stopwords are skipped, and JavaScript-rendered pages are not crawled. The crawler fetches server-rendered HTML only.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-site-search/LICENSE).
