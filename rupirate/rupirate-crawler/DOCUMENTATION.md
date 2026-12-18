# rupirate-crawler

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Crawling a site](#crawling-a-site)
  - [The observer](#the-observer)
  - [The report](#the-report)
- [Collecting URLs](#collecting-urls)
- [Testing without HTTP](#testing-without-http)
- [Limiting the crawl](#limiting-the-crawl)
  - [Page limits](#page-limits)
  - [Time limits](#time-limits)
  - [The finish reason](#the-finish-reason)
- [Filtering URLs](#filtering-urls)
  - [Profiles](#profiles)
  - [Always and never patterns](#always-and-never-patterns)
- [Respecting robots.txt](#respecting-robotstxt)
  - [robots.txt rules](#robotstxt-rules)
  - [Crawl-delay](#crawl-delay)
  - [Nofollow in pages](#nofollow-in-pages)
- [Pacing requests](#pacing-requests)
  - [Fixed delay](#fixed-delay)
  - [Adaptive throttling](#adaptive-throttling)
- [Crawling concurrently](#crawling-concurrently)
- [Parsing links](#parsing-links)
  - [The default parser](#the-default-parser)
  - [Resource types](#resource-types)
  - [Sitemaps](#sitemaps)
  - [The simple helper](#the-simple-helper)
- [Rendering JavaScript](#rendering-javascript)
- [Resuming a crawl](#resuming-a-crawl)
  - [Custom queues](#custom-queues)
  - [Snapshots](#snapshots)
- [Observing progress](#observing-progress)
  - [Observer methods](#observer-methods)
  - [Callbacks](#callbacks)
- [Configuring requests](#configuring-requests)
  - [Headers and authentication](#headers-and-authentication)
  - [Proxy](#proxy)
- [Handling responses](#handling-responses)
  - [MIME types](#mime-types)
  - [Body size](#body-size)
- [Stopping a crawl](#stopping-a-crawl)
- [Errors](#errors)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to crawl a website from one start URL. You give the crawler a start URL and an observer, and it fetches pages, extracts links, and calls your observer for every response.

The core pieces are:

- `Crawler` in `src/crawler.rs`: the builder and the crawl engine.
- `Observer` in `src/observer.rs`: the trait you implement to receive pages, errors, and progress.
- `Page` in `src/types.rs`: one fetched page, with its URL, status, body, headers, and links.
- `CrawlProfile` in `src/profile.rs`: the trait that decides which discovered URLs get crawled.
- `CrawlQueue` in `src/queue.rs`: the pending URLs, with `ArrayCrawlQueue` as the built-in queue.
- `UrlParser` in `src/parser.rs`: the trait that extracts URLs from a page body.
- `Throttle` in `src/throttle.rs`: the trait that paces requests.
- `RobotsRules` in `src/robots.rs`: the vendored `robots.txt` parser.

The running example in this guide crawls a docs site. You start from `https://example.com/docs` and collect every page under it with a `DocsCollector` observer.

```rust
use rupirate::crawler::{Crawler, Observer, Page};

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

let mut docs = DocsCollector { pages: vec![] };
let report = Crawler::new()
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The crawl returns a report, and `docs.pages` holds every page the crawler fetched. The rest of this guide builds on this example.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["crawler"] }
```

```bash
# Or with cargo:
cargo add rupirate --features crawler
```

Examples use the facade paths (`rupirate::crawler::`). If you installed the crate directly, use `rupirate_crawler::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-crawler = "0.2"
```

Or depend on a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-crawler = { path = "../rupirate-crawler" }
```

The crate is a plain Rust library. It has no service provider, no migrations, and no config file. It depends on `reqwest`, `regex`, `url`, and `thiserror` only.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

You create a crawler, implement `Observer`, and call `crawl`. The code below is the running example from the Introduction, with a check at the end.

```rust
use rupirate::crawler::{Crawler, CrawlReport, Observer, Page};

struct DocsCollector {
    pages: Vec<(String, u16)>,
}

impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push((page.url.clone(), page.status));
    }
}

let mut docs = DocsCollector { pages: vec![] };
let report: CrawlReport = Crawler::new()
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
assert!(report.pages_crawled > 0);
```

The crawl fetches the start page, extracts its links, and follows them breadth-first. It stops at depth 3 and 100 pages by default, and it only follows links on the same host.

> [!WARNING]
> The crawler blocks non-public hosts by default. It refuses loopback, private, link-local, and cloud metadata addresses before any connection is attempted. You opt in with `allow_private_hosts(true)`, and you only do that for trusted local servers.

## Crawling a site

The crawler itself lives in `src/crawler.rs`. You call `crawl` with a start URL and an observer, and it returns a `CrawlReport`.

```rust
let report = Crawler::new()
    .max_depth(2)
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The start URL may omit its scheme. The crawler adds `https` by default, so `example.com/docs` becomes `https://example.com/docs`. You change the scheme with `default_scheme("http")`.

### The observer

The observer trait lives in `src/observer.rs`. You implement `on_page` and you get every fetched page, whatever its status code. A 404 page still reaches `on_page` with `status` set to 404.

```rust
impl Observer for DocsCollector {
    fn on_page(&mut self, page: &Page) {
        println!("{}: {}", page.url, page.status);
    }

    fn on_error(&mut self, url: &str, error: &CrawlerError) {
        eprintln!("{url} failed: {error}");
    }
}
```

A request that fails outright (a refused connection, a timeout) reaches `on_error` instead, and the crawl continues with the next URL. The observer must be `Send`, because concurrent crawls share it behind a lock.

### The report

The report lives in `src/crawler.rs` as `CrawlReport`. It has four fields.

| Field | Meaning |
| --- | --- |
| `pages_crawled` | Pages fetched, including error pages that still got a response. |
| `pages_failed` | Requests that failed outright. |
| `urls_seen` | Unique URLs discovered (visited, queued, or skipped). |
| `finish_reason` | Why the crawl stopped. See [The finish reason](#the-finish-reason). |

The report counts one crawl call. A second call on the same crawler returns a fresh report for that call.

## Collecting URLs

The `found_urls` method in `src/crawler.rs` is a shortcut for the common case: crawl a site and get every crawled URL back.

```rust
let urls = Crawler::new()
    .max_depth(3)
    .found_urls("https://example.com/docs")
    .unwrap();
for found in &urls {
    println!("depth {}: {}", found.depth, found.url);
}
```

Each `FoundUrl` carries the URL, the page it was found on (`found_on_url`), the link text (`link_text`), the resource type, and the depth. The start URL itself is the first entry, at depth 0.

## Testing without HTTP

The fake mode in `src/crawler.rs` replaces HTTP with a map of URLs to responses. You use it to test your observer and profile logic without a server.

```rust
use rupirate::crawler::FakeResponse;
use std::collections::HashMap;

let mut pages = HashMap::new();
pages.insert("https://example.com/docs".into(), FakeResponse::html("<a href=\"/docs/guide\">Guide</a>"));
pages.insert("https://example.com/docs/guide".into(), FakeResponse::html("<p>Guide</p>"));

let urls = Crawler::new()
    .fake(pages)
    .found_urls("https://example.com/docs")
    .unwrap();
assert_eq!(urls.len(), 2);
```

A URL with no fake response fails with `CrawlerError::FakeUrlMissing` and is reported through `on_error`. Fake mode makes no requests, and it skips the SSRF and `robots.txt` checks. `FakeResponse::html` builds a 200 HTML response, and `FakeResponse::new(status, body)` builds any other status.

## Limiting the crawl

The limits live in `src/crawler.rs`. You combine them freely, and the report tells you which one stopped the crawl.

### Page limits

You limit depth and page count with `max_depth` and `max_pages`. Depth 0 crawls only the start page. The page count counts fetched pages plus failed requests.

```rust
let report = Crawler::new()
    .max_depth(2)
    .max_pages(50)
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

`limit_per_execution` caps one `crawl` call instead of the total. You use it with a custom queue to resume later: the first call stops at the limit, and the next call continues. See [Resuming a crawl](#resuming-a-crawl).

### Time limits

You limit execution time with `time_limit` and `time_limit_per_execution`. The total limit spans all `crawl` calls on the same crawler, starting from the first call. The per-execution limit spans one call.

```rust
use std::time::Duration;

let report = Crawler::new()
    .time_limit(Duration::from_secs(60))
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

Time limits are checked between requests, not mid-request. A slow final request can overrun the limit, and the report still says `TimeLimitReached` in that case.

### The finish reason

The finish reason lives in `src/types.rs` as `FinishReason`. It has four values.

| Reason | Meaning |
| --- | --- |
| `Completed` | The queue drained: every discovered URL was processed. |
| `CrawlLimitReached` | A page limit (`max_pages` or `limit_per_execution`) was hit. |
| `TimeLimitReached` | A time limit (`time_limit` or `time_limit_per_execution`) was hit. |
| `Interrupted` | The `should_stop` callback asked to stop. |

A crawl whose queue drains exactly at the page limit still finishes `Completed`: the limit cut nothing off. Under concurrency the page limit is approximate, since up to `concurrency - 1` extra pages can be in flight when the limit is hit.

## Filtering URLs

The filtering pieces live in `src/profile.rs`. The crawler checks each discovered URL in this order: a `never_crawl` pattern skips it, an `always_crawl` pattern keeps it, then the profile decides.

### Profiles

A profile implements `CrawlProfile` with one method, `should_crawl(url, base_url)`. The `base_url` argument is the start URL, so your profile can compare hosts without storing the base itself.

```rust
use rupirate::crawler::{CrawlProfile, Crawler};

struct DocsOnly;

impl CrawlProfile for DocsOnly {
    fn should_crawl(&self, url: &str, _base_url: &str) -> bool {
        url.contains("/docs/")
    }
}

let urls = Crawler::new()
    .crawl_profile(DocsOnly)
    .found_urls("https://example.com/docs")
    .unwrap();
```

The example crawls only URLs under `/docs/`. The crate ships two profiles: `CrawlAllUrls`, which crawls everything, and `CrawlInternalUrls`, which crawls only the start host. The default is same-host only, which is `CrawlInternalUrls` with no extra flags.

You shape the built-in internal profile with builder methods instead of installing a custom one:

```rust
let urls = Crawler::new()
    .internal_only()
    .include_subdomains()
    .match_www()
    .found_urls("https://example.com/docs")
    .unwrap();
```

`include_subdomains` also crawls `blog.example.com` from `example.com`, and `match_www` treats `example.com` and `www.example.com` as the same host in both directions. `same_host_only(false)` switches the default profile to `CrawlAllUrls`. A custom profile installed with `crawl_profile` takes precedence over these settings.

### Always and never patterns

You override the profile for specific URL patterns with `always_crawl` and `never_crawl`. Patterns use `*` wildcards, and they match against the whole URL string.

```rust
let report = Crawler::new()
    .always_crawl(["*/critical-page*"])
    .never_crawl(["*/admin*", "*/internal*"])
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example always crawls critical pages and never crawls admin or internal paths, whatever the profile says. A `never` pattern wins over an `always` pattern.

## Respecting robots.txt

The robots handling lives in `src/robots.rs`. The crawler respects `robots.txt` by default, and you opt out with `respect_robots(false)`.

```rust
let report = Crawler::new()
    .respect_robots(false)
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The opt-out example crawls paths the site disallows. You only use it on sites you are allowed to crawl.

### robots.txt rules

The crawler fetches `/robots.txt` once per host and caches it for the crawl. It applies the group that matches your user agent, preferring a specific agent group over the `*` group. Inside a group the longest matching rule wins, and `Allow` beats `Disallow` on a tie.

```txt
User-agent: *
Disallow: /private/
Allow: /private/public/
```

The example blocks `/private/` except for `/private/public/`. A missing or unreachable `robots.txt` means everything is allowed. The fetch itself is capped at 1 MiB, and it goes through the same SSRF check and redirect policy as page fetches.

> [!NOTE]
> The parser is vendored into this crate so the crate stays standalone publishable. The same rules live in the workspace sibling `rupirate-robots-txt`. The two differ in one place: this parser matches an agent group when its token is a prefix of your user agent, so a group for `rupirate-crawler` applies to `rupirate-crawler/0.1`.

### Crawl-delay

A `Crawl-delay` in `robots.txt` raises the delay for that host. The crawler uses the larger of your configured delay and the `Crawl-delay` value.

```txt
User-agent: *
Crawl-delay: 2
```

The example makes the crawler wait at least two seconds between requests to that host. A throttle installed with `throttle` takes precedence over both the fixed delay and `Crawl-delay`.

### Nofollow in pages

The crawler also honours `nofollow` inside pages. A page with `<meta name="robots" content="nofollow">` or an `X-Robots-Tag` header containing `nofollow` or `none` is still delivered to your observer, but its links are not followed. Individual links with `rel="nofollow"` are dropped by the default parser. See [The default parser](#the-default-parser).

## Pacing requests

The pacing pieces live in `src/crawler.rs` and `src/throttle.rs`. You pace requests so you do not hammer the site you crawl.

### Fixed delay

You set a fixed pause between requests with `delay`. The default is 100 milliseconds.

```rust
use std::time::Duration;

let report = Crawler::new()
    .delay(Duration::from_millis(250))
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example waits 250 milliseconds after every page. A `robots.txt` `Crawl-delay` larger than your delay wins for that host. There is no delay in fake mode.

### Adaptive throttling

You install a throttle with `throttle`, and it takes precedence over the fixed delay. `AdaptiveThrottle` starts at a minimum delay and moves it towards the measured response time after each request, clamped to a maximum.

```rust
use rupirate::crawler::AdaptiveThrottle;

let report = Crawler::new()
    .throttle(AdaptiveThrottle::new(Duration::from_millis(50), Duration::from_secs(5)))
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example starts at 50 milliseconds and adapts up to 5 seconds when the server is slow. You implement `Throttle` yourself when you need different pacing: `sleep` pauses before the next request, and `record_response_time` receives the last response time in seconds.

## Crawling concurrently

The engine lives in `src/crawler.rs`. You raise the worker count with `concurrency`. The default is 1: sequential, deterministic, breadth-first.

```rust
let report = Crawler::new()
    .concurrency(4)
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example fetches up to four pages at once. Pages reach your observer in a non-deterministic order at any concurrency above 1, and the page limit becomes approximate. Your observer must be `Send`, and the crawler shares it behind a lock, so observer calls never overlap.

## Parsing links

The parsers live in `src/parser.rs`. You choose one with `url_parser`, and the default is `LinkUrlParser` with links only.

### The default parser

`LinkUrlParser` reads links out of HTML with regular expressions, not a full HTML parser. It extracts `<a href>` links with their link text, plus `<link rel="next">`, `<link rel="prev">`, and `<link hreflang>` links. It drops `rel="nofollow"` links by default, and it strips fragments from extracted URLs.

```rust
use rupirate::crawler::{LinkUrlParser, UrlParser};

let parser = LinkUrlParser::new();
let urls = parser.extract_urls(
    "<a href=\"/docs/guide\">Guide</a><a href=\"/docs/api\" rel=\"nofollow\">API</a>",
    "https://example.com/docs",
);
assert_eq!(urls.len(), 1);
assert_eq!(urls[0].link_text.as_deref(), Some("Guide"));
```

The example returns only the guide link: the nofollow link is dropped. Link text is capped at 4000 characters. Links that cannot be parsed are returned with `malformed_reason` set, and the crawl reports them through `on_error` instead of queueing them.

### Resource types

You ask the default parser for more than links with `with_resource_types`. The resource types live in `src/types.rs` as `ResourceType`.

```rust
use rupirate::crawler::{LinkUrlParser, ResourceType};

let parser = LinkUrlParser::new().with_resource_types(vec![
    ResourceType::Link,
    ResourceType::Image,
    ResourceType::Script,
    ResourceType::Stylesheet,
    ResourceType::OpenGraphImage,
]);
```

The parser then also extracts `<img src>` and `<img data-src>` as images, `<script src>` and `<link rel="modulepreload">` as scripts, stylesheets, and `og:image` and `twitter:image` meta tags as Open Graph images. Resources resolve against a `<base href>` when the page has one; links keep resolving against the page URL. The crawler fetches every extracted resource type, and `Page.links` lists only the link URLs.

### Sitemaps

`SitemapUrlParser` reads `<loc>` entries out of XML sitemaps, both `<urlset>` and `<sitemapindex>` documents.

```rust
use rupirate::crawler::SitemapUrlParser;

let parser = SitemapUrlParser::new();
let urls = parser.extract_urls(
    "<urlset><url><loc>https://example.com/docs/a</loc></url></urlset>",
    "https://example.com/sitemap.xml",
);
```

The example returns one link URL. You use this parser when your crawl starts from a sitemap instead of an HTML page: point the start URL at the sitemap and install the parser.

### The simple helper

The `extract_links` function in `src/parser.rs` is the plain helper from the first version of this crate. It returns link URL strings only, with no link text and no nofollow handling.

```rust
use rupirate::crawler::extract_links;
use url::Url;

let base = Url::parse("https://example.com/docs/page.html").unwrap();
let links = extract_links("<a href=\"/docs/a\">A</a><a href=\"mailto:x@y.z\">M</a>", &base);
assert_eq!(links, vec!["https://example.com/docs/a".to_string()]);
```

The example skips the `mailto:` link. You use this helper when you only need URL strings and you already have a page body.

## Rendering JavaScript

The renderer trait lives in `src/renderer.rs`. The crawler does not bundle a browser. You implement `JavaScriptRenderer` on top of a headless browser and pass it to `execute_javascript`.

```rust
use rupirate::crawler::{Crawler, CrawlerError, JavaScriptRenderer, RenderedPage};

struct MyRenderer;

impl JavaScriptRenderer for MyRenderer {
    fn render(&self, url: &str) -> Result<RenderedPage, CrawlerError> {
        // Render the URL in a headless browser and return the HTML.
        Ok(RenderedPage { status: 200, body: String::new() })
    }
}

let report = Crawler::new()
    .execute_javascript(MyRenderer)
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The renderer replaces the HTTP fetch for every page: the crawler calls `render` with the URL and extracts links from the returned HTML. The SSRF host check and the `robots.txt` check still run before the renderer is called. The renderer itself must apply its own fetch policy, since it performs the network request.

## Resuming a crawl

The queue pieces live in `src/queue.rs`. You resume a crawl by keeping the queue between `crawl` calls and limiting each call with `limit_per_execution`.

### Custom queues

You install a queue with `crawl_queue`. The queue owns deduplication: a URL that is already pending or already processed is never queued again.

```rust
use rupirate::crawler::{ArrayCrawlQueue, Crawler};

let crawler = Crawler::new()
    .crawl_queue(ArrayCrawlQueue::new())
    .limit_per_execution(10);
let mut docs = DocsCollector { pages: vec![] };
let first = crawler.crawl("https://example.com/docs", &mut docs).unwrap();
let second = crawler.crawl("https://example.com/docs", &mut docs).unwrap();
```

The example crawls ten pages per call, and the second call resumes where the first stopped. The start URL is not re-crawled: the queue already knows it. You implement `CrawlQueue` yourself to persist the queue in a database, Redis, or a file.

### Snapshots

You persist a queue with `queue_snapshot` and `queue_processed_urls`, and you restore it with `restore_queue`.

```rust
let pending = crawler.queue_snapshot();
let processed = crawler.queue_processed_urls();
let resumed = Crawler::new().restore_queue(pending, processed);
```

The example loads a saved queue into a fresh crawler. You need both lists: the pending URLs alone are not enough, because the restored queue would otherwise re-crawl the processed ones. A `Crawler` built from a restored queue keeps that queue between calls.

## Observing progress

The observer pieces live in `src/observer.rs`, and the progress type lives in `src/types.rs` as `CrawlProgress`.

### Observer methods

The `Observer` trait has four methods. Only `on_page` is required; the rest have default no-op implementations.

| Method | When it runs |
| --- | --- |
| `on_page(page)` | Every fetched page, any status code. |
| `on_error(url, error)` | Every failed request, and every malformed link. |
| `on_will_crawl(url, link_text, resource_type)` | Right before a URL is requested. |
| `on_finished(reason, progress)` | Once, when the crawl finishes. |

`on_will_crawl` receives `None` for the link text and resource type on the start URL. `on_error` receives the malformed link text for malformed URLs, with the page it was found on in the error. `CrawlProgress` carries `urls_found`, `urls_processed`, `urls_crawled`, and `urls_failed` as live counts.

### Callbacks

You can also register closures on the builder instead of implementing the trait. The callbacks live in `src/crawler.rs` as `on_will_crawl`, `on_crawled`, `on_failed`, and `on_finished`.

```rust
let report = Crawler::new()
    .on_crawled(|url, response, progress| {
        println!("[{}/{}] {url}: {}", progress.urls_processed, progress.urls_found, response.status);
    })
    .on_finished(|reason, progress| {
        println!("finished {reason:?} after {} pages", progress.urls_crawled);
    })
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example logs each page and the finish reason. Callbacks run alongside the observer, and they must be `Send` and `Sync` because concurrent crawls call them from worker threads.

## Configuring requests

The request settings live in `src/crawler.rs`. You set them on the builder, and they apply to every request in the crawl.

### Headers and authentication

You send extra headers with `header`, and you set HTTP Basic authentication with `basic_auth`.

```rust
let report = Crawler::new()
    .user_agent("acme-docs-bot/1.0")
    .header("Accept-Language", "en")
    .basic_auth("user", "pass")
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example sends a custom user agent, one extra header, and Basic credentials. A bad header name or value fails the crawl with `CrawlerError::InvalidConfiguration` before any request is made. The default user agent is `rupirate-crawler/<version>` with the crate version filled in. Credentials and custom headers are sent only to the start URL's origin (scheme, host and port), so an external link cannot collect them; call `credentials_for_all_hosts(true)` only when every host the crawl may reach is trusted with them. Note that a cross-host redirect starting on the start origin still carries non-sensitive custom headers, because the HTTP client only strips `Authorization` and `Cookie` on cross-host redirects.

### Proxy

You route requests through a proxy with `proxy`. The SSRF host check still runs on the target URL; the proxy itself is trusted.

```rust
let report = Crawler::new()
    .proxy("http://user:pass@proxy:8080")
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example sends every request through an authenticated proxy. A bad proxy URL fails the crawl with `CrawlerError::InvalidConfiguration`.

## Handling responses

The response handling lives in `src/crawler.rs`, in `make_page`. Every response reaches your observer, whatever its status code, unless the request itself failed.

### MIME types

You restrict which content types are downloaded and parsed with `allowed_mime_types`. A response with another content type still reaches your observer, with an empty body and no links.

```rust
let report = Crawler::new()
    .allowed_mime_types(["text/html", "text/plain"])
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example downloads only HTML and plain text. A response with no content type header is treated as HTML and parsed. Link extraction only runs for HTML responses (`text/html` and `application/xhtml+xml`).

### Body size

You cap response bodies with `max_body_bytes`. The default is 10 MiB. A response that declares a larger `Content-Length` is rejected without being read, and a response that grows past the cap while streaming is rejected too. Both cases surface as `CrawlerError::BodyTooLarge` through `on_error`.

```rust
let report = Crawler::new()
    .max_body_bytes(1024 * 1024)
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example caps bodies at 1 MiB. The cap also applies to fake and JavaScript-rendered bodies, and the `robots.txt` fetch is capped at 1 MiB separately. Redirects are bounded by `max_redirects` (default 10): a redirect loop stops at the limit and the redirect response reaches your observer, where `page.is_redirect()` identifies it. The discovered-URL set is bounded by `max_discovered_urls` (default 100,000) so link spam cannot grow memory without bound.

## Stopping a crawl

The stop callback lives in `src/crawler.rs` as `should_stop_callback`. The crawler checks it before scheduling each next request, and a `true` return interrupts the crawl with `FinishReason::Interrupted`.

```rust
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

let stop = Arc::new(AtomicBool::new(false));
let flag = Arc::clone(&stop);
let report = Crawler::new()
    .should_stop_callback(move |_| flag.load(Ordering::SeqCst))
    .crawl("https://example.com/docs", &mut docs)
    .unwrap();
```

The example stops when another thread sets the flag. Keep the callback cheap and non-blocking: it runs on the crawl's worker threads. The callback receives the crawler, so you can inspect its state when deciding.

## Errors

The error type lives in `src/error.rs` as `CrawlerError`. Request failures reach your observer through `on_error` and count as failed pages; only start URL problems and configuration problems return `Err` from `crawl` itself.

| Error | Meaning |
| --- | --- |
| `InvalidUrl` | The start URL could not be parsed. |
| `RequestFailed` | The HTTP request failed. |
| `BlockedHost` | The URL points at a non-public host and private hosts are not allowed. |
| `BodyTooLarge` | The response exceeded the body cap. |
| `ReadFailed` | Reading the response body failed. |
| `MalformedUrl` | A link on a page could not be parsed into a URL. |
| `FakeUrlMissing` | Fake mode has no response for the URL. |
| `InvalidConfiguration` | A builder value (header, proxy) could not be used. |

A blocked start URL returns `Err(CrawlerError::BlockedHost)` from `crawl` before any connection is attempted. A blocked discovered link is reported through `on_error` instead, and the crawl continues.

## Configuration

This crate reads no environment variables. You configure everything on the `Crawler` builder. The defaults are:

| Setting | Method | Default |
| --- | --- | --- |
| Depth | `max_depth` | 3 |
| Page limit | `max_pages` | 100 |
| Per-execution page limit | `limit_per_execution` | none |
| Total time limit | `time_limit` | none |
| Per-execution time limit | `time_limit_per_execution` | none |
| Same-host only | `same_host_only` | true |
| Include subdomains | `include_subdomains` | false |
| Match www | `match_www` | false |
| User agent | `user_agent` | `rupirate-crawler/<version>` |
| Redirect limit | `max_redirects` | 10 |
| Discovered-URL cap | `max_discovered_urls` | 100,000 |
| Credentials on all hosts | `credentials_for_all_hosts` | false (start origin only) |
| Delay | `delay` | 100ms |
| Timeout | `timeout` | 10s |
| Private hosts | `allow_private_hosts` | false |
| Body cap | `max_body_bytes` | 10 MiB |
| Concurrency | `concurrency` | 1 |
| Respect robots | `respect_robots` | true |
| Default scheme | `default_scheme` | `https` |
| MIME filter | `allowed_mime_types` | none (all types) |

`Crawler` is `Clone`. A clone shares the queue and the total time limit clock with the original, so two clones crawl as one crawler for resuming and total limits. You do not call `crawl` concurrently on the same crawler from two threads.

## Limitations

- The crawler is blocking and single-process: it has no async API.
- Link parsing is regex based, not a full HTML parser: a `>` inside an attribute value is not handled.
- With a proxy configured, the proxy resolves hostnames and the connect-time DNS filter cannot run; the pre-flight SSRF check still runs and the proxy is trusted. Without a proxy, DNS answers are filtered again at connect time, so a record that changes between the check and the connect (DNS rebinding) cannot smuggle a private address in.
- No retry logic: a failed request is reported once through `on_error` and never retried.
- Requests do not keep cookies between pages: there is no cookie store.
- JavaScript rendering needs a renderer you provide; no browser is bundled.
- Time limits are checked between requests, not mid-request: a slow request can overrun the limit.
- Under concurrency the page limit is approximate and page order is non-deterministic.
- The `robots.txt` parser is vendored into this crate and can drift from the workspace sibling `rupirate-robots-txt`.

## License

MIT. See `LICENSE`.
