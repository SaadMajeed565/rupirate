# rupirate-crawler

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Crawling a Site](#crawling-a-site)
  - [The observer](#the-observer)
  - [The report](#the-report)
  - [Collecting URLs](#collecting-urls)
- [Testing Without HTTP](#testing-without-http)
- [Limiting the Crawl](#limiting-the-crawl)
  - [Page limits](#page-limits)
  - [Time limits](#time-limits)
  - [The finish reason](#the-finish-reason)
- [Filtering URLs](#filtering-urls)
  - [Profiles](#profiles)
  - [Always and never patterns](#always-and-never-patterns)
- [Respecting Robots](#respecting-robots)
  - [Robots rules](#robots-rules)
  - [Crawl-delay](#crawl-delay)
  - [Nofollow in pages](#nofollow-in-pages)
- [Pacing Requests](#pacing-requests)
  - [Fixed delay](#fixed-delay)
  - [Adaptive throttling](#adaptive-throttling)
- [Crawling Concurrently](#crawling-concurrently)
- [Parsing Links](#parsing-links)
  - [The default parser](#the-default-parser)
  - [Resource types](#resource-types)
  - [Sitemaps](#sitemaps)
  - [The simple helper](#the-simple-helper)
- [Rendering JavaScript](#rendering-javascript)
- [Resuming a Crawl](#resuming-a-crawl)
  - [Custom queues](#custom-queues)
  - [Snapshots](#snapshots)
- [Observing Progress](#observing-progress)
  - [Observer methods](#observer-methods)
  - [Callbacks](#callbacks)
- [Configuring Requests](#configuring-requests)
  - [Headers and authentication](#headers-and-authentication)
  - [Proxy](#proxy)
- [Handling Responses](#handling-responses)
  - [MIME types](#mime-types)
  - [Body size and redirects](#body-size-and-redirects)
- [Stopping a Crawl](#stopping-a-crawl)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Crawler](#crawler)
  - [Traits](#traits)
  - [Types](#types)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-crawler` crawls a website from one start URL. You give the crawler a start URL and an observer, and it fetches pages breadth-first, extracts links, and calls your observer for every response. You use it to collect every page on a site, check a site for broken links, or feed pages into your own processing.

The core pieces are:

- `Crawler` in `src/crawler.rs`: the builder and the crawl engine.
- `Observer` in `src/observer.rs`: the trait you implement to receive pages, errors, and progress.
- `Page` in `src/types.rs`: one fetched page, with its URL, status, body, headers, and links.
- `CrawlProfile` in `src/profile.rs`: the trait that decides which discovered URLs get crawled.
- `CrawlQueue` in `src/queue.rs`: the pending URLs, with `ArrayCrawlQueue` as the built-in queue.
- `UrlParser` in `src/parser.rs`: the trait that extracts URLs from a page body.
- `Throttle` in `src/throttle.rs`: the trait that paces requests.
- `RobotsRules` in `src/robots.rs`: the `robots.txt` parser.

One crawl runs this loop until the queue drains or a limit stops it:

```mermaid
flowchart LR
    Q[Queue] --> F[Fetch page]
    F --> O[Observer on_page]
    F --> P[Parse links]
    P --> R{Profile and robots allow?}
    R -->|yes| Q
    R -->|no| S[Skip]
```

This guide uses one example throughout: a docs site at `https://example.com/docs`. You collect every page under it with a `DocsCollector` observer that records each URL and status. Swap in your own site. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["crawler"] }
```

```bash
# Or with cargo:
cargo add rupirate --features crawler
```

Or install the crate directly:

```toml
[dependencies]
rupirate-crawler = "0.3.0"
```

Examples in this guide use the facade paths (`rupirate::crawler::...`). If you installed the crate directly, use `rupirate_crawler::...` instead. Everything else is identical.

The crate is a plain Rust library. It has no service provider, no migrations, and no config file, so there is nothing to register.

## Getting Started

You create a crawler, implement `Observer`, and call `crawl`. Here is the docs example end to end:

```rust
use rupirate::crawler::{Crawler, CrawlerError, Observer, Page};

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

fn crawl_docs() -> Result<(), CrawlerError> {
    let mut docs = DocsCollector { pages: vec![] };
    let report = Crawler::new().crawl("https://example.com/docs", &mut docs)?;

    println!("crawled {} pages, {} failed", report.pages_crawled, report.pages_failed);
    for (url, status) in &docs.pages {
        println!("{status} {url}");
    }
    Ok(())
}
```

The crawl fetches the start page, extracts its links, and follows them breadth-first. It stops at depth 3 and 100 pages by default, and it only follows links on the same host.

**Warning:** The crawler blocks non-public hosts by default. It refuses loopback, private, link-local, and cloud metadata addresses before any connection is attempted, and it filters DNS answers again at connect time so a record that changes between the check and the connect cannot smuggle a private address in. You opt in with `allow_private_hosts(true)`, and you only do that for trusted local servers.

## Crawling a Site

You call `crawl` with a start URL and an observer, and it returns a `CrawlReport`. The builder methods chain, so limits and options sit on the same expression:

```rust
use rupirate::crawler::{Crawler, CrawlerError, Observer, Page};

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

fn crawl_docs_shallow() -> Result<usize, CrawlerError> {
    let mut docs = DocsCollector { pages: vec![] };
    let report = Crawler::new()
        .max_depth(2)
        .crawl("https://example.com/docs", &mut docs)?;
    Ok(report.pages_crawled)
}
```

The start URL may omit its scheme. The crawler adds `https` by default, so `example.com/docs` becomes `https://example.com/docs`. You change the scheme with `default_scheme("http")`. Only `http` and `https` are accepted.

### The observer

You implement `on_page` and you get every fetched page, whatever its status code. A 404 page still reaches `on_page` with `status` set to 404, which is how you build a broken-link check. A request that fails outright (a refused connection, a timeout) reaches `on_error` instead, and the crawl continues with the next URL:

```rust
use rupirate::crawler::{CrawlerError, Observer, Page};

struct DocsCollector {
    pages: Vec<(String, u16)>,
    failures: Vec<String>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }

    fn on_error(&mut self, url: &str, error: &CrawlerError) {
        self.failures.push(format!("{url} failed: {error}"));
    }
}
```

The observer must be `Send`, because concurrent crawls share it behind a lock. Observer calls never overlap.

A `Page` carries the final `url` after redirects, the `status`, the raw `body`, the link URLs found on it in `links`, the response `headers`, its `depth` from the start URL, and where it was found (`found_on_url`, `link_text`, `resource_type`, `response_time`). `page.is_success()` and `page.is_redirect()` test the status, and `page.header(name)` and `page.content_type()` read headers.

### The report

`CrawlReport` in `src/types.rs` summarizes one `crawl` call:

| Field | Meaning |
|---|---|
| `pages_crawled` | Pages fetched, including error pages that still got a response. |
| `pages_failed` | Requests that failed outright. |
| `urls_seen` | Unique URLs discovered: visited, queued, or skipped. |
| `finish_reason` | Why the crawl stopped. See [The finish reason](#the-finish-reason). |

The report counts one crawl call. A second call on the same crawler returns a fresh report for that call.

### Collecting URLs

`found_urls` is the shortcut for the common case: crawl a site and get every crawled URL back, with no observer to write:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn collect_docs() -> Result<(), CrawlerError> {
    let urls = Crawler::new()
        .max_depth(3)
        .found_urls("https://example.com/docs")?;

    for found in &urls {
        println!("depth {}: {}", found.depth, found.url);
    }
    Ok(())
}
```

Each `FoundUrl` carries the URL, the page it was found on (`found_on_url`), the link text (`link_text`), the resource type, and the depth. The start URL itself is the first entry, at depth 0.

## Testing Without HTTP

Fake mode replaces HTTP with a map of URLs to responses. You use it to test your observer and profile logic without a server:

```rust
use std::collections::HashMap;

use rupirate::crawler::{Crawler, CrawlerError, FakeResponse};

fn fake_docs() -> Result<(), CrawlerError> {
    let mut pages = HashMap::new();
    pages.insert(
        "https://example.com/docs".into(),
        FakeResponse::html("<a href=\"/docs/guide\">Guide</a>"),
    );
    pages.insert(
        "https://example.com/docs/guide".into(),
        FakeResponse::html("<p>Guide</p>"),
    );

    let urls = Crawler::new()
        .fake(pages)
        .found_urls("https://example.com/docs")?;

    assert_eq!(urls.len(), 2);
    assert_eq!(urls[1].url, "https://example.com/docs/guide");
    Ok(())
}
```

A URL with no fake response fails with `CrawlerError::FakeUrlMissing` and is reported through `on_error`. Fake mode makes no requests, applies no delay, and skips the SSRF and `robots.txt` checks. `FakeResponse::html` builds a 200 HTML response, `FakeResponse::new(status, body)` builds any other status, and `with_content_type` sets the content type.

## Limiting the Crawl

You combine limits freely, and the report tells you which one stopped the crawl.

### Page limits

You limit depth and page count with `max_depth` and `max_pages`. Depth 0 crawls only the start page. The page count counts fetched pages plus failed requests, across all `crawl` calls on the same crawler:

```rust
use rupirate::crawler::{Crawler, CrawlerError, FinishReason};

fn limited_docs() -> Result<(), CrawlerError> {
    let urls = Crawler::new()
        .max_depth(2)
        .max_pages(50)
        .found_urls("https://example.com/docs")?;

    println!("collected {} urls", urls.len());
    let _ = FinishReason::CrawlLimitReached; // the reason when a limit cuts the crawl
    Ok(())
}
```

`limit_per_execution` caps one `crawl` call instead of the total. You use it with a custom queue to resume later: the first call stops at the limit, and the next call continues. See [Resuming a Crawl](#resuming-a-crawl).

### Time limits

You limit execution time with `time_limit` and `time_limit_per_execution`. The total limit spans all `crawl` calls on the same crawler, starting from the first call. The per-execution limit spans one call:

```rust
use std::time::Duration;

use rupirate::crawler::{Crawler, CrawlerError};

fn timed_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .time_limit(Duration::from_secs(60))
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

Time limits are checked between requests, not mid-request. A slow final request can overrun the limit, and the report still says `TimeLimitReached` in that case.

### The finish reason

`FinishReason` in `src/types.rs` has four values:

| Reason | Meaning |
|---|---|
| `Completed` | The queue drained: every discovered URL was processed. |
| `CrawlLimitReached` | A page limit (`max_pages` or `limit_per_execution`) was hit. |
| `TimeLimitReached` | A time limit (`time_limit` or `time_limit_per_execution`) was hit. |
| `Interrupted` | The `should_stop` callback asked to stop. |

A crawl whose queue drains exactly at the page limit still finishes `Completed`: the limit cut nothing off. Under concurrency the page limit is approximate, since up to `concurrency - 1` extra pages can be in flight when the limit is hit.

## Filtering URLs

The crawler checks each discovered URL in this order: a `never_crawl` pattern skips it, an `always_crawl` pattern keeps it, then the profile decides. The filtering pieces live in `src/profile.rs`.

### Profiles

A profile implements `CrawlProfile` with one method, `should_crawl(url, base_url)`. The `base_url` argument is the start URL, so your profile can compare hosts without storing the base itself:

```rust
use rupirate::crawler::{CrawlProfile, Crawler, CrawlerError};

struct DocsOnly;

impl CrawlProfile for DocsOnly {
    fn should_crawl(&self, url: &str, _base_url: &str) -> bool {
        url.contains("/docs/")
    }
}

fn docs_only() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .crawl_profile(DocsOnly)
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

The crate ships two profiles: `CrawlAllUrls`, which crawls everything, and `CrawlInternalUrls`, which crawls only the start host. The default is same-host only.

You shape the built-in internal profile with builder methods instead of installing a custom one:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn wider_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .internal_only()
        .include_subdomains()
        .match_www()
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

`include_subdomains` also crawls `blog.example.com` from `example.com`, and `match_www` treats `example.com` and `www.example.com` as the same host in both directions. `same_host_only(false)` switches the default profile to `CrawlAllUrls`. A custom profile installed with `crawl_profile` takes precedence over these settings.

### Always and never patterns

You override the profile for specific URL patterns with `always_crawl` and `never_crawl`. Patterns use `*` wildcards, and they match against the whole URL string:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn patterned_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .always_crawl(["*/critical-page*"])
        .never_crawl(["*/admin*", "*/internal*"])
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

Critical pages are always crawled and admin or internal paths never are, whatever the profile says. A `never` pattern wins over an `always` pattern. The `wildcard_matches(pattern, value)` helper is exported for your own matching.

## Respecting Robots

The robots handling lives in `src/robots.rs`. The crawler respects `robots.txt` by default, and you opt out with `respect_robots(false)`:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn ignoring_robots() -> Result<usize, CrawlerError> {
    // Only on sites you are allowed to crawl this way.
    let urls = Crawler::new()
        .respect_robots(false)
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

### Robots rules

The crawler fetches `/robots.txt` once per host and caches it for the crawl. It applies the group that matches your user agent, preferring a specific agent group over the `*` group. Inside a group the longest matching rule wins, and `Allow` beats `Disallow` on a tie:

```txt
User-agent: *
Disallow: /private/
Allow: /private/public/
```

This blocks `/private/` except for `/private/public/`. A missing or unreachable `robots.txt` means everything is allowed. The fetch itself is capped at 1 MiB, and it goes through the same SSRF check and redirect policy as page fetches.

**Note:** An agent group matches when its token is a prefix of your user agent, so a group for `rupirate-crawler` applies to the default `rupirate-crawler/<version>` user agent. You can also parse rules yourself with `RobotsRules::parse`, then ask `is_allowed(user_agent, path)` and `crawl_delay(user_agent)`.

### Crawl-delay

A `Crawl-delay` in `robots.txt` raises the delay for that host. The crawler uses the larger of your configured delay and the `Crawl-delay` value:

```txt
User-agent: *
Crawl-delay: 2
```

This makes the crawler wait at least two seconds between requests to that host. A throttle installed with `throttle` takes precedence over both the fixed delay and `Crawl-delay`.

### Nofollow in pages

The crawler also honours `nofollow` inside pages. A page with `<meta name="robots" content="nofollow">` or an `X-Robots-Tag` header containing `nofollow` or `none` is still delivered to your observer, but its links are not followed. Individual links with `rel="nofollow"` are dropped by the default parser. See [The default parser](#the-default-parser).

## Pacing Requests

You pace requests so you do not hammer the site you crawl. The pacing pieces live in `src/crawler.rs` and `src/throttle.rs`.

### Fixed delay

You set a fixed pause between requests with `delay`. The default is 100 milliseconds:

```rust
use std::time::Duration;

use rupirate::crawler::{Crawler, CrawlerError};

fn polite_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .delay(Duration::from_millis(250))
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

This waits 250 milliseconds after every page. A `robots.txt` `Crawl-delay` larger than your delay wins for that host. There is no delay in fake mode.

### Adaptive throttling

You install a throttle with `throttle`, and it takes precedence over the fixed delay. `AdaptiveThrottle` starts at a minimum delay and moves it towards the measured response time after each request, clamped to a maximum:

```rust
use std::time::Duration;

use rupirate::crawler::{AdaptiveThrottle, Crawler, CrawlerError};

fn adaptive_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .throttle(AdaptiveThrottle::new(
            Duration::from_millis(50),
            Duration::from_secs(5),
        ))
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

This starts at 50 milliseconds and adapts up to 5 seconds when the server is slow. You implement `Throttle` yourself when you need different pacing: `sleep` pauses before the next request, and `record_response_time` receives the last response time in seconds.

## Crawling Concurrently

You raise the worker count with `concurrency`. The default is 1: sequential, deterministic, breadth-first. Values clamp to `1..=64`:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn concurrent_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .concurrency(4)
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

This fetches up to four pages at once. Pages reach your observer in a non-deterministic order at any concurrency above 1, and the page limit becomes approximate. Your observer must be `Send`, and the crawler shares it behind a lock, so observer calls never overlap.

## Parsing Links

The parsers live in `src/parser.rs`. You choose one with `url_parser`, and the default is `LinkUrlParser` with links only.

### The default parser

`LinkUrlParser` reads links out of HTML with regular expressions, not a full HTML parser. It extracts `<a href>` links with their link text, plus `<link rel="next">`, `<link rel="prev">`, and `<link hreflang>` links. It drops `rel="nofollow"` links by default, and it strips fragments from extracted URLs:

```rust
use rupirate::crawler::{LinkUrlParser, UrlParser};

fn parse_docs_page() {
    let parser = LinkUrlParser::new();
    let urls = parser.extract_urls(
        "<a href=\"/docs/guide\">Guide</a><a href=\"/docs/api\" rel=\"nofollow\">API</a>",
        "https://example.com/docs",
    );

    assert_eq!(urls.len(), 1);
    assert_eq!(urls[0].url, "https://example.com/docs/guide");
    assert_eq!(urls[0].link_text.as_deref(), Some("Guide"));
}
```

Only the guide link comes back: the nofollow link is dropped. `reject_nofollow(false)` keeps nofollow links. Link text is capped at 4000 characters. Links that cannot be parsed come back with `malformed_reason` set (`url.is_malformed()`), and the crawl reports them through `on_error` instead of queueing them.

### Resource types

You ask the default parser for more than links with `with_resource_types`. The resource types live in `src/types.rs` as `ResourceType`:

```rust
use rupirate::crawler::{Crawler, CrawlerError, LinkUrlParser, ResourceType};

fn docs_with_assets() -> Result<usize, CrawlerError> {
    let parser = LinkUrlParser::new().with_resource_types(vec![
        ResourceType::Link,
        ResourceType::Image,
        ResourceType::Script,
        ResourceType::Stylesheet,
        ResourceType::OpenGraphImage,
    ]);

    let urls = Crawler::new()
        .url_parser(parser)
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

The parser then also extracts `<img src>` and `<img data-src>` as images, `<script src>` and `<link rel="modulepreload">` as scripts, stylesheets, and `og:image` and `twitter:image` meta tags as Open Graph images. Resources resolve against a `<base href>` when the page has one. Links keep resolving against the page URL. The crawler fetches every extracted resource type, and `Page.links` lists only the link URLs.

### Sitemaps

`SitemapUrlParser` reads `<loc>` entries out of XML sitemaps, both `<urlset>` and `<sitemapindex>` documents:

```rust
use rupirate::crawler::{Crawler, CrawlerError, SitemapUrlParser, UrlParser};

fn parse_sitemap() {
    let parser = SitemapUrlParser::new();
    let urls = parser.extract_urls(
        "<urlset><url><loc>https://example.com/docs/a</loc></url></urlset>",
        "https://example.com/sitemap.xml",
    );
    assert_eq!(urls.len(), 1);
    assert_eq!(urls[0].url, "https://example.com/docs/a");
}

fn crawl_sitemap() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .url_parser(SitemapUrlParser::new())
        .found_urls("https://example.com/sitemap.xml")?;
    Ok(urls.len())
}
```

You use this parser when your crawl starts from a sitemap instead of an HTML page: point the start URL at the sitemap and install the parser.

### The simple helper

The `extract_links` function returns link URL strings only, with no link text and no nofollow handling:

```rust
use rupirate::crawler::extract_links;
use url::Url;

fn simple_links() {
    let base = Url::parse("https://example.com/docs/page.html").unwrap();
    let links = extract_links(
        "<a href=\"/docs/a\">A</a><a href=\"mailto:x@y.z\">M</a>",
        &base,
    );
    assert_eq!(links, vec!["https://example.com/docs/a".to_string()]);
}
```

The `mailto:` link is skipped. You use this helper when you only need URL strings and you already have a page body. It needs the `url` crate in your own dependencies for the `Url` type.

## Rendering JavaScript

The renderer trait lives in `src/renderer.rs`. The crawler does not bundle a browser. You implement `JavaScriptRenderer` on top of a headless browser and pass it to `execute_javascript`:

```rust
use rupirate::crawler::{
    Crawler, CrawlerError, JavaScriptRenderer, Observer, Page, RenderedPage,
};

struct MyRenderer;

impl JavaScriptRenderer for MyRenderer {
    fn render(&self, url: &str) -> Result<RenderedPage, CrawlerError> {
        // Render the URL in your headless browser and return the
        // final status and HTML. This stand-in returns an empty page.
        let _ = url;
        Ok(RenderedPage { status: 200, body: String::new() })
    }
}

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

fn rendered_docs() -> Result<usize, CrawlerError> {
    let mut docs = DocsCollector { pages: vec![] };
    let report = Crawler::new()
        .execute_javascript(MyRenderer)
        .crawl("https://example.com/docs", &mut docs)?;
    Ok(report.pages_crawled)
}
```

The renderer replaces the HTTP fetch for every page: the crawler calls `render` with the URL and extracts links from the returned HTML. The SSRF host check and the `robots.txt` check still run before the renderer is called. The renderer itself must apply its own fetch policy, since it performs the network request.

## Resuming a Crawl

The queue pieces live in `src/queue.rs`. You resume a crawl by keeping the queue between `crawl` calls and limiting each call with `limit_per_execution`.

### Custom queues

You install a queue with `crawl_queue`. The queue owns deduplication: a URL that is already pending or already processed is never queued again:

```rust
use rupirate::crawler::{
    ArrayCrawlQueue, Crawler, CrawlerError, Observer, Page,
};

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

fn resumed_docs() -> Result<(), CrawlerError> {
    let crawler = Crawler::new()
        .crawl_queue(ArrayCrawlQueue::new())
        .limit_per_execution(10);
    let mut docs = DocsCollector { pages: vec![] };

    let first = crawler.crawl("https://example.com/docs", &mut docs)?;
    let second = crawler.crawl("https://example.com/docs", &mut docs)?;
    println!("{} then {} pages", first.pages_crawled, second.pages_crawled);
    Ok(())
}
```

This crawls ten pages per call, and the second call resumes where the first stopped. The start URL is not re-crawled: the queue already knows it. You implement `CrawlQueue` yourself to persist the queue in a database, Redis, or a file. `ArrayCrawlQueue::from_items` builds one from saved `CrawlUrl` entries.

### Snapshots

You persist a queue with `queue_snapshot` and `queue_processed_urls`, and you restore it with `restore_queue`:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn snapshot_and_restore(crawler: &Crawler) -> Result<usize, CrawlerError> {
    // Save both lists wherever you keep state, then load them back.
    let pending = crawler.queue_snapshot();
    let processed = crawler.queue_processed_urls();

    let resumed = Crawler::new().restore_queue(pending, processed);
    let urls = resumed.found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

You need both lists: the pending URLs alone are not enough, because the restored queue would otherwise re-crawl the processed ones. A crawler built from a restored queue keeps that queue between calls.

## Observing Progress

### Observer methods

The `Observer` trait has four methods. Only `on_page` is required. The rest have default no-op implementations:

| Method | When it runs |
|---|---|
| `on_page(page)` | Every fetched page, any status code. |
| `on_error(url, error)` | Every failed request, and every malformed link. |
| `on_will_crawl(url, link_text, resource_type)` | Right before a URL is requested. |
| `on_finished(reason, progress)` | Once, when the crawl finishes. |

`on_will_crawl` receives `None` for the link text and resource type on the start URL. `on_error` receives the malformed link text for malformed URLs, with the page it was found on in the error. `CrawlProgress` carries `urls_found`, `urls_processed`, `urls_crawled`, and `urls_failed` as live counts.

### Callbacks

You can also register closures on the builder instead of implementing the trait. The callbacks are `on_will_crawl`, `on_crawled`, `on_failed`, and `on_finished`:

```rust
use rupirate::crawler::{Crawler, CrawlerError, Observer, Page};

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

fn logged_docs() -> Result<usize, CrawlerError> {
    let mut docs = DocsCollector { pages: vec![] };
    let report = Crawler::new()
        .on_crawled(|url, response, progress| {
            println!(
                "[{}/{}] {url}: {}",
                progress.urls_processed, progress.urls_found, response.status
            );
        })
        .on_finished(|reason, progress| {
            println!("finished {reason:?} after {} pages", progress.urls_crawled);
        })
        .crawl("https://example.com/docs", &mut docs)?;
    Ok(report.pages_crawled)
}
```

Callbacks run alongside the observer, and they must be `Send` and `Sync` because concurrent crawls call them from worker threads.

## Configuring Requests

You set request options on the builder, and they apply to every request in the crawl.

### Headers and authentication

You send extra headers with `header`, and you set HTTP Basic authentication with `basic_auth`:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn authenticated_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .user_agent("acme-docs-bot/1.0")
        .header("Accept-Language", "en")
        .basic_auth("user", "pass")
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

A bad header name or value fails the crawl with `CrawlerError::InvalidConfiguration` before any request is made. The default user agent is `rupirate-crawler/<version>` with the crate version filled in.

Credentials and custom headers are sent only to the start URL's origin (scheme, host, and port), so an external link cannot collect them. Call `credentials_for_all_hosts(true)` only when every host the crawl may reach is trusted with them.

**Note:** While scoped credentials or custom headers are attached, a cross-origin redirect is not followed at all (the redirect response is delivered instead), so custom headers such as `X-Api-Key` cannot leak to the redirect target.

### Proxy

You route requests through a proxy with `proxy`. The SSRF host check still runs on the target URL. The proxy itself is trusted:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn proxied_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .proxy("http://user:pass@proxy:8080")
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

A bad proxy URL fails the crawl with `CrawlerError::InvalidConfiguration`. With a proxy, the proxy resolves hostnames, so the connect-time DNS filter cannot run. The pre-flight SSRF check still does.

## Handling Responses

Every response reaches your observer, whatever its status code, unless the request itself failed.

### MIME types

You restrict which content types are downloaded and parsed with `allowed_mime_types`. A response with another content type still reaches your observer, with an empty body and no links:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn html_only_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .allowed_mime_types(["text/html", "text/plain"])
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

A response with no content type header is treated as HTML and parsed. Link extraction only runs for HTML responses (`text/html` and `application/xhtml+xml`).

### Body size and redirects

You cap response bodies with `max_body_bytes`. The default is 10 MiB. A response that declares a larger `Content-Length` is rejected without being read, and a response that grows past the cap while streaming is rejected too. Both cases surface as `CrawlerError::BodyTooLarge` through `on_error`:

```rust
use rupirate::crawler::{Crawler, CrawlerError};

fn capped_docs() -> Result<usize, CrawlerError> {
    let urls = Crawler::new()
        .max_body_bytes(1024 * 1024)
        .max_redirects(5)
        .max_discovered_urls(10_000)
        .found_urls("https://example.com/docs")?;
    Ok(urls.len())
}
```

The body cap also applies to fake and JavaScript-rendered bodies, and the `robots.txt` fetch is capped at 1 MiB separately. Redirects are bounded by `max_redirects` (default 10): a redirect loop stops at the limit and the redirect response reaches your observer, where `page.is_redirect()` identifies it. The discovered-URL set is bounded by `max_discovered_urls` (default 100,000) so link spam cannot grow memory without bound.

## Stopping a Crawl

The stop callback is `should_stop_callback`. The crawler checks it before scheduling each next request, and a `true` return interrupts the crawl with `FinishReason::Interrupted`:

```rust
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rupirate::crawler::{Crawler, CrawlerError, Observer, Page};

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

fn stoppable_docs(stop: Arc<AtomicBool>) -> Result<usize, CrawlerError> {
    let flag = Arc::clone(&stop);
    let mut docs = DocsCollector { pages: vec![] };
    let report = Crawler::new()
        .should_stop_callback(move |_| flag.load(Ordering::SeqCst))
        .crawl("https://example.com/docs", &mut docs)?;
    Ok(report.pages_crawled)
}
```

This stops when another thread sets the flag. Keep the callback cheap and non-blocking: it runs on the crawl's worker threads. The callback receives the crawler, so you can inspect its state when deciding.

## Errors

The error type lives in `src/error.rs` as `CrawlerError`. Request failures reach your observer through `on_error` and count as failed pages. Only start URL problems and configuration problems return `Err` from `crawl` itself:

| Error | Meaning |
|---|---|
| `InvalidUrl` | The start URL could not be parsed. |
| `RequestFailed` | The HTTP request failed. |
| `BlockedHost` | The URL points at a non-public host and private hosts are not allowed. |
| `BodyTooLarge` | The response exceeded the body cap. |
| `ReadFailed` | Reading the response body failed. |
| `MalformedUrl` | A link on a page could not be parsed into a URL. |
| `FakeUrlMissing` | Fake mode has no response for the URL. |
| `InvalidConfiguration` | A builder value (header, proxy, scheme) could not be used. |

A blocked start URL returns `Err(CrawlerError::BlockedHost)` from `crawl` before any connection is attempted. A blocked discovered link is reported through `on_error` instead, and the crawl continues.

## Configuration

This crate reads no environment variables. You configure everything on the `Crawler` builder. The defaults are:

| Setting | Method | Default |
|---|---|---|
| Depth | `max_depth` | `3` |
| Page limit | `max_pages` | `100` |
| Per-execution page limit | `limit_per_execution` | none |
| Total time limit | `time_limit` | none |
| Per-execution time limit | `time_limit_per_execution` | none |
| Same-host only | `same_host_only` | `true` |
| Include subdomains | `include_subdomains` | `false` |
| Match www | `match_www` | `false` |
| User agent | `user_agent` | `rupirate-crawler/<version>` |
| Redirect limit | `max_redirects` | `10` |
| Discovered-URL cap | `max_discovered_urls` | `100,000` |
| Credentials on all hosts | `credentials_for_all_hosts` | `false` (start origin only) |
| Delay | `delay` | `100ms` |
| Timeout | `timeout` | `10s` |
| Private hosts | `allow_private_hosts` | `false` |
| Body cap | `max_body_bytes` | `10 MiB` |
| Concurrency | `concurrency` | `1` (clamped to `1..=64`) |
| Respect robots | `respect_robots` | `true` |
| Default scheme | `default_scheme` | `https` |
| MIME filter | `allowed_mime_types` | none (all types) |

`Crawler` is `Clone`. A clone shares the queue and the total time limit clock with the original, so two clones crawl as one crawler for resuming and total limits. You do not call `crawl` concurrently on the same crawler from two threads.

## API Reference

### Crawler

`Crawler` lives in `src/crawler.rs`. Builder methods consume and return the crawler, so they chain.

| Method | What it does |
|---|---|
| `new()` | A crawler with the defaults in the configuration table. |
| `crawl(start_url, observer)` | Crawl and call the observer. Returns a `CrawlReport`. |
| `found_urls(start_url)` | Crawl and return every crawled URL as `FoundUrl` values. |
| `max_depth` / `max_pages` / `limit_per_execution` | Depth and page limits. |
| `time_limit` / `time_limit_per_execution` | Total and per-call time limits. |
| `same_host_only` / `internal_only` / `include_subdomains` / `match_www` | Shape the built-in internal profile. |
| `crawl_profile(profile)` | Install a custom `CrawlProfile`. |
| `always_crawl(patterns)` / `never_crawl(patterns)` | Wildcard overrides on the profile. |
| `user_agent` / `header` / `basic_auth` / `proxy` | Request identity and routing. |
| `delay` / `throttle` / `timeout` / `concurrency` | Pacing and parallelism. |
| `respect_robots` / `allow_private_hosts` / `default_scheme` | Robots, SSRF opt-in, and scheme for bare start URLs. |
| `allowed_mime_types` / `max_body_bytes` / `max_redirects` / `max_discovered_urls` | Response and memory bounds. |
| `credentials_for_all_hosts` | Send credentials and headers beyond the start origin. |
| `url_parser(parser)` / `execute_javascript(renderer)` | Replace link extraction or page fetching. |
| `crawl_queue(queue)` / `restore_queue(pending, processed)` | Resume across calls or processes. |
| `queue_snapshot()` / `queue_processed_urls()` | Read the queue state for saving. |
| `fake(responses)` | Replace HTTP with a response map, for tests. |
| `should_stop_callback` / `on_will_crawl` / `on_crawled` / `on_failed` / `on_finished` | Builder callbacks. |

### Traits

| Trait | What you implement |
|---|---|
| `Observer` | `on_page`, plus optional `on_error`, `on_will_crawl`, and `on_finished`. |
| `CrawlProfile` | `should_crawl(url, base_url)`. Built in: `CrawlAllUrls`, `CrawlInternalUrls`. |
| `UrlParser` | `extract_urls(html, base_url)`. Built in: `LinkUrlParser`, `SitemapUrlParser`. |
| `CrawlQueue` | Pending and processed URL storage. Built in: `ArrayCrawlQueue`. |
| `Throttle` | `sleep` and `record_response_time`. Built in: `AdaptiveThrottle`. |
| `JavaScriptRenderer` | `render(url)` returning a `RenderedPage`. |

### Types

| Type | What it is |
|---|---|
| `Page` | One fetched page: URL, status, body, links, headers, depth, origin, response time. |
| `CrawlReport` / `FinishReason` / `CrawlProgress` | The crawl summary, why it stopped, and live counts. |
| `FoundUrl` / `CrawlUrl` / `ExtractedUrl` | A crawled URL, a queue entry, and a parser result. |
| `ResourceType` | `Link`, `Image`, `Script`, `Stylesheet`, or `OpenGraphImage`. |
| `FakeResponse` | A faked response for fake mode. |
| `RobotsRules` | Parsed `robots.txt` rules, with `parse`, `is_allowed`, and `crawl_delay`. |
| `CrawlerError` | The typed error. See [Errors](#errors). |

## Limitations

- The crawler is blocking and single-process. It has no async API.
- Link parsing is regex based, not a full HTML parser: a `>` inside an attribute value, or an unclosed `<a>` tag, is not handled.
- With a proxy configured, the proxy resolves hostnames and the connect-time DNS filter cannot run. The pre-flight SSRF check still runs and the proxy is trusted.
- No retry logic: a failed request is reported once through `on_error` and never retried.
- Requests do not keep cookies between pages. There is no cookie store.
- JavaScript rendering needs a renderer you provide. No browser is bundled.
- Time limits are checked between requests, not mid-request: a slow request can overrun the limit.
- Under concurrency the page limit is approximate and page order is non-deterministic.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-crawler/LICENSE).
