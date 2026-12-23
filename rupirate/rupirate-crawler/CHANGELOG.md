# Changelog

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## [0.2.0] - 2026-12-15

- Security: SSRF guard now also filters DNS answers at connect time (DNS rebinding), and blocks CGNAT (100.64.0.0/10), documentation, benchmarking, discard and site-local ranges it previously allowed.
- Security: basic-auth credentials and custom headers are scoped to the start origin by default; opt into the old send-everywhere behaviour with `credentials_for_all_hosts(true)`. Credentials embedded in start or discovered URLs are stripped before storage or reporting.
- Fixed: redirect loops are bounded by the new `max_redirects` (default 10); a hostile `robots.txt` `Crawl-delay` (negative, infinite, huge) no longer panics or parks the crawler; anchored robots patterns match the last occurrence; `<base href>` applies to links; `&amp;` and numeric entities in URLs are decoded; `srcset` image candidates are extracted; empty `href` is skipped instead of counted malformed; queue restore deduplicates.
- Added: `max_discovered_urls` cap (default 100,000), concurrency clamped to 64, `Page::header`/`content_type`/`is_success`/`is_redirect`, `CrawlUrl` and `ExtractedUrl` constructors, body cap applied to fake and rendered bodies, invalid `default_scheme`/`timeout` rejected as `InvalidConfiguration`.
- Breaking: `CrawlerError` is now `#[non_exhaustive]`; credential/header scoping above; default user agent now carries the crate version. Internally the crawler configuration is grouped into limits, HTTP, scope, hooks and components, and the SSRF guard lives in `src/ssrf.rs`.
- Docs: README documentation links fixed (they pointed at a non-existent `rupirate/rupirate-crawler/` path); `DOCUMENTATION.md` now ships in the published crate.

## [0.1.5] - 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

All notable changes to `rupirate-crawler` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::crawler::`); direct-install import paths are noted after Installation.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-07

- Initial release.
- Breadth-first crawling with depth, page, and time limits, a finish reason, and a summary report.
- Crawl profiles (`CrawlAllUrls`, `CrawlInternalUrls` with subdomain and www matching), always/never wildcard patterns.
- `robots.txt` respect with `Crawl-delay`, meta robots and `X-Robots-Tag` nofollow, opt-out with `respect_robots(false)`.
- Concurrent fetching, fixed politeness delay, and `AdaptiveThrottle`.
- URL parsers: links, images, scripts, stylesheets, Open Graph images, sitemaps, plus the plain `extract_links` helper.
- Fake mode for tests, custom crawl queues with snapshot/restore for resuming crawls, and a `JavaScriptRenderer` hook.
- Observers with `on_page`, `on_error`, `on_will_crawl`, and `on_finished`, plus `on_crawled`, `on_failed`, and `on_finished` callbacks and `found_urls`.
- Request configuration: user agent, headers, Basic auth, proxy, timeout, MIME filtering, and a body size cap.
- SSRF protection: non-public hosts, IPv4-mapped IPv6 literals, and redirects to non-public or non-HTTP(S) targets are blocked unless private hosts are allowed.
