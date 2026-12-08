# rupirate-sitemap — features report

Upstream: Spatie `spatie/laravel-sitemap` v8 (PHP docs and source read live
2026-12-08: introduction, generating-a-sitemap, manually-creating-a-sitemap,
creating-a-sitemap-index, sorting-urls, splitting-large-sitemaps,
grouping-urls-into-multiple-sitemaps, images, videos, news, alternates,
sitemapable-models, writing-to-disks, scheduled-generation, crawl-profiles,
filtering-urls, configuring-the-crawler, adding-an-xsl-stylesheet, plus
`src/Sitemap.php`, `src/SitemapGenerator.php`, `src/SitemapIndex.php`,
`src/Tags/Url.php`, `src/Tags/Video.php`, `src/Tags/News.php`, and the Blade
templates `sitemap`, `url`, `image`, `video`, `news`). Cross-checked against
Spatie's Go port (`laravel-sitemap-go`, pkg.go.dev) and Rust port
(`spatie_sitemap`, docs.rs).

## What the crate already had (baseline, 12 tests)

- `Sitemap` builder: `add` / `add_url` / `add_all`, dedup by `loc`,
  defaults from config, `to_xml`, `save`; `Url` with
  lastmod/changefreq/priority (priority clamped 0.0-1.0).
- `SitemapIndex` for `<sitemapindex>` documents.
- Same-host sequential crawler (`crawler::crawl`): follows links, skips
  non-HTML and asset URLs, stops after `crawl_max_pages`.
- `GET /sitemap.xml` route, `sitemap:generate` command (`--output`,
  `--crawl`).
- Config section: base URL, default changefreq/priority, path,
  crawl max pages.

## Gaps against upstream (all built in this loop)

1. **Image tags** — `Url::addImage(loc, caption, geo_location, title,
   license)` had no equivalent. Built: `Image` struct + `Url::add_image`,
   `<image:image>` rendering, `image:` namespace declared only when used.
2. **Video tags** — `Url::addVideo(...)` had no equivalent. Built: `Video`
   struct (thumbnail/title/description/content_loc/player_loc, options,
   allow/deny with `relationship` attributes, tags capped at 32 like PHP),
   `<video:video>` rendering. PHP throws when neither content nor player
   loc is given; the Rust build fails rendering with
   `SitemapError::InvalidVideo` instead.
3. **News tags** — `Url::addNews(...)` had no equivalent. Built: `News`
   struct (publication name/language/title/publication date, options),
   `<news:news>` rendering, `News::OPTION_ACCESS_*` / `OPTION_GENRES_*`
   constants matching PHP.
4. **Alternate language versions** — `Url::addAlternate(url, locale)` had
   no equivalent. Built: `Alternate` + `Url::add_alternate`, `<xhtml:link
   rel="alternate" hreflang href>` rendering.
5. **XSL stylesheet** — `setStylesheet()` on `Sitemap` and `SitemapIndex`
   had no equivalent. Built: builder + config (`SITEMAP_STYLESHEET`),
   `<?xml-stylesheet?>` processing instruction, propagated to chunk
   sitemaps and the generated index on split (like PHP).
6. **sort()** — alphabetical, case-sensitive sort had no equivalent.
   Built: `sort()` (builder) + `sort_mut()` (shared service).
7. **maxTagsPerSitemap / splitting** — splitting a sitemap over the
   limit into `sitemap_0.xml`, `sitemap_1.xml`, … with an index at the
   requested path had no equivalent. Built on `Sitemap::save` /
   `write_to_disk` and on the generator. Index locs are absolute
   (`{base_url}/{chunk}`), where PHP writes relative locs; this is a
   deliberate improvement, documented.
8. **Grouped writing** — `writeToFile(closure)` grouping URLs into
   several files plus an optional index (`sitemapIndexPath`) had no
   equivalent. Built: `Sitemap::write_grouped_to_file` and
   `SitemapGenerator::write_grouped_to_file`; empty path excludes a URL,
   groups over the limit split into numbered files, colliding group /
   chunk / index paths fail before writing (`SitemapError::PathConflict`).
