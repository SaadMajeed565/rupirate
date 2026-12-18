# rupirate-crawler 0.1.0: completion report

Package: `rupirate-crawler`, first publish version 0.1.0. Upstream: `spatie/crawler`
(PHP). The full gap analysis is in `CRAWLER-FEATURES-REPORT.md`.

## Verdict

- Production ready: YES (evidence below).
- Rich featured: YES. Every upstream feature is built except the five
  deliberate omissions listed in the features report (Guzzle middleware,
  `dom()`, signal handling, PSR-7 response access, sitemap auto-discovery).
- Clean docs: YES. README 80 lines, DOCUMENTATION.md full guide, both to the
  two-file spec, 0 em-dashes, 0 testbed mentions, install snippets say 0.1.0,
  all 46 TOC links verified against real heading slugs.

## Evidence

- Tests: 61 passed, 0 failed (49 unit, 11 integration, 1 doctest).
  Was 10 tests (7 unit, 2 integration, 1 doctest) before this pass.
- `cargo clippy -p rupirate-crawler --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-crawler -- --check`: clean.
- `cargo publish -p rupirate-crawler --dry-run --allow-dirty`: passes
  (18 files packaged, 180.9 KiB).
- `cargo doc -p rupirate-crawler --no-deps`: no warnings.
- Testbed (`~/workspace/rupirate-testbed`): `cargo check` passes; it uses
  `Crawler`, `Observer`, and `Page`, all of which still compile unchanged.
- No new dependencies. `Cargo.toml` is unchanged: the crate still
  depends only on `reqwest`, `regex`, `url`, and `thiserror`.

## What was built

The crate was a 700-line single file with a sequential engine, one observer,
and no robots, profiles, queues, throttles, concurrency, fake mode, or
rendering support. It is now split into modules (`src/crawler.rs`,
`src/error.rs`, `src/observer.rs`, `src/parser.rs`, `src/profile.rs`,
`src/queue.rs`, `src/renderer.rs`, `src/robots.rs`, `src/throttle.rs`,
`src/types.rs`, `src/lib.rs`):

- Concurrent engine on scoped threads over a shared queue, with condvar
  wakeups, in-flight accounting, and poison-tolerant locking.
- `CrawlProfile` (`CrawlAllUrls`, `CrawlInternalUrls` with www/subdomain
  matching), `always_crawl` / `never_crawl` wildcard patterns.
- `robots.txt` (vendored parser), meta robots and `X-Robots-Tag` nofollow,
  `Crawl-delay`, opt-out.
- `Throttle` trait + `AdaptiveThrottle` (50ms to 5s defaults).
- `UrlParser` trait, `LinkUrlParser` (links, images, scripts, stylesheets,
  Open Graph images, `<base href>`, nofollow, link text, malformed URLs),
  `SitemapUrlParser`, kept `extract_links` unchanged.
- `CrawlQueue` trait + `ArrayCrawlQueue` with snapshot/restore for resuming
  crawls across executions, plus `limit_per_execution` and time limits.
- `FinishReason`, `CrawlProgress`, `found_urls`, `fake` mode,
  `should_stop_callback`, `on_will_crawl` / `on_crawled` / `on_failed` /
  `on_finished` callbacks.
- `JavaScriptRenderer` trait (`execute_javascript`); no browser bundled.
- Request config: Basic auth, proxy, custom headers, default scheme,
  MIME filtering, body cap.
- `Page` gained `headers`, `depth`, `found_on_url`, `link_text`,
  `resource_type`, and `response_time`. `CrawlReport` gained `finish_reason`.

## Security findings, all proven live and fixed

1. IPv4-mapped IPv6 SSRF bypass (NEW, found by red-team in this pass).
   `http://[::ffff:127.0.0.1]/` was not blocked: the old check never saw it
   as an IP literal at all, because `Url::host_str()` returns IPv6 literals
   with brackets (`"[::ffff:808:808]"`), which never parses as `IpAddr`.
   The check silently fell through to DNS resolution. Fixed by matching on
   `url.host()` (`Host::Ipv4` / `Host::Ipv6` / `Host::Domain`) and by
   checking the IPv4 inside mapped and compatible IPv6 addresses.
2. `::1` slipped through the mapped-address fix (NEW, found while fixing
   1). `Ipv6Addr::to_ipv4()` maps `::1` to the IPv4-compatible `0.0.0.1`,
   which the IPv4 checks call public. Fixed by checking loopback /
   multicast / unspecified before the IPv4 mapping.
3. Redirect to a non-HTTP(S) scheme when private hosts are allowed
   (NEW). The old redirect policy followed any scheme when
   `allow_private_hosts` was true. Fixed: `redirect_allowed` refuses
   non-HTTP(S) targets always.
4. `robots.txt` fetched even with `respect_robots(false)` (NEW). The
   post-fetch delay path consulted the robots delay unconditionally,
   causing a stray `robots.txt` request per page. Fixed: no robots fetch
   at all when robots are disabled. Proven by a test that counts
   `robots.txt` hits.
5. Time limit misreported when the last request overran it (NEW). A slow
   final request could exceed the time limit yet report `Completed`.
   Fixed: the final reason is re-checked after the workers join.
6. A crawl whose queue drained exactly at the page limit (NEW). The
   first worker-loop design reported `CrawlLimitReached`. Fixed:
   limits are checked after popping, drained queues win, and a popped
   item past a limit is requeued unprocessed for resume.
7. Robots agent groups merged instead of most-specific-wins (NEW). The
   first vendored parser merged rules from every prefix-matching group.
   Fixed: only the longest-token groups apply (RFC 9309).

## Other fixes in this pass

- Unclosed `<a>` tags dropped the link entirely. The URL is now kept,
  with no link text.
