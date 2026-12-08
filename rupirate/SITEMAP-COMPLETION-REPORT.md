# rupirate-sitemap — completion report

Loop worker verdict: **clean on all three bars.** Rich featured, production ready, clean docs. Ready for the coordinator to publish at 0.1.0. Not published, not pushed.

## Verdicts

- **Rich featured: yes.** All 20 gaps against Spatie `spatie/laravel-sitemap` v8 are built (images, videos, news, alternates, stylesheet, sort, splitting, grouped writing, writeToDisk, Sitemapable, lookups, SitemapGenerator, crawl depth, robots.txt, nofollow, concurrency, timeout/User-Agent, redirect targets, `<base href>`, crawl report), plus beyond-upstream extras (gzip, `validate()`, custom tags, sitemap index route). Details in `SITEMAP-FEATURES-REPORT.md`.
- **Production ready: yes.** 67 tests pass, 0 failed. Clippy 0 warnings (`--all-targets`). `cargo fmt --check` clean. `cargo publish --dry-run` passes (16 files packaged). Testbed `cargo check` passes.
- **Clean docs: yes.** README 88 lines (spec: 80-150). DOCUMENTATION.md 579 lines, full Laravel-docs-style guide, one running example throughout, all 33 TOC anchors verified against real headings. CHANGELOG 0.1.0 entry describes the full shipped feature set. 0 em-dashes, 0 testbed mentions in both files. Install snippets say 0.1.0.

## Tests: 12 before, 67 after

- Before: 8 unit + 4 integration + 1 doctest (1 ignored counted separately).
- After: 42 unit + 16 crawl integration + 7 package integration + 1 command/crawl integration + 1 doctest (2 ignored). All green, run several times; the redirect test (localhost vs 127.0.0.1) is stable across repeats.

## What was built and fixed

Built in this loop (upstream: Spatie `spatie/laravel-sitemap` v8, docs and source read live): see the features report for the full list of 20 gaps, the beyond-upstream extras, and the deliberately-not-built items (JavaScript execution, Guzzle options, Crawl-delay enforcement, robots.txt `Sitemap:` directives, PHP relative locs in split indexes).

Security and correctness findings, all proven live with throwaway tests before fixing (throwaway file deleted after proving; fixed behaviour is covered by permanent tests):

1. Off-site host smuggling (High). Same-host filter was a string prefix, so `https://example.com.evil.com/x` passed. Fixed with parsed host equality.
2. One dead link aborted the whole crawl (Medium). First fetch error returned `Err`. Fixed: failures are skipped and counted (`CrawlReport.failed`).
3. `..` / `.` segments not normalised (Low). Fixed in `resolve()`.
4. Non-HTTP schemes became garbage relative URLs (Low). Fixed: non-http(s) absolute URLs are rejected, case-insensitively.
5. Invalid XML characters emitted raw (Medium). Fixed: rendering drops them, `validate()` reports them, `to_xml()` is fallible.
6. No body-size cap (Low). Fixed: `max_body_bytes` (default 10 MiB, `Content-Length` pre-check).
7. Redirect targets bypassed the crawl checks (Medium, found in the second re-read). A redirect to another host or a filtered path leaked into the sitemap. Fixed: the final URL passes the profile and `should_crawl` before it is listed or followed.
8. Empty `loc` rendered as a `<url>` with no `<loc>` (Low). Fixed: rendering fails with `SitemapError::InvalidXml`.
9. The shared `SitemapIndex` service could not be mutated (Medium). Fixed: entries behind `Arc<RwLock<...>>`, `add_mut` / `set_stylesheet_mut`.
10. Uppercase URL schemes failed validation (Low). Fixed with one case-insensitive `is_http_url` helper.
11. `crawl` / `crawl_with_options` were not exported at the crate root. Fixed.

## Genuinely blocked or deliberately not built

- JavaScript execution: needs a Chrome binary and `rupirate-browsershot` at crawl time. Pages whose links only exist after JS runs are not discovered.
- Guzzle options: no generic options map in the framework HTTP client. Timeout, User-Agent, and concurrency cover the common cases.
- Crawl-delay: parsed and exposed on `RobotsRules`, not enforced by the concurrent crawler.
- Robots.txt `Sitemap:` directives: not read; only Allow/Disallow are enforced.
- PHP relative locs in split indexes: this crate writes absolute locs (`{base_url}/{chunk}`) as a deliberate improvement.
- Bodies without a `Content-Length` header are buffered fully before the size cap applies.
- Crawling runs inside the application context only; the framework HTTP client panics outside it.

## Design decisions (mine, not the user's)

- `to_xml()` returns `Result<String, SitemapError>`; render failures are typed errors, and the route maps them to 500.
- Namespaces are declared on `<urlset>` only when used; PHP always declares all four. Both are valid XML.
- Video tags capped at 32, like PHP. Split chunk naming replaces a trailing `.xml` / `.xml.gz`; a path with no `.xml` suffix gets `_{n}` before its extension.
- Grouped writing requires group files and the index to share one directory; violations fail before writing (`PathConflict`).
- Index locs in split/grouped indexes are absolute, unlike PHP's relative locs.
- A custom `CrawlProfile` replaces the same-host rule entirely, like PHP; the `should_crawl` closure composes after it.

## Files and commits

- Crate: `rupirate-sitemap/` (Cargo.toml, src, tests, README.md, DOCUMENTATION.md, CHANGELOG.md).
- Reports: `SITEMAP-FEATURES-REPORT.md`, `SITEMAP-COMPLETION-REPORT.md`.
- Local commit: `01ba1fb` (workspace commit for this crate only, plus reports). Nothing published to crates.io, nothing pushed to GitHub.
- `Cargo.lock` was NOT committed: its diff is 521 lines of workspace-wide churn from other work (unrelated packages added/removed), with only the `rupirate-sitemap` + `flate2` edge belonging to this loop. The lockfile on disk is consistent (sitemap entry lists `flate2`), and the coordinator's end-of-program snapshot will pick it up.

## Caveats (honest)

- Never run in a real app. All proofs are against local code and local test data (local HTTP servers on 127.0.0.1), SQLite only where a database is involved (none here), Redis never tested live.
- This audit is my own, not independent. No OIDC-style conformance run exists for this crate.
- Design decisions above are mine, not the user's. Nothing here was user-approved except the loop itself and the standing rules.
- `validate()` size check renders the sitemap a second time; `split_index` re-reads the URL list to count chunks. Both are minor inefficiencies, not correctness issues.