9. **writeToDisk** — writing to a named filesystem disk had no
   equivalent. Built: `Sitemap::write_to_disk` / `SitemapIndex::write_to_disk`
   over `laravel::storage::disk`. PHP's `$public` visibility flag has no
   Rust equivalent: visibility comes from the disk's own configuration.
10. **Sitemapable** — models adding themselves via `toSitemapTag()` had
    no equivalent. Built: `Sitemapable` trait + `SitemapTag` enum
    (`Url` / `Loc` / `Many`) + `Sitemap::add_sitemapable` /
    `add_sitemapables`.
11. **hasUrl / getUrl, hasSitemap / getSitemap** — lookups had no
    equivalent. Built on both types. Also `Url::path()`,
    `Url::segment(n)` (1-based), `Url::segments()`, used by upstream
    `hasCrawled` examples.
12. **SitemapGenerator builder** — the crate had only a bare `crawl`
    free function. Built: `SitemapGenerator::create(url)` /
    `from_sitemap(sitemap)` with `should_crawl`, `has_crawled`,
    `set_concurrency` (default 10, like PHP), `set_maximum_crawl_count`,
    `set_max_depth`, `ignore_robots` / `respect_robots`, `user_agent`,
    `timeout_secs`, `max_tags_per_sitemap`, `sitemap_index_path`,
    `get_sitemap`, `write_to_file`, `write_grouped_to_file`,
    `write_to_disk`. Plus a `CrawlProfile` trait (`should_crawl`) with a
    same-host default profile, mirroring PHP's configurable crawl profile.
13. **Crawl depth** — `configureCrawler(depth(3))` had no equivalent.
    Built: `max_depth` in `CrawlOptions` / generator / config
    (`SITEMAP_CRAWL_MAX_DEPTH`, 0 = unlimited).
14. **robots.txt** — spatie/crawler respects robots.txt by default
    (opt out with `ignoreRobots()`); this crate ignored it entirely.
    Built: compact `robots.rs` parser (same semantics as the workspace
    sibling `rupirate-crawler`: most-specific agent group wins, longest
    matching rule wins, `Allow` beats `Disallow` on a tie, `*` and `$`
    patterns), fetched once per crawl, fail-open on fetch failure.
    `Crawl-delay` is read but not enforced (documented).
15. **nofollow** — spatie/crawler skips `rel="nofollow"` links and does
    not follow links from pages with meta robots `nofollow` /
    `X-Robots-Tag: nofollow`. Built: anchor-level `rel` parsing in the
    link extractor, meta robots + `X-Robots-Tag` check per page.
16. **Crawl concurrency** — PHP defaults to 10 concurrent requests;
    this crate fetched strictly one page at a time. Built: wave-based
    concurrent fetching with `laravel::task::map` (bounded concurrency,
    results in queue order so output order is deterministic, and the
    app context is carried into each fetch).
17. **Request timeout and User-Agent** — the crawler sent no timeout
    and no User-Agent, so one hung server hung the crawl. Built:
    10 s per-request timeout and `rupirate-sitemap/0.1.0` User-Agent by
    default, both configurable (`SITEMAP_CRAWL_TIMEOUT_SECS`,
    `SITEMAP_USER_AGENT`).
18. **Redirect targets** — the crawler recorded the requested URL even
    when the server redirected. Built: the final URL after redirects
    (`Response::url()`) is what enters the sitemap.
19. **`<base href>`** — relative links were resolved against the page
    URL even when the page declared `<base href>`. Built: the base
    href is honoured when present and absolute.
20. **Crawl report** — the report only had `visited` / `found`. Built:
    `failed` (fetch errors, no longer fatal) and `skipped_robots`
    counts.

## Security / correctness findings (all proven live first)

1. **Off-site host smuggling (High).** The same-host filter was
   `absolute.starts_with(&origin)`, a string prefix. `resolve()` hands
   back absolute URLs unchanged, so `https://example.com.evil.com/x`
   and `https://example.com@evil.com/` passed the filter and would be
   fetched and listed in the sitemap. Proven with the throwaway test
   `proof_prefix_host_check_is_a_string_prefix`. Fixed: host parsed
   and compared for equality (case-insensitive, userinfo and port
   stripped).
