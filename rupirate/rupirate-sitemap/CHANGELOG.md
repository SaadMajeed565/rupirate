# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- **Breaking:** crawling stays on the same origin (scheme and authority), not just the same hostname, and never downgrades https to http; cross-port or cross-scheme URLs are no longer followed.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.3.0 — 2026-12-15

- Breaking (pre-ship semver pass, hence 0.3.0 not 0.2.2): the `laravel-rust` requirement moves from the 0.3 line to 0.4, so framework 0.3 applications cannot take this release.
- The crawler's default User-Agent now tracks the crate version
  (`rupirate-sitemap/<version>`, from `CARGO_PKG_VERSION`) instead of the
  stale hardcoded `rupirate-sitemap/0.1.0`. It is exported as
  `DEFAULT_USER_AGENT`. A `SITEMAP_USER_AGENT` override is unchanged.

## 0.2.1 — 2026-12-09

- Docs only: fixed the DOCUMENTATION.md and LICENSE links to absolute GitHub URLs so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

- Docs only: all code examples now use the facade paths (`rupirate::sitemap::`); the import-path note now says direct installs use `rupirate_sitemap::`.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, with the direct install as the alternative.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release.
- `Sitemap` builder: `add` / `add_url` / `add_all`, dedup by `loc`,
  defaults from config, `to_xml` (fallible), `save`, `write_to_disk`,
  `validate` / `is_valid`, `sort` / `sort_mut`, `has_url` / `get_url`;
  `Url` with lastmod/changefreq/priority (priority clamped 0.0–1.0),
  `path` / `segments` / `segment`.
- Google extensions: `Image`, `Video` (content/player loc, options,
  allow/deny, tags capped at 32), `News`, `Alternate` language
  versions, free-form custom tags.
- `Sitemapable` trait with `SitemapTag` (`Url` / `Loc` / `Many`).
- XSL stylesheet on `Sitemap` and `SitemapIndex`, propagated to
  chunks and indexes on split.
- Splitting over `max_tags_per_sitemap` into chunk files with an
  index at the requested path; grouped writing with
  `write_grouped_to_file` (empty path excludes a URL, collisions fail
  before writing); gzip output for `.gz` paths and `to_gzip()`.
- `SitemapIndex` for `<sitemapindex>` documents: `add` / `add_mut`,
  `has_sitemap` / `get_sitemap`, `save`, `write_to_disk`, `validate`.
- Crawler: same-host (host-equality, not string prefix), robots.txt,
  `rel="nofollow"` and meta robots / `X-Robots-Tag` nofollow,
  `<base href>`, `.` / `..` normalisation, non-HTTP schemes rejected,
  redirect targets re-checked against the crawl profile and filters,
  crawl depth, bounded concurrency via `laravel::task::map`, request
  timeout, User-Agent, body-size cap; fetch failures counted, never
  fatal. `SitemapGenerator` builder, `CrawlProfile` trait,
  `should_crawl` / `has_crawled` callbacks, `CrawlReport` with
  visited/found/failed/skipped_robots.
- `GET /sitemap.xml` route (500 on render error) and
  `GET /sitemap-index.xml` when `SITEMAP_SERVE_INDEX` is true;
  `sitemap:generate` command (`--output`, `--crawl`, `--max-pages`,
  `--sort`).
- Config: base URL, default changefreq/priority, path, crawl max
  pages, stylesheet, max tags per sitemap, crawl timeout, crawl
  concurrency, crawl max depth, respect robots, User-Agent,
  serve index.
