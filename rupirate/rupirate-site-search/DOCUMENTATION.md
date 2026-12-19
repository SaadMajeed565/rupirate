# rupirate-site-search

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Indexing Documents](#indexing-documents)
  - [Indexing records](#indexing-records)
  - [Custom properties and sections](#custom-properties-and-sections)
- [Searching](#searching)
  - [Ranking](#ranking)
  - [Snippets](#snippets)
  - [Pagination](#pagination)
  - [Filtering by kind](#filtering-by-kind)
- [Crawling a Site](#crawling-a-site)
  - [Profiles](#profiles)
  - [What gets crawled](#what-gets-crawled)
  - [What gets indexed](#what-gets-indexed)
  - [Re-crawling](#re-crawling)
- [Saving and Loading](#saving-and-loading)
- [Commands](#commands)
- [HTTP Search Route](#http-search-route)
- [Site Search or Model Search](#site-search-or-model-search)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [SiteSearch methods](#sitesearch-methods)
  - [CrawlConfig options](#crawlconfig-options)
  - [Commands](#commands-1)
- [Troubleshooting](#troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Site Search adds search to a site. You either index documents yourself, or you crawl a site and let the package index its pages. Results are ranked, with snippets and links into the matching section of a page.

The core pieces are:

- **`Document` and `SiteSearch`** (`src/search.rs`) are the index and what goes in it. `SiteSearch` is the service you resolve from the container.
- **`CrawlConfig` and `SearchProfile`** (`src/crawl.rs`) describe a crawl and name one so it can run again later.
- The **HTML extractor** (`src/html.rs`) reduces a fetched page to searchable text, headings, and anchors.
- The **commands** (`src/commands.rs`) crawl, save, load, and report on the index from the console.
- **`SiteSearchConfig`** (`src/config.rs`) is the environment section the provider reads.

This guide uses one example throughout: a blog at `https://example.com/blog`, crawled through a profile named `blog`, with two posts indexed by hand where that is clearer. Swap in your own site. The flow stays the same.

**Note:** For searching your own models, use the framework's built-in model search (`laravel::search`). It syncs with model writes and ranks with database or Meilisearch/Typesense engines. This package covers what model search does not: crawling rendered pages and searching content with no model behind it. See [Site Search or Model Search](#site-search-or-model-search).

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

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::site_search::SiteSearchServiceProvider);
});
```

The provider registers the `SiteSearch` service as a singleton, the `site-search:*` commands, and a `GET /search` route. No migration is needed. The index lives in memory, and there is no config file to publish: every setting comes from an environment variable and has a default. See [Configuration](#configuration).

## Getting Started

Index the blog's two posts by hand, then search them:

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn getting_started() -> Vec<String> {
    let search = SiteSearch::new();
    search.index(
        Document::new("post-1", "Hello World", "Rust notes for the blog.", "/posts/1")
            .kind("post"),
    );
    search.index(
        Document::new("post-2", "Goodbye World", "Another body.", "/posts/2").kind("post"),
    );

    search
        .search("rust")
        .iter()
        .map(|hit| format!("{} ({}) - {}", hit.document.title, hit.score, hit.url_with_anchor()))
        .collect()
}
```

This returns one line, for `post-1`, because only its body mentions Rust. Each hit carries the document, a score, a plain snippet, and a highlighted snippet. In an application you resolve the shared `SiteSearch` service from the container instead of building one, so the `GET /search` route and the commands see the same index. The next sections cover indexing and searching in detail, then crawling, which fills the same index from the live site.

## Indexing Documents

You index documents with `SiteSearch` in `src/search.rs`. A document has an id, a title, body text, a URL, and a kind:

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn index_posts() -> usize {
    let search = SiteSearch::new();
    search.index_items([
        Document::new("post-1", "Hello World", "The body.", "/posts/1").kind("post"),
        Document::new("post-2", "Goodbye World", "Another body.", "/posts/2").kind("post"),
    ]);
    search.len()
}
```

Indexing a document with an id you already used replaces the old version. You remove one document with `search.remove("post-1")`, which returns `true` when the document existed, and you clear the whole index with `search.clear()`. `search.get(id)` returns the stored document, and `search.is_empty()` reports whether anything is indexed.

### Indexing records

Implement `Indexable` for a record that is not a framework model, and index a collection of them at once. The trait has one method, `search_document`, which returns the `Document` for that record:

```rust
use rupirate::site_search::{Document, Indexable, SiteSearch};

pub struct ReleaseNote {
    pub version: String,
    pub summary: String,
}

impl Indexable for ReleaseNote {
    fn search_document(&self) -> Document {
        Document::new(
            format!("release-{}", self.version),
            format!("Release {}", self.version),
            self.summary.clone(),
            format!("/releases/{}", self.version),
        )
        .kind("release")
    }
}

pub fn index_releases(notes: Vec<ReleaseNote>) -> usize {
    let search = SiteSearch::new();
    search.index_indexable(notes);
    search.len()
}
```

For models, use the framework's model search instead. It keeps its index in step with model writes, which a hand-indexed copy here never will.

### Custom properties and sections

You attach custom properties to a document with `Document::extra`. They are stored as JSON and returned with the document, but they are never indexed. A `description` is indexed at content weight, and `date_modified` records when the content last changed:

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn index_with_extras() -> SiteSearch {
    let search = SiteSearch::new();
    search.index(
        Document::new("post-1", "Hello World", "The body.", "/posts/1")
            .kind("post")
            .description("A short post about hello.")
            .extra("author", "Ada")
            .extra("words", 42)
            .date_modified("2026-12-01"),
    );
    search
}
```

You add heading entries with `SectionEntry`, from `src/search.rs`. An entry has an anchor, a heading level, heading text, and the text under the heading:

```rust
use rupirate::site_search::{Document, SectionEntry, SiteSearch};

pub fn section_link() -> String {
    let search = SiteSearch::new();
    search.index(
        Document::new("guide-1", "Guide", "Intro text.", "/guide").entry(
            SectionEntry::new("install", 2, "Installation").text("Run the installer."),
        ),
    );
    let hits = search.search("installer");
    hits[0].url_with_anchor()
}
```

This returns `"/guide#install"`. A hit records the anchor of the first section containing a query term, and `url_with_anchor()` returns the document URL with that `#anchor` fragment. Crawled pages get their entries from the HTML headings automatically.

## Searching

You search with `search.search(query)` in `src/search.rs`. Terms are ANDed: every term must appear in a document for it to match.

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn search_posts() -> Vec<String> {
    let search = SiteSearch::new();
    search.index(
        Document::new("post-1", "Rust on Laravel", "The body.", "/posts/1").kind("post"),
    );
    search
        .search("rust laravel")
        .iter()
        .map(|hit| hit.document.title.clone())
        .collect()
}
```

A query with only stopwords or one-letter terms returns no results. A query is capped at 32 distinct terms, and repeated terms do not change the score. Terms are split on non-alphanumeric characters and lowercased, and English stopwords and terms shorter than `SITE_SEARCH_MIN_TERM_LENGTH` are skipped on both sides.

### Ranking

Title matches score `title_boost` (default 3) per occurrence. Content matches score 1 per occurrence. One term counts at most 10 times per field in one document, so a keyword-stuffed page cannot outrank honest pages.

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn ranked_titles() -> Vec<String> {
    let search = SiteSearch::new();
    search.index(Document::new("post-1", "Rust basics", "The body.", "/posts/1"));
    search.index(Document::new("post-2", "Cooking", "Notes on rust pans.", "/posts/2"));
    search
        .search("rust")
        .iter()
        .map(|hit| hit.document.title.clone())
        .collect()
}
```

`"Rust basics"` ranks first: its title match beats the content match in `"Cooking"`. Ties break by title, so the order is deterministic. Heading text counts at title weight, and description and section text count at content weight.

### Snippets

Each hit carries two snippets. `snippet` is plain text: up to 40 words around the first match. `highlighted_snippet` is the same excerpt as safe HTML, with matches wrapped in `<em>`:

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn snippets() -> (String, String) {
    let search = SiteSearch::new();
    search.index(Document::new(
        "post-1",
        "Hello World",
        "A short post about rust and search.",
        "/posts/1",
    ));
    let hits = search.search("rust");
    (hits[0].snippet.clone(), hits[0].highlighted_snippet.clone())
}
```

The highlighted snippet escapes the page text first, so a page containing `<script>` cannot break out of your markup. You render `highlighted_snippet` unescaped, and you never escape it again.

### Pagination

You page through results with `search_paged(query, page, per_page)`. Pages are 1-based, and `per_page` is clamped to 1-100:

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn second_page() -> (usize, usize, bool) {
    let search = SiteSearch::new();
    for id in 1..=15 {
        search.index(Document::new(
            format!("post-{id}"),
            format!("Rust post {id}"),
            "The body.",
            format!("/posts/{id}"),
        ));
    }
    let page = search.search_paged("rust", 2, 10);
    (page.hits.len(), page.total, page.has_more)
}
```

This returns `(5, 15, false)`: five hits on page two, fifteen matches in total, and no page after it. `search_limited(query, limit)` returns the first `limit` hits without paging info, and plain `search` applies the configured results limit.

### Filtering by kind

You limit a search to one kind with `search_kind`, or one page of one kind with `search_paged_kind`:

```rust
use rupirate::site_search::{Document, SiteSearch};

pub fn posts_only() -> (usize, usize) {
    let search = SiteSearch::new();
    search.index(Document::new("post-1", "Rust basics", "The body.", "/posts/1").kind("post"));
    search.index(Document::new("page-1", "Rust guide", "The body.", "/guide").kind("page"));
    let posts = search.search_kind("rust", "post");
    let page = search.search_paged_kind("rust", Some("post"), 1, 10);
    (posts.len(), page.total)
}
```

Both counts are `1`. The kind is the free-form string you set with `Document::kind`. Crawled pages always have kind `page`.

## Crawling a Site

You crawl a site with `CrawlConfig` and `SiteSearch::crawl` in `src/crawl.rs`. The crawl runs on the `rupirate-crawler` crate, so SSRF protection, `robots.txt`, politeness delays, and redirect checks come from there.

```rust
use rupirate::site_search::{CrawlConfig, CrawlError, SiteSearch};

pub fn crawl_blog(search: &SiteSearch) -> Result<String, CrawlError> {
    let outcome = search.crawl(&CrawlConfig::new("https://example.com/blog")?)?;
    Ok(format!(
        "crawled {}, indexed {}, skipped {}, failed {} ({})",
        outcome.pages_crawled,
        outcome.pages_indexed,
        outcome.pages_skipped,
        outcome.pages_failed,
        outcome.finish_reason,
    ))
}
```

The outcome reports pages crawled, pages indexed, pages skipped, pages failed, and why the crawl stopped. Crawling is blocking work. The `site-search:crawl` command runs it on a blocking thread for you, and code in a request handler should do the same or leave crawling to the command.

### Profiles

A profile names a site and remembers how to crawl it. You create one with `SearchProfile::new(name, url)`, or with the command below. Names are lowercase slugs: `[a-z0-9][a-z0-9_-]*`, at most 64 characters.

```rust
use rupirate::site_search::{CrawlError, SearchProfile, SiteSearch};

pub fn crawl_profile(search: &SiteSearch) -> Result<usize, CrawlError> {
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
    let outcome = search.crawl_profile("blog")?;
    Ok(outcome.pages_indexed)
}
```

Profiles are saved to the profiles file (`storage/app/site-search-profiles.json` by default), so `site-search:crawl blog` works in a later process. You list them with `search.profiles()`, read one with `search.profile("blog")`, and remove one with `search.remove_profile("blog")`. Removing a profile does not remove its pages from the index. The `profiles_api()` handle groups the same operations: `register`, `remove`, `get`, `all`, and `crawl`.

### What gets crawled

A URL is crawled only when it belongs to the site. It must use the same scheme, host, and port as the start URL, and its path must sit under the start URL's path. `/blog` covers `/blog` and `/blog/hello-world`, but not `/blog-other`. A start URL of `/` covers the whole site.

`do_not_crawl` globs stop URLs from being fetched at all. Globs match the URL path without the query, `*` crosses `/`, and `?` matches one character. `ignore_urls` globs are different: those pages are fetched and their links are followed, but their content is not indexed. You use `ignore_urls` for pages with no unique content, like a search page or an archive listing.

The crawler honors `robots.txt` by default, waits 100 ms between requests, fetches one page at a time, and stops after 10,000 pages, 10 link depths, or 30 minutes. You change these with `max_pages`, `max_depth`, `time_limit`, `concurrency`, and `delay` on `CrawlConfig`. Private hosts (loopback, RFC-1918, link-local, cloud metadata) are blocked unless you set `allow_private_hosts(true)`, which you only do for a site you own. A start URL must be `http` or `https` with a host, and must not carry credentials.

**Warning:** `allow_private_hosts(true)` lets a crawl reach your internal network. A start URL you do not control, or a page full of links to internal hosts, can then probe services behind your firewall. Only enable it for sites you own.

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
use rupirate::site_search::{CrawlError, SiteSearch};

pub fn recrawl_blog(search: &SiteSearch) -> Result<usize, CrawlError> {
    let outcome = search.crawl_profile("blog")?;
    Ok(outcome.pages_indexed)
}
```

A successful re-crawl removes pages the site no longer serves. The profile records the URLs its last crawl indexed, and the next crawl drops the ones that did not come back.

## Saving and Loading

The index lives in memory, so you save it to a JSON file to survive a restart. `save_to_file` writes documents only, and `load_from_file` replaces the current index with the file's documents:

```rust
use rupirate::site_search::SiteSearch;

pub fn persist(search: &SiteSearch) -> std::io::Result<usize> {
    search.save_to_file("storage/app/site-search-index.json")?;
    search.load_from_file("storage/app/site-search-index.json")?;
    Ok(search.len())
}
```

A file that fails to parse leaves the current index untouched, because parsing happens before the index is cleared. Profiles are saved separately to the profiles file whenever you register or remove one, and `save_profiles` and `load_profiles` write and read that file directly.

## Commands

The commands live in `src/commands.rs`:

```bash
cargo run -- site-search:create-profile blog https://example.com/blog
cargo run -- site-search:crawl blog
cargo run -- site-search:stats
cargo run -- site-search:save
```

| Command | What it does |
|---|---|
| `site-search:stats` | Prints how many documents are indexed. |
| `site-search:clear` | Empties the index. |
| `site-search:save` | Saves the index to the configured file. |
| `site-search:load` | Loads the index from the configured file. |
| `site-search:profiles` | Lists saved profiles with their indexed page counts. |
| `site-search:create-profile <name> <url>` | Saves a crawl profile. |
| `site-search:crawl [profile] [--url <url>] [--allow-private-hosts]` | Crawls a profile, a URL, or every saved profile. |

When you pass both a profile and `--url`, the URL wins. With neither, every saved profile is crawled in name order. With no saved profiles, the command fails and tells you to create one first. A profile created by command takes its page limit and User-Agent from the configuration.

## HTTP Search Route

The provider registers `GET /search?q=...`. It returns a JSON array of hits, best first, in the same shape as `search.search`:

```bash
curl "http://localhost:8000/search?q=rust&limit=5&page=2&kind=post"
```

| Parameter | Default | Notes |
|---|---|---|
| `q` | empty | The query. Capped at 1000 characters. First value wins. |
| `limit` | configured results limit | Clamped to 1-100. |
| `page` | 1 | 1-based. |
| `kind` | none | Only documents of that kind. |

The route returns hits only, not totals. You use `search_paged` from Rust when you need the total count. The route is registered unconditionally, so if your app already has a `/search` route, the two conflict.

## Site Search or Model Search

The framework ships its own search module (`laravel::search`). It is model-bound: you mark model fields searchable, and it keeps a database or engine-backed index in step with model writes, with filters, sorting, and embeddings.

This package is page-bound and document-bound instead. It crawls rendered HTML pages, indexes arbitrary documents that are not models, and serves a public JSON search route. It adds what the framework search does not have: crawling, HTML extraction, snippets, profiles, and the route.

For your own models, use the framework search: it syncs on writes and ranks with real engines, which this in-memory index does not try to match. Reach for this package when the content is pages or documents with no model behind them. The trait here is `Indexable`, a name chosen because `Searchable` is the framework's model-search trait. The old name remains as a deprecated alias.

## Configuration

The config lives in `src/config.rs`. Every value comes from an environment variable, with the default shown. You can also build a service from a config section yourself with `SiteSearch::from_config(&config)`.

| Setting | Env var | Default | What it does |
|---|---|---|---|
| `title_boost` | `SITE_SEARCH_TITLE_BOOST` | `3` | How much more a title match is worth than a content match. |
| `results_limit` | `SITE_SEARCH_RESULTS_LIMIT` | `10` | Maximum results returned by a search. |
| `min_term_length` | `SITE_SEARCH_MIN_TERM_LENGTH` | `2` | Minimum term length to index. Shorter terms are ignored. |
| `index_path` | `SITE_SEARCH_INDEX_PATH` | `storage/app/site-search-index.json` | Default path for saving and loading the index. |
| `profiles_path` | `SITE_SEARCH_PROFILES_PATH` | `storage/app/site-search-profiles.json` | Default path for saved crawl profiles. |
| `max_crawl_pages` | `SITE_SEARCH_MAX_CRAWL_PAGES` | `10000` | Maximum pages one crawl fetches. |
| `crawl_user_agent` | `SITE_SEARCH_CRAWL_USER_AGENT` | `rupirate-site-search` | User-Agent sent by crawls. |

Crawl tuning that is not here (`max_depth`, `time_limit`, `concurrency`, `delay`, `ignore_urls`, `do_not_crawl`, `ignore_selectors`, `strip_title_suffixes`) lives on `CrawlConfig` in code, not in env vars.

## API Reference

### SiteSearch methods

| Method | What it does |
|---|---|
| `index(document)` | Index one document. The same id replaces the old version. |
| `index_items(documents)` | Index many documents at once. |
| `index_indexable(records)` | Index records that implement `Indexable`. |
| `remove(id)` | Remove one document. Returns whether it existed. |
| `clear()` | Empty the index. |
| `len()` / `is_empty()` / `get(id)` | Index size, emptiness, and one stored document. |
| `search(query)` | Ranked hits, up to the configured results limit. |
| `search_limited(query, limit)` | The first `limit` ranked hits. |
| `search_kind(query, kind)` | Ranked hits of one kind. |
| `search_paged(query, page, per_page)` | One page of hits with total and `has_more`. |
| `search_paged_kind(query, kind, page, per_page)` | One page of hits of one kind. |
| `save_to_file(path)` / `load_from_file(path)` | Persist or restore the index as JSON. |
| `crawl(&config)` | Crawl a site and index its pages. Blocking. |
| `register_profile(profile)` / `remove_profile(name)` | Save or delete a crawl profile. |
| `profile(name)` / `profiles()` | One saved profile, or all of them. |
| `crawl_profile(name)` | Crawl a saved profile. Blocking. |
| `load_profiles()` / `save_profiles()` | Read or write the profiles file directly. |

A `SearchResult` carries `document`, `score`, `snippet`, `highlighted_snippet`, and `anchor`, with `url_with_anchor()` for the link. A `SearchPage` carries `hits`, `total`, `page`, `per_page`, and `has_more`. `tokenize(text, min_term_length)` and the `STOPWORDS` list are public for code that needs the same term splitting.

### CrawlConfig options

| Option | Default | What it does |
|---|---|---|
| `ignore_urls(patterns)` | none | Path globs fetched and followed, but not indexed. |
| `do_not_crawl(patterns)` | none | Path globs never fetched. |
| `ignore_selectors(selectors)` | none | Extra elements excluded from indexed text: tag, `.class`, `#id`, or `[attr]`. |
| `strip_title_suffixes(suffixes)` | none | Title suffixes stripped from page titles. |
| `max_pages(n)` | `10000` | Maximum pages fetched per crawl. |
| `max_depth(n)` | `10` | Maximum link depth from the start URL. |
| `time_limit(duration)` | 30 minutes | Maximum crawl time. |
| `concurrency(n)` | `1` | Pages fetched at once. |
| `delay(duration)` | 100 ms | Wait between requests. |
| `user_agent(agent)` | `rupirate-site-search` | User-Agent sent with every request. |
| `allow_private_hosts(bool)` | `false` | Fetch loopback and private-network hosts. Only for a site you own. |
| `respect_robots(bool)` | `true` | Honor `robots.txt`. |

### Commands

See [Commands](#commands) for the command table.

## Troubleshooting

**Search returns nothing.** The index is per process and starts empty. Index documents, run a crawl, or load a saved index in the process that answers searches. A query of only stopwords or one-letter terms also returns nothing by design.

**A crawled page is missing.** Check the skip rules in [What gets indexed](#what-gets-indexed): a `noindex` marker, a non-200 status, or an `ignore_urls` glob. Check the subtree rule too: a start URL of `/blog` never crawls `/about`.

**A crawl refuses a local site.** Private hosts are blocked by default. For a site you own on loopback or a private network, pass `--allow-private-hosts` to the command or set `allow_private_hosts(true)` on the config.

**Profiles disappeared.** A corrupt profiles file loads as no profiles, silently. Delete the file and create the profiles again.

**Two `/search` routes conflict.** The provider registers `GET /search` unconditionally. Rename your own route, or do not register the provider and build the service yourself.

## Limitations

- The index is in-memory per process. A restart loses it unless you saved it, and two processes do not share an index.
- Search is exact-token only: no stemming, no prefix matches, no typo tolerance, and no accent folding. `café` and `cafe` are different terms.
- There is no Meilisearch driver and no database driver. The store is the in-memory index plus JSON files.
- Only English stopwords are skipped.
- JavaScript-rendered pages are not crawled. The crawler fetches server-rendered HTML only.
- Query strings are not normalized: `/page?sort=asc` and `/page?sort=desc` index as two documents.
- The provider registers `GET /search` unconditionally. If your app already has a `/search` route, the two conflict.
- A corrupt profiles file loads as no profiles, silently. Delete the file to start over.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-site-search/LICENSE).