2. **One dead link aborted the whole crawl (Medium).** The first fetch
   error returned `Err(CrawlFailed)` and every page after it was never
   reached. Proven end to end against a local server with
   `proof_one_dead_link_aborts_the_whole_crawl`. Fixed: fetch failures
   are skipped and counted (`report.failed`); `crawl` returns the
   report directly.
3. **`..` / `.` segments not normalised (Low).** `../up` from
   `/blog/post` became `https://example.com/blog/../up` in the sitemap.
   Proven by `proof_dotdot_segments_are_not_normalised`. Fixed: path
   segments are normalised during resolution.
4. **Non-HTTP schemes became garbage relative URLs (Low).**
   `ftp://files.example.com/x` became
   `https://example.com/blog/ftp://files.example.com/x` and was queued
   for fetching. Proven by `proof_ftp_link_becomes_garbage_relative_url`.
   Fixed: any absolute URL whose scheme is not http/https is rejected,
   and scheme matching is case-insensitive.
5. **Invalid XML characters emitted raw (Medium).** `escape_xml` did not
   strip characters illegal in XML 1.0, so a control character in a
   `loc` produced output no XML reader can parse. Proven by
   `proof_control_chars_pass_through_to_xml`. Fixed: rendering strips
   XML-invalid characters and `validate()` reports each one; rendering
   is now fallible (`to_xml() -> Result<String, SitemapError>`).
6. **No body-size cap (Low).** The crawler buffered any response body
   before extracting links, so one huge page could exhaust memory.
   Fixed: pages over `max_body_bytes` (default 10 MiB, via
   `Content-Length` pre-check) are listed but their links are not
   followed.

## Beyond upstream (documented as extras, not gaps)

- **gzip.** Upstream PHP has no gzip support (verified in
  `Sitemap.php` / `SitemapGenerator.php`: no `gz` handling anywhere).
  sitemaps.org allows `.xml.gz`, so `save` / `write_to_disk` gzip the
  output when the path ends in `.gz` (via `flate2`), including split
  chunks and the index. `Sitemap::to_gzip()` returns gzipped bytes.
- **validate().** Upstream PHP has no sitemap validation. Added
  `Sitemap::validate()` / `SitemapIndex::validate()` returning
  `Vec<ValidationIssue>` (error/warning): empty or relative `loc`,
  `loc` over 2048 chars, bad `lastmod` format, invalid XML characters,
  video without content/player loc, empty image/news locs, invalid
  custom-tag or option names, over 50,000 URLs, over 50 MB uncompressed.
- **Custom tags.** Upstream PHP has no free-form custom-tag API (the
  only open-ended elements are the video/news `options` maps, which are
  built here). Added `Url::add_custom_tag(name, value)` as a validated
  escape hatch for other extensions; names must be valid XML element
  names or rendering fails.
- **Sitemap index route.** PHP returns the index from a user-written
  route. Built: the provider registers a shared `SitemapIndex` service
  and serves `GET /sitemap-index.xml` when `SITEMAP_SERVE_INDEX` is
  true (default false).

## Deliberately not built

- **JavaScript execution.** Upstream runs headless Chrome via
  spatie/browsershot when `execute_javascript` is set. Not built: it
  needs a Chrome binary and the `rupirate-browsershot` crate at crawl
  time; the sitemap crawler is a plain HTTP client. Documented as a
  limitation; pages whose links only exist after JS runs are not
  discovered.
- **Guzzle options.** Upstream passes arbitrary Guzzle options
  (cookies, proxies, certificates). Not built: the framework HTTP
  client exposes timeout, retries, and transport configuration, but
  there is no generic options map in this crate; timeout, User-Agent,
  and concurrency cover the common cases.
- **Crawl-delay enforcement.** The value is parsed from robots.txt and
  exposed on `RobotsRules`, but the concurrent crawler does not sleep
  between requests to honour it. Documented as a limitation.
- **Sitemap `Sitemap:` directives in robots.txt.** Not read; the
  crawler only enforces Allow/Disallow.
- **PHP's relative locs in split indexes.** PHP writes chunk locs like
  `sitemap_0.xml` (relative). This crate writes absolute locs
  (`{base_url}/sitemap_0.xml`); deliberate improvement, documented.

