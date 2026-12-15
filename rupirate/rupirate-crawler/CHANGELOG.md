# Changelog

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