- `cargo publish` used `expect()` to build the HTTP client (a panic path).
  Client build failures (bad proxy, bad header) now return
  `CrawlerError::InvalidConfiguration`.
- `Regex::new` was compiled on every `extract_links` call; regexes are
  now `OnceLock` statics.
- `Observer` now requires `Send` (needed for the shared observer under
  concurrency). This is a breaking change for non-`Send` observers; see
  below.
- `Crawler` no longer derives `Debug`/`Clone` (trait-object fields);
  both are hand-written. Clones share the queue and the total time limit
  clock; the docs say so.

## Breaking changes (0.1.0, unpublished, so nothing shipped breaks)

- `Observer` requires `Send`. Any existing observer that is not `Send`
  no longer compiles.
- `Page` gained six public fields. Code constructing `Page` with a struct
  literal no longer compiles.
- `LinkUrlParser` (the engine's default parser) rejects `rel="nofollow"`
  links; the old engine used `extract_links`, which did not. `extract_links`
  itself is unchanged.
- Start URLs without a scheme now get the default scheme (`https`) instead
  of an `InvalidUrl` error.
- `robots.txt` is respected by default. Sites that disallow paths are now
  skipped unless the caller opts out.

## Design decisions (mine, not the user's)

- Concurrency defaults to 1, not upstream's 10. Sequential is
  deterministic and matches what this crate shipped. Raise with
  `concurrency(n)`.
- Body cap stays at 10 MiB (upstream default is 2 MiB); this crate
  shipped 10 MiB before.
- The robots parser is vendored into this crate instead of depending on
  `rupirate-robots-txt`, because that crate is unpublished and a
  dependency on it would block publishing crawler 0.1.0. The vendored
  parser matches the sibling's semantics except agent matching, which
  uses prefix tokens here and exact matching there.
- `CrawlProfile::should_crawl` takes `(url, base_url)`; upstream takes
  only the URL. The base is passed so the internal-URLs profile needs
  no construction-time base.
- `LinkUrlParser` emits URLs in document order; upstream groups them by
  resource type.
- `Page.links` lists only `Link` URLs; other resource types are crawled
  but only appear in `found_urls`.
- `time_limit` spans all `crawl` calls on one crawler (upstream
  semantics); the clock starts at the first call and never resets.
- No retry logic, no cookie store, no bundled JavaScript renderer.

## Unsure behaviors (for the user to verify)

- `Crawl-delay` is applied as a per-host minimum delay, not per-host
  scheduling; with concurrency above 1, two workers can still hit the
  same host inside the delay window.
- The `robots.txt` group matcher treats an agent token as a product
  prefix, which is more permissive than the sibling `rupirate-robots-txt`
  crate's exact matching. A group for `bot` would match a user agent
  starting with `bot`.
- `found_urls` returns pages in crawl order, which is non-deterministic
  above concurrency 1.
- `max_pages` counts failed requests (including malformed links) as
  processed; upstream counts attempted URLs the same way, but this was
  not verified against upstream source.

## Caveats (honest)

- The crate has never run in a real app. The audit was mine, not
  independent. The design defaults above are mine, not the user's.
- Database proofs do not apply (no database use); network proofs are
  against local test servers only. The public-internet paths (real DNS,
  real redirects, real `robots.txt` fetches) were verified by unit
  tests over IP literals and by code reading, not by crawling a live
  public site from this VM.
- Redis was never tested live (no Redis use in this crate).
- DNS rebinding TOCTOU remains: the SSRF check resolves the host, and
  the HTTP client resolves it again. A record that changes between the
  two can bypass the check. This is documented in Limitations.
- The vendored robots parser can drift from `rupirate-robots-txt`.
  If that crate is published first, this crate should depend on it and
  delete the vendored copy.
- The sibling `rupirate-medialibrary` copied the old SSRF guard. It has
  the same `host_str()` bracket bug for IPv6 literals (finding 1 above)
  and does not have the mapped-IPv6 check. That crate was not touched
  in this task; it needs the same fix.

## Files changed (this crate only)

- `rupirate-crawler/src/*.rs` (11 files, rewritten and split into modules)
- `rupirate-crawler/tests/crawl.rs` (9 integration tests, was 2)
- `rupirate-crawler/README.md` (rewritten to the two-file spec, 80 lines)
- `rupirate-crawler/DOCUMENTATION.md` (new, full guide)
- `rupirate-crawler/CHANGELOG.md` (0.1.0 entry)
- `rupirate-crawler/Cargo.toml` unchanged (no new dependencies).

## Ship status

NOT published to crates.io, NOT pushed to GitHub, per the task. Ready for
the user's ship approval: `cargo publish --dry-run` passes, docs say 0.1.0.

## Phase A quality sweep (batch F1, 2026-12-15) — 0.2.0 prepared, not published

Hostile re-read and DX pass. SSRF logic split to `src/ssrf.rs` with connect-time DNS filtering (proxy mode documented as trusted), expanded non-public ranges, bounded redirects (`max_redirects`, default 10) and discovered URLs (`max_discovered_urls`, default 100,000), concurrency clamped to 64, credentials/custom headers scoped to the start origin by default (`credentials_for_all_hosts` opts out), URL-embedded credentials stripped, hostile robots `Crawl-delay` and anchored patterns fixed, `<base href>`/entities/`srcset` parser fixes, body cap on fake/rendered bodies, `CrawlerError` non-exhaustive, `Page`/`CrawlUrl`/`ExtractedUrl` helpers added, `DOCUMENTATION.md` added to the published include list and the doubled-path docs link fixed. Facade constraint and the `rupirate-site-search` sibling constraint moved to 0.2. Caveats: proxy mode cannot filter DNS at connect time; cross-host redirects can still carry non-sensitive custom headers; the JS renderer is caller-supplied.