## Second loop (2026-12-08, re-read round)

The full re-read found four more issues, all fixed with tests:

7. **Redirect targets bypassed the crawl checks (Medium).** After a
   fetch, the final URL after redirects was added to the sitemap
   without re-checking the crawl profile or the `should_crawl`
   filter. A same-host page that 301s to another host (or to a path
   the caller's filter excludes) leaked the target into the sitemap.
   Proven live with the integration test
   `crawl_redirect_targets_must_pass_the_same_checks` (redirect to
   `localhost` from a `127.0.0.1` seed, and a redirect to `/admin`
   excluded by `should_crawl`). Fixed: the final URL passes
   `profile_allows` and `should_crawl` before it is listed or its
   links are followed. Same-host redirects still list the target
   (covered by the existing `crawl_records_the_redirect_target`
   test).
8. **An empty `loc` rendered as a `<url>` with no `<loc>` (Low).**
   `render_url` silently omitted the tag, producing a sitemap no
   search engine accepts, and `SitemapIndex::to_xml` rendered an
   empty entry as `<loc></loc>`. Fixed: rendering now fails with
   `SitemapError::InvalidXml` for an empty `loc` in both types.
   Sub-element empties (image loc, news fields) stay validation
   errors, reported by `validate()`.
9. **The shared `SitemapIndex` service could not be mutated (Medium).**
   `SitemapIndex` held a plain `Vec`, so `add` (consuming) could not
   run through the `Inject` handle the provider registers, and the
   `/sitemap-index.xml` route could never see entries added at
   runtime. Fixed: entries and stylesheet now sit behind
   `Arc<RwLock<...>>` like `Sitemap`, with `add_mut` /
   `set_stylesheet_mut` for in-place use. `stylesheet()` now returns
   `Option<String>` instead of `Option<&str>`.
10. **Uppercase URL schemes failed validation (Low).** `validate_url`,
    `SitemapIndex::validate`, and `add_url_mut` only recognised
    lowercase `http://` / `https://`, while schemes are
    case-insensitive and the crawler already accepted them. Fixed:
    one `is_http_url` helper (case-insensitive) used in all three
    places. Index validation also gained the host check
    (`host_of` is `None` for a malformed authority).
11. **Missing crate-root exports.** `crawl` and `crawl_with_options`
    were only reachable as `rupirate_sitemap::crawler::crawl`. Fixed:
    re-exported at the crate root alongside the other crawler items.

Also fixed in this round: a stale line in this report (item 16 said
`tokio::task::JoinSet`; the crawler uses `laravel::task::map`).
Clippy `type_complexity` warnings on the callback fields were fixed
with `ShouldCrawlFn` / `HasCrawledFn` type aliases (also exported).
`tests/package.rs` gained coverage for the full config defaults, the
`--sort` flag, the 500-on-render-error route, and the registered
`SitemapIndex` / `SitemapGenerator` services; a new
`tests/command_crawl.rs` (own binary, to isolate env vars) covers
`sitemap:generate --crawl` end to end and the index route.

## Design decisions (mine, not the user's)

- `to_xml()` now returns `Result<String, SitemapError>`; rendering
  failures (invalid video, invalid option/custom-tag names, invalid XML
  characters that cannot be stripped) are typed errors, matching the
  `rupirate-feed` precedent. The HTTP route maps a render error to 500.
- Namespaces (`xhtml:`, `image:`, `video:`, `news:`) are declared on
  `<urlset>` only when the sitemap actually uses them; PHP always
  declares all four. Both are valid XML.
- `Video` tags are capped at 32, like PHP's `array_slice($tags, 0, 32)`.
- Split chunk naming replaces a trailing `.xml` (or `.xml.gz`) with
  `_{n}.xml` (or `_{n}.xml.gz`); a path with no `.xml` suffix gets
  `_{n}` inserted before its extension (PHP would write every chunk to
  the same path in that case).
- Grouped writing requires group files and the index file to share one
  directory; otherwise `SitemapError::PathConflict` is returned before
  anything is written.
- The crawler runs inside the application context only: the framework
  HTTP client panics outside it, so `crawl` / `SitemapGenerator` must
  run in a request, command, or `Application::scope` (documented).
