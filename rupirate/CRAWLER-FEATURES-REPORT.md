# rupirate-crawler: upstream feature gap report

Upstream is `spatie/crawler` (PHP, current `main`, v4 API) as documented at
<https://github.com/spatie/crawler>. This report lists every upstream feature,
whether this crate has it, and what was built or deliberately left out.

## Built in this pass

| Upstream feature | Status in rupirate-crawler 0.1.0 |
| --- | --- |
| Concurrent requests (`concurrency`, default 10) | Built. `concurrency(n)`, default 1 (sequential, deterministic). Default differs deliberately; see below. |
| Depth limit (`depth`) | Already present as `max_depth`. |
| Total crawl limit (`limit`) | Already present as `max_pages`. |
| Per-execution limit (`limitPerExecution`) | Built. `limit_per_execution(n)`. |
| Total and per-execution time limits (`timeLimit`, `timeLimitPerExecution`) | Built. `time_limit`, `time_limit_per_execution`. |
| `FinishReason` (`Completed`, `CrawlLimitReached`, `TimeLimitReached`, `Interrupted`) | Built. Returned in `CrawlReport.finish_reason` and passed to `on_finished`. |
| Robots.txt respect (default on) | Built. Vendored parser in `src/robots.rs`, `respect_robots(bool)`. |
| Robots meta tags and `X-Robots-Tag` nofollow | Built. `page_disallows_following` in `src/robots.rs`. |
| `Crawl-delay` | Built. Raises the per-host delay. |
| Crawl profiles (`CrawlProfile`, `CrawlAllUrls`, `CrawlInternalUrls`) | Built. `src/profile.rs`; `should_crawl(url, base_url)`. |
| `internalOnly`, `includeSubdomains`, `matchWww` | Built as builder methods. |
| `alwaysCrawl` / `neverCrawl` wildcard patterns | Built. `always_crawl` / `never_crawl`, `*` fnmatch semantics. |
| Observers (`crawled`, `failed`, `willCrawl`, `finished`) | Built. `Observer` trait with `on_page`, `on_error`, `on_will_crawl`, `on_finished`, plus builder callbacks `on_crawled`, `on_failed`, `on_will_crawl`, `on_finished`. |
| `CrawlProgress` (found / processed / crawled / failed) | Built. Passed to callbacks and `on_finished`. |
| `foundUrls()` | Built. `Crawler::found_urls` returns `Vec<FoundUrl>` with depth, found-on URL, link text, and resource type. |
| `fake()` testing mode | Built. `Crawler::fake` with `FakeResponse`. |
| `shouldStopCallback` | Built. |
| Throttles (`Throttle`, `AdaptiveThrottle`) | Built. `src/throttle.rs`; throttle takes precedence over the fixed delay. |
| `allowedMimeTypes` | Built. Non-allowed responses still reach the observer with an empty body. |
| `maxResponseSizeInBytes` | Already present as `max_body_bytes` (default 10 MiB; upstream default is 2 MiB). |
| `delay` between requests | Already present. |
| Custom URL parsers (`UrlParser`, `LinkUrlParser`, `SitemapUrlParser`, `ExtractedUrl`, `ResourceType`) | Built. `src/parser.rs`. Default parser extracts links with link text, rejects `rel="nofollow"`, honours `<base href>` for resources, and flags malformed URLs. |
| JavaScript rendering (`executeJavaScript`, `JavaScriptRenderer`) | Built as a trait. No browser is bundled; the renderer is supplied by the caller. |
| Custom crawl queues (`CrawlQueue`, `ArrayCrawlQueue`, crawl across requests) | Built. `src/queue.rs`; queue persists between `crawl` calls, `snapshot` / `restore` round-trips pending + processed URLs. |
| `basicAuth` | Built. Applied per request. |
| `proxy` | Built. SSRF host check still runs on the target URL. |
| Custom headers | Built. `header(name, value)`; bad names/values fail as `InvalidConfiguration`. |
| `defaultScheme` | Built. `default_scheme`, default `https`. |
| Malformed URL reporting through `onFailed` | Built. `CrawlerError::MalformedUrl`, counted as a failed page. |
| Transfer time on responses | Built as `Page.response_time`. (No effective-URI field; the final URL is `Page.url`.) |
| Redirect re-checking | Already present; hardened (see the completion report). |

## Deliberately not built

| Upstream feature | Reason |
| --- | --- |
| Guzzle middleware (`middleware()`) | No equivalent exists for the blocking reqwest client. Headers, auth, and proxy cover the common cases. |
| `CrawlResponse::dom()` (Symfony DomCrawler) | Would need a DOM library as a new dependency. Users parse `Page.body` themselves. |
| Signal handling (SIGINT/SIGTERM to `Interrupted`) | No signal-hook dependency. The same result is available by wiring a signal handler to the `should_stop` flag; the docs show the `AtomicBool` pattern. |
| `CrawlResponse::toPsrResponse()` | PSR-7 has no Rust equivalent. Response headers are on `Page.headers`. |
| Sitemap auto-discovery from `robots.txt` | Upstream does not auto-crawl sitemaps from `robots.txt` either; that belongs to the sitemap generator. `SitemapUrlParser` covers sitemap crawling. |

## Deliberate defaults that differ from upstream

- Concurrency defaults to 1, not 10. Sequential crawling is deterministic (observer order is stable) and matches what this crate shipped before. Raise it with `concurrency(n)`.
- Body cap defaults to 10 MiB, not 2 MiB. This crate shipped 10 MiB before; the default was kept.
- `CrawlProfile::should_crawl` takes `(url, base_url)` instead of upstream's `(url)`. The base URL is passed so the internal-URLs profile needs no construction-time base.
- `LinkUrlParser` emits URLs in document order. Upstream groups extracted URLs by resource type.
- The robots agent matcher uses prefix tokens (`rupirate-crawler` matches `rupirate-crawler/0.1`). The workspace sibling `rupirate-robots-txt` requires an exact match; this crate's vendored parser is intentionally more permissive.
- `Page.links` lists only `Link` resource types. Image, script, stylesheet, and Open Graph URLs are still crawled when the parser extracts them; they show up in `found_urls`, not in `Page.links`.
