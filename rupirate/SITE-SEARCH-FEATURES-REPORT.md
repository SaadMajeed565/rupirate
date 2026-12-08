# rupirate-site-search — Features Report

Upstream: Spatie `spatie/laravel-site-search` (PHP, v3), the package the
crate README names as its model. The official Rust port
`spatie-laravel-site-search` 0.1.6 on crates.io was used as a second
reference for Rust-side behavior (exact-token search, occurrence caps,
noindex markers, crawl bounds). Feature list below is against PHP v3.

## Gaps found in the starting crate (0.1.0 pre-loop)

The starting crate was an in-memory document index only. It had no
crawling at all, which is the defining feature of the upstream
package ("crawl and index your entire site, a private Google search").

| # | Upstream feature | State before | Built in this loop |
|---|---|---|---|
| 1 | Crawl a site (concurrent fetching, link following) | Missing | Yes, on `rupirate-crawler` (`src/crawl.rs`) |
| 2 | Search profiles, multiple named indexes | Missing | Yes, `SearchProfile` + JSON profiles file |
| 3 | `site-search:create-profile`, `site-search:crawl` commands | Missing | Yes, plus `site-search:profiles` |
| 4 | HTML extraction (title, h1, description, headings, entries) | Missing | Yes, dependency-free extractor (`src/html.rs`) |
| 5 | Ignore content on URLs / do-not-crawl globs | Missing | Yes, `ignore_urls`, `do_not_crawl` |
| 6 | Ignore selectors (exclude subtrees from indexed text) | Missing | Yes, `ignore_selectors` (tag, `.class`, `#id`, `[attr]`) |
| 7 | `robots.txt`, robots meta noindex, `X-Robots-Tag` | Missing | Yes (robots.txt via crawler; meta + header in crate) |
| 8 | `site-search-do-not-index` marker | Missing | Yes |
| 9 | Highlighted snippets (`<em>`) | Missing | Yes, escaped HTML + plain snippet |
| 10 | Pagination with total count | Missing | Yes, `search_paged` / `SearchPage` |
| 11 | Custom properties on indexed pages | Missing | Yes, `Document::extra` |
| 12 | Section deep links (`url#anchor`) | Missing | Yes, `SectionEntry` + `url_with_anchor` |
| 13 | Title suffix stripping | Missing | Yes, `strip_title_suffixes` |
| 14 | Kind filtering | Missing | Yes, `search_kind`, `search_paged_kind`, `?kind=` |
| 15 | Stale-page removal on re-crawl | Missing | Yes, profile records indexed URLs |
| 16 | Failed crawl preserves old index | Missing | Yes, staged commit |
| 17 | Date modified on hits | Missing | Yes, `date_modified` from `Last-Modified` |
| 18 | Occurrence cap (keyword-stuffing defense) | Missing | Yes, 10 per term per field |
| 19 | Query term cap | Missing | Yes, 32 distinct terms |
| 20 | `GET /search` with limit/page/kind | Partial (no params) | Yes |
| 21 | Database driver (SQLite FTS5 / MySQL / Postgres) | Missing | No, see below |
| 22 | Meilisearch driver (synonyms, ranking rules) | Missing | No, see below |
| 23 | Queued jobs to refresh indexes | Missing | No, see below |
| 24 | Query-string normalization (`exclude_query_keys`) | Missing | No, see below |
| 25 | JavaScript rendering for JS-only sites | Missing | No, see below |

## Deliberately not built

- **Database driver (21).** PHP v3 made the database driver the
  default, and the official Rust port ships one. This crate keeps its
  in-memory index plus JSON files as its single store. A SQLite FTS5
  driver would be a second store with its own migrations, per-backend
  SQL, and transaction semantics, roughly doubling the crate. The
  framework already ships DB-backed model search
  (`laravel::search`), so a second full-text store is a future
  version's work, not a gap hidden in this one. Documented in
  Limitations.
- **Meilisearch driver (22).** Needs a running Meilisearch instance
  plus a client, and neither exists in this workspace. Synonyms and
  custom ranking rules come with it, so they are not built either.
  Documented in Limitations.
- **Queued jobs (23).** Refreshing an index from a queued job needs
  the app's queue and a job that survives a process restart, but the
  index itself is per-process memory: a job in another process would
  fill a different index. Queued refresh only makes sense together
  with the database driver, so it waits for that.
- **Query-string normalization (24).** The official Rust port sorts
  and filters query keys so `?page=2` and `?utm_source=x` do not
  create duplicate documents. This crate indexes each distinct URL
  as its own document, so `/page?sort=asc` and `/page?sort=desc`
  are two documents. Documented in Limitations.
- **JavaScript rendering (25).** The crawler crate has a
  `JavaScriptRenderer` hook, but there is no headless browser in
  this workspace to drive it. Server-rendered HTML only.

## Overlap with the framework search module

The framework ships `laravel::search`: model-bound full-text search
with database/Meilisearch/Typesense/Turbopuffer engines, sync on
model writes, filters, sorting, and embeddings. This crate duplicates
its `Searchable` name (a different trait: this one turns a value into
a `Document`) and its token-search idea, but adds what the framework
does not have: crawling rendered HTML pages, HTML extraction,
snippets, profiles, kind filtering on arbitrary documents, and the
public `GET /search` route. The framework cannot crawl a site, and
this crate cannot search models with filters or embeddings. Both
are documented in DOCUMENTATION.md so the reader picks the right one.

## New dependencies

- `rupirate-crawler 0.1` (path, published 0.1.0 on crates.io): the
  crawl engine. It brings SSRF guards, `robots.txt`, throttles,
  redirect re-checks, and link extraction. Same path-dep pattern as
  `rupirate-pdf` to `rupirate-browsershot`.
- `tokio 1` (features `rt` only): `spawn_blocking` for the blocking
  crawl inside async console commands. Same pattern as
  `rupirate-medialibrary`.
- `url 2`: start-URL validation and same-origin/path-subtree checks.

No HTML parser dependency was added. The extractor in `src/html.rs`
is hand-written and fully unit-tested, so the crate stays light.

## Design defaults (mine, not the user's)

- Title boost stays 3 (existing default); the official Rust port
  uses 8.
- Per-field per-term occurrence cap 10, max 32 distinct query terms
  (both mirror the official Rust port).
- Crawl defaults: 10,000 pages, depth 10, 30 minutes, 1 page at a
  time, 100 ms delay, `robots.txt` honored, private hosts blocked.
- Snippets are 40 words around the first match.
- Crawled documents use the page URL as id, kind `page`, and a
  `profile` extra property when crawled through a profile.
- Profile names follow the tenant-id slug rule from tenancy
  (`[a-z0-9][a-z0-9_-]*`, max 64).
- The `GET /search` route keeps its array response for backward
  compatibility; totals are available through `search_paged` in Rust.
