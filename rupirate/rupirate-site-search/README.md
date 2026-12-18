# rupirate-site-search

Site search for Laravel Rust: crawl a site (or index documents by hand) into an in-memory inverted index and search it, Spatie `spatie/laravel-site-search` style.

You point it at a site, it crawls the pages, and you get ranked results with snippets. You can also index any non-model document yourself. For searching your own models, use the framework's built-in model search (`laravel::search`) instead: it syncs with model writes and has database and Meilisearch/Typesense engines. This crate covers crawled pages and content with no model behind it. It is inspired by Spatie `spatie/laravel-site-search` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Crawl a site with same-origin and path-subtree rules, `robots.txt`, and SSRF protection.
- In-memory inverted index with title boost, stopwords, and ANDed terms.
- Search profiles saved to a file, with `site-search:crawl` and `site-search:create-profile` commands.
- Highlighted snippets with escaped HTML, section deep links, and pagination.
- Custom properties on documents, and heading entries with anchors.
- JSON persistence for the index, plus a `GET /search?q=...` route.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["site_search"] }
```

```bash
# Or with cargo:
cargo add rupirate --features site_search
```

Examples use the facade paths (`rupirate::site_search::`). If you installed the crate directly, use `rupirate_site_search::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-site-search = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-site-search = { path = "../rupirate-site-search" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::site_search::SiteSearchServiceProvider);
})
```

No migration is needed. The index lives in memory; use `site-search:save` and `site-search:load` to persist it across restarts.

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::site_search::{CrawlConfig, Document, SiteSearch};

// Index documents by hand:
let search = SiteSearch::new();
search.index(Document::new("post-1", "Hello World", "The body.", "/posts/1").kind("post"));
let results = search.search("hello");
for hit in results {
    println!("{} ({}) - {}", hit.document.title, hit.score, hit.url_with_anchor());
}

// Or crawl a site (see DOCUMENTATION.md for profiles):
let outcome = search.crawl(&CrawlConfig::new("https://example.com/blog")?)?;
println!("indexed {} page(s)", outcome.pages_indexed);
```

## Configuration

| Setting | Env | Default |
|---|---|---|
| `title_boost` | `SITE_SEARCH_TITLE_BOOST` | `3` |
| `results_limit` | `SITE_SEARCH_RESULTS_LIMIT` | `10` |
| `min_term_length` | `SITE_SEARCH_MIN_TERM_LENGTH` | `2` |
| `index_path` | `SITE_SEARCH_INDEX_PATH` | `storage/app/site-search-index.json` |
| `profiles_path` | `SITE_SEARCH_PROFILES_PATH` | `storage/app/site-search-profiles.json` |
| `max_crawl_pages` | `SITE_SEARCH_MAX_CRAWL_PAGES` | `10000` |
| `crawl_user_agent` | `SITE_SEARCH_CRAWL_USER_AGENT` | `rupirate-site-search` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-site-search/DOCUMENTATION.md) for the full guide: crawling rules, profiles, snippets, pagination, commands, and the HTTP route.

## Limitations

- The index is in-memory per process, so a restart loses it unless you save it first.
- Search is exact-token only: no stemming, no prefix matches, no typo tolerance.
- There is no Meilisearch or database driver; the store is the in-memory index plus JSON files.
- Only English stopwords are skipped, and JavaScript-rendered pages are not crawled.

## License

MIT
