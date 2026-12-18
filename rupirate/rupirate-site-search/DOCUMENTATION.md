# rupirate-site-search

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Indexing documents](#indexing-documents)
- [Searching](#searching)
  - [Ranking](#ranking)
  - [Snippets](#snippets)
  - [Pagination](#pagination)
  - [Filtering by kind](#filtering-by-kind)
- [Crawling a site](#crawling-a-site)
  - [Profiles](#profiles)
  - [What gets crawled](#what-gets-crawled)
  - [What gets indexed](#what-gets-indexed)
  - [Re-crawling](#re-crawling)
- [Custom properties and sections](#custom-properties-and-sections)
- [Saving and loading](#saving-and-loading)
- [Commands](#commands)
- [HTTP search route](#http-search-route)
- [How this differs from the framework search](#how-this-differs-from-the-framework-search)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this package to add search to a site. You either index documents yourself, or you crawl a site and let the package index its pages. The running example in this guide is a blog at `https://example.com/blog`, searched through a profile named `blog`.

The package keeps one in-memory inverted index per process. It has four parts you will touch most: `Document` and `SiteSearch` in `src/search.rs`, `CrawlConfig` and `SearchProfile` in `src/crawl.rs`, the HTML extractor in `src/html.rs`, and the commands in `src/commands.rs`.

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

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::site_search::SiteSearchServiceProvider);
})
```

No migration is needed. The provider also registers a `GET /search` route, described in [HTTP search route](#http-search-route).

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

You resolve the `SiteSearch` service and index something, then search it.

```rust
use rupirate::site_search::{Document, SiteSearch};

let search = SiteSearch::new();
search.index(Document::new("post-1", "Hello World", "The body.", "/posts/1").kind("post"));
let results = search.search("hello");
```

You get a list of hits, best first. Each hit carries the document, a score, and a snippet. The next two sections cover indexing and searching in detail.

## Indexing documents

You index documents with `SiteSearch` in `src/search.rs`. A document has an id, a title, body text, a URL, and a kind.

```rust
use rupirate::site_search::{Document, SiteSearch};

let search = SiteSearch::new();
search.index(Document::new("post-1", "Hello World", "The body.", "/posts/1").kind("post"));
search.index(Document::new("post-2", "Goodbye World", "Another body.", "/posts/2").kind("post"));
```

Indexing a document with an id you already used replaces the old version. You remove one document with `search.remove("post-1")`, which returns `true` when the document existed. You clear the whole index with `search.clear()`.

You can index many documents at once with `search.index_items(...)`. You can also implement `Indexable` for a record that is not a framework model and index with `search.index_indexable(records)`. The trait has one method, `search_document`, which returns the `Document` for that record. For models, use the framework's model search instead (see below).

> [!NOTE]
> `Document` also has `description`, `entries`, `extra`, and `date_modified` fields. They are covered in [Custom properties and sections](#custom-properties-and-sections). Crawled pages fill them from the HTML.

## Searching

You search with `search.search(query)` in `src/search.rs`. Terms are ANDed: every term must appear in a document for it to match.

```rust
let results = search.search("rust laravel");
for hit in results {
    println!("{} ({}) - {}", hit.document.title, hit.score, hit.url_with_anchor());
}
```

A query with only stopwords or one-letter terms returns no results. A query is capped at 32 distinct terms, and repeated terms do not change the score.

### Ranking

Title matches score `title_boost` (default 3) per occurrence. Content matches score 1 per occurrence. One term counts at most 10 times per field in one document, so a keyword-stuffed page cannot outrank honest pages.

```rust
let results = search.search("rust");
// "Rust basics" (title match) ranks above "Cooking" (content match only).
```

Ties break by title, so the order is deterministic. Heading text counts at title weight, and description and section text count at content weight.

### Snippets

Each hit carries two snippets. `snippet` is plain text: up to 40 words around the first match. `highlighted_snippet` is the same excerpt as safe HTML, with matches wrapped in `<em>`.

```rust
let hit = &search.search("rust")[0];
println!("{}", hit.snippet);
println!("{}", hit.highlighted_snippet); // render this unescaped
```

The highlighted snippet escapes the page text first, so a page containing `<script>` cannot break out of your markup. You render `highlighted_snippet` unescaped, and you never escape it again.

### Pagination

You page through results with `search_paged(query, page, per_page)`. Pages are 1-based, and `per_page` is clamped to 1-100.

```rust
let page = search.search_paged("rust", 2, 10);
println!("{} of {} results", page.hits.len(), page.total);
```

The result tells you the total match count, the page you asked for, and whether another page follows (`has_more`). `search_limited(query, limit)` returns the first `limit` hits without paging info.

### Filtering by kind

You limit a search to one kind with `search_kind`, or one page of one kind with `search_paged_kind`.

```rust
let posts = search.search_kind("rust", "post");
let page = search.search_paged_kind("rust", Some("post"), 1, 10);
```

The kind is the free-form string you set with `Document::kind`. Crawled pages always have kind `page`.

## Crawling a site

You crawl a site with `CrawlConfig` and `SiteSearch::crawl` in `src/crawl.rs`. The crawl runs on the `rupirate-crawler` crate, so SSRF protection, `robots.txt`, politeness delays, and redirect checks come from there.

```rust
use rupirate::site_search::{CrawlConfig, SiteSearch};

let search = SiteSearch::new();
let outcome = search.crawl(&CrawlConfig::new("https://example.com/blog")?)?;
println!("indexed {} page(s)", outcome.pages_indexed);
```

The outcome reports pages crawled, pages indexed, pages skipped, pages failed, and why the crawl stopped. Crawling is blocking work. The `site-search:crawl` command runs it on a blocking thread for you.

### Profiles

A profile names a site and remembers how to crawl it. You create one with `SearchProfile::new(name, url)`, or with the command below. Names are lowercase slugs: `[a-z0-9][a-z0-9_-]*`, at most 64 characters.

```rust
use rupirate::site_search::SearchProfile;

let profile = SearchProfile::new("blog", "https://example.com/blog")?;
search.register_profile(profile)?;
let outcome = search.crawl_profile("blog")?;
```

Profiles are saved to the profiles file (`storage/app/site-search-profiles.json` by default), so `site-search:crawl blog` works in a later process. You list them with `search.profiles()` and remove one with `search.remove_profile("blog")`. Removing a profile does not remove its pages from the index.

You tune a profile through its `crawl` field, which is a `CrawlConfig`:

```rust
let mut profile = SearchProfile::new("blog", "https://example.com/blog")?;
profile.crawl = profile
    .crawl
    .ignore_urls(["/search", "/archive*"])
    .do_not_crawl(["/admin*", "/login"])
    .ignore_selectors([".advertisement"])
    .strip_title_suffixes([" - My blog"])
    .max_pages(500)
    .concurrency(2);
search.register_profile(profile)?;
```

### What gets crawled

A URL is crawled only when it belongs to the site. It must use the same scheme, host, and port as the start URL, and its path must sit under the start URL's path. `/docs` covers `/docs` and `/docs/child`, but not `/docs-other`. A start URL of `/` covers the whole site.

`do_not_crawl` globs stop URLs from being fetched at all. Globs match the URL path without the query, `*` crosses `/`, and `?` matches one character. `ignore_urls` globs are different: those pages are fetched and their links are followed, but their content is not indexed. You use `ignore_urls` for pages with no unique content, like a search page or an archive listing.

The crawler honors `robots.txt` by default, waits 100 ms between requests, fetches one page at a time, and stops after 10,000 pages, 10 link depths, or 30 minutes. You change these with `max_pages`, `max_depth`, `time_limit`, `concurrency`, and `delay` on `CrawlConfig`. Private hosts (loopback, RFC-1918, link-local, cloud metadata) are blocked unless you set `allow_private_hosts(true)`, which you only do for a site you own.

> [!WARNING]
> `allow_private_hosts(true)` lets a crawl reach your internal network. A start URL you do not control, or a page full of links to internal hosts, can then probe services behind your firewall. Only enable it for sites you own.

### What gets indexed

Each fetched page is reduced to searchable text by the extractor in `src/html.rs`. The page title comes from `<title>`, the description from `<meta name="description">`, and each heading becomes an entry with an anchor: the heading `id`, or a slug of the heading text. The first `<h1>` is also the page `h1`.

The extractor skips `script`, `style`, `nav`, `footer`, and `template` subtrees, plus any element with a `data-no-index` attribute, plus your `ignore_selectors`. HTML entities are decoded, so `&amp;` indexes as `&`.

A page is not indexed when any of these hold:

| Rule | Source |
|---|---|
| Status is not 200 | HTTP response |
| Content-Type is not HTML | HTTP response |
| `X-Robots-Tag` contains `noindex` | HTTP response header |
| `<meta name="robots">` contains `noindex` | page HTML |
| `<meta name="site-search-do-not-index">` is present | page HTML |
| URL matches an `ignore_urls` glob | `CrawlConfig` |

The `site-search-do-not-index` marker suppresses indexing even when its value is empty or `false`. Skipped pages still count in the outcome as `pages_skipped`.

Crawled documents use the page URL as their id, kind `page`, and a `profile` custom property with the profile name when crawled through a profile. The `Last-Modified` header, when present, becomes `date_modified`.

### Re-crawling

A crawl is staged: pages are collected first and committed only when the crawl finishes without error. A failed crawl leaves the old index untouched.

```rust
let outcome = search.crawl_profile("blog")?;
```

A successful re-crawl removes pages the site no longer serves. The profile records the URLs its last crawl indexed, and the next crawl drops the ones that did not come back.

## Custom properties and sections

You attach custom properties to a document with `Document::extra`. They are stored as JSON and returned with the document, but they are never indexed.

```rust
let doc = Document::new("post-1", "Hello World", "The body.", "/posts/1")
    .kind("post")
    .description("A short post about hello.")
    .extra("author", "Ada")
    .extra("words", 42);
search.index(doc);
```

You add heading entries with `SectionEntry`, from `src/search.rs`. An entry has an anchor, a heading level, heading text, and the text under the heading.

```rust
use rupirate::site_search::{Document, SectionEntry};

let doc = Document::new("guide-1", "Guide", "Intro text.", "/guide")
    .entry(SectionEntry::new("install", 2, "Installation").text("Run the installer."));
search.index(doc);
let hit = &search.search("installer")[0];
assert_eq!(hit.url_with_anchor(), "/guide#install");
```

A hit records the anchor of the first section containing a query term, and `url_with_anchor()` returns the document URL with that `#anchor` fragment. Crawled pages get their entries from the HTML headings automatically.

## Saving and loading

The index lives in memory, so you save it to a JSON file to survive a restart. `save_to_file` writes documents only, and `load_from_file` replaces the current index with the file's documents.

```rust
search.save_to_file("storage/app/site-search-index.json")?;
search.load_from_file("storage/app/site-search-index.json")?;
```

A file that fails to parse leaves the current index untouched, because parsing happens before the index is cleared. Profiles are saved separately to the profiles file whenever you register or remove one.

## Commands

| Command | What it does |
|---|---|
| `site-search:stats` | Prints how many documents are indexed. |
| `site-search:clear` | Empties the index. |
| `site-search:save` | Saves the index to the configured file. |
| `site-search:load` | Loads the index from the configured file. |
| `site-search:profiles` | Lists saved profiles with their indexed page counts. |
| `site-search:create-profile <name> <url>` | Saves a crawl profile. |
| `site-search:crawl [profile] [--url <url>] [--allow-private-hosts]` | Crawls a profile, a URL, or every saved profile. |

```console
$ laravel site-search:create-profile blog https://example.com/blog
$ laravel site-search:crawl blog
$ laravel site-search:stats
```

When you pass both a profile and `--url`, the URL wins. With neither, every saved profile is crawled in name order. With no saved profiles, the command fails and tells you to create one first.

## HTTP search route

The provider registers `GET /search?q=...`. It returns a JSON array of hits, best first, in the same shape as `search.search`.

```console
$ curl "http://localhost:8000/search?q=rust&limit=5&page=2&kind=post"
```

| Parameter | Default | Notes |
|---|---|---|
| `q` | empty | The query. Capped at 1000 characters. First value wins. |
| `limit` | configured results limit | Clamped to 1-100. |
| `page` | 1 | 1-based. |
| `kind` | none | Only documents of that kind. |

The route returns hits only, not totals. You use `search_paged` from Rust when you need the total count.

## How this differs from the framework search

The framework ships its own search module (`laravel::search`). It is model-bound: you mark model fields searchable, and it keeps a database or engine-backed index in step with model writes, with filters, sorting, and embeddings.

This package is page-bound and document-bound instead. It crawls rendered HTML pages, indexes arbitrary documents that are not models, and serves a public JSON search route. It adds what the framework search does not have: crawling, HTML extraction, snippets, profiles, and the route.

For your own models, use the framework search: it syncs on writes and ranks with real engines, which this in-memory index does not try to match. Reach for this crate when the content is pages or documents with no model behind them. (The trait here is `Indexable`, renamed from `Searchable` precisely because that name is the framework's; the old name remains as a deprecated alias.)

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

You set these through the environment or your app config. Crawl tuning that is not here (`max_depth`, `time_limit`, `concurrency`, `delay`, `ignore_urls`, `do_not_crawl`, `ignore_selectors`, `strip_title_suffixes`) lives on `CrawlConfig` in code, not in env vars.

## Limitations

- The index is in-memory per process. A restart loses it unless you saved it, and two processes do not share an index.
- Search is exact-token only: no stemming, no prefix matches, no typo tolerance, and no accent folding. `café` and `cafe` are different terms.
- There is no Meilisearch driver and no database driver. The store is the in-memory index plus JSON files. If you need synonyms or a persistent full-text index, that is future work.
- Only English stopwords are skipped.
- JavaScript-rendered pages are not crawled: the crawler fetches server-rendered HTML only.
- Query strings are not normalized: `/page?sort=asc` and `/page?sort=desc` index as two documents.
- The provider registers `GET /search` unconditionally. If your app already has a `/search` route, the two conflict.
- A corrupt profiles file loads as no profiles, silently. Delete the file to start over.

## License

MIT
