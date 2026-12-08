# rupirate-site-search — Completion Report

Package #8 of the Phase 2 publish program. Upstream is Spatie
`spatie/laravel-site-search` (PHP v3); the official Rust port
`spatie-laravel-site-search` 0.1.6 was a second reference. Version
0.1.0, first publish. Nothing published to crates.io, nothing pushed
to GitHub in this task, per the program plan.

## Verdict

- **Production ready: yes.** Full suite passes, clippy 0 warnings,
  `cargo fmt --check` clean, `cargo publish --dry-run` passes,
  testbed builds with `cargo check`.
- **Rich featured: yes, against upstream minus the five documented
  gaps.** Crawling, profiles, HTML extraction, exclusion rules,
  snippets, pagination, custom properties, section links, and stale
  removal are all built and tested. The database driver, Meilisearch
  driver, queued refresh jobs, query-string normalization, and
  JavaScript rendering are not built; each is documented with its
  reason in SITE-SEARCH-FEATURES-REPORT.md and in Limitations.
- **Clean docs: yes.** README is 83 lines to the two-file spec,
  DOCUMENTATION.md is the full Laravel-docs-style guide, both with 0
  em-dashes and 0 testbed mentions. Install snippets say 0.1.0.

## Evidence

- Tests: 39 unit + 13 integration + 1 doctest = 53 passed, 0 failed.
  (Was 10 before the loop.)
- `cargo clippy --all-targets`: 0 warnings.
- `cargo fmt --check`: clean (pre-existing fmt failure in `search.rs`
  fixed first).
- `cargo publish --dry-run --allow-dirty`: passes; resolves
  `rupirate-crawler 0.1.0` from crates.io for the path dependency.
- Testbed `cargo check`: passes (testbed seeds its site-search index
  at boot through this crate).

## What the loop found and fixed

Re-read 1 (starting crate):

1. No crawling at all: the crate was a manual document index, not
   site search. Built the crawl layer on `rupirate-crawler`.
2. No profiles, no crawl commands, no HTML extraction, no snippets,
   no pagination, no custom properties, no section links, no
   exclusion rules. All built (see features report).
3. `cargo fmt --check` failed (2 diffs in `search.rs`).
4. No DOCUMENTATION.md; README was out of spec (no features list,
   no limitations, path-only install, no docs link).
5. Scoring had no occurrence cap: a keyword-stuffed page scored
   103 where an honest page scored 4. Capped at 10 per term per
   field, proven by test.
6. Repeated query terms inflated scores (`rust rust rust` scored
   3x). Terms are now deduplicated; 32-term cap added.
7. Struct commands `site-search:crawl` and
   `site-search:create-profile` were not registered: `app.discover`
   only picks up `#[command]` functions. Registered explicitly in
   the provider, as tenancy does.
8. `clap` is not a direct dependency: struct commands must use
   `laravel::console::clap`, as tenancy and permission do.

Re-read 2 (after the build), all proven live by failing tests first:

9. `decode_entities` dropped the text after the last entity
   (`"Details &amp; More"` slugified to `"details"`). Tail restored.
10. `collapse_whitespace` collapsed `&nbsp;` into a plain space.
    Non-breaking spaces are now preserved.
11. Snippet and highlight used byte indices into a lowercased copy:
    multi-byte text before a match (e.g. `İstanbul`) could panic on
    a non-char-boundary slice. Both rewritten char/word-based.
12. Section entry text was not indexed, so a term that only appeared
    under a heading never matched. Entry text now indexes at content
    weight.
13. `glob_match` was exponential-time recursion on `*`-heavy
    patterns. Rewritten iterative with one backtrack point.
14. Start URL with a trailing slash (`/docs/`) failed the exact
    path match, so the start page itself was excluded. Path base is
    now slash-normalized.
15. `application/xhtml+xml` pages were treated as non-HTML by the
    observer while the crawler treated them as HTML. Accepted now.
16. Meta description entities were not decoded (`&amp;` indexed as
    `amp`). Decoded in `handle_meta`.
17. An unclosed `<title>` swallowed the whole page into the title.
    `<body>` now closes it, as in HTML.
18. `CrawlConfig` had no serde defaults on scalar fields, so a
    hand-edited profiles file missing a field failed to load.
    Defaults added for every field.
19. Stale-page removal was O(n squared) string compares. Now a
    `HashSet` lookup.
20. `CrawlSite` silently preferred `--url` over a profile. Now
    documented in the command help.

Re-read 3 (final): no further findings. The loop ends clean.

## Red-team pass (local code and local test data only)

A local HTTP server on loopback serves a fixed site; every crawl in
tests opts into private hosts explicitly. Proven:

- `robots.txt` Disallow keeps `/private/secret` out of the index.
- Meta robots noindex, `X-Robots-Tag: noindex`, and
  `site-search-do-not-index` (even with value `false`) all suppress
  indexing.
- `script`, `style`, and `nav` words never enter the index.
- Non-HTML (`text/plain`) is fetched but not indexed.
- Non-200 pages are not indexed.
- Crawling a loopback URL without the private-host opt-in fails with
  "blocked non-public host".
- Non-HTTP start URLs (`ftp:`, `javascript:`, bare host) are
  rejected before any request.
- A failed crawl (connection refused) leaves the old index intact.
- Snippets escape page markup: `<script>` in content renders as
  `&lt;script&gt;` with `<em>` only around matches.
- Profile names reject `..`, spaces, uppercase, and 65+ chars.
- A 40-term query is capped at 32 terms; terms past the cap do not
  block a match.

## New dependencies (justified)

- `rupirate-crawler 0.1` (path; 0.1.0 live on crates.io): crawl
  engine with SSRF guards, robots.txt, throttles, redirect
  re-checks.
- `tokio 1` (`rt` only): `spawn_blocking` for the blocking crawl
  inside async console commands (medialibrary pattern).
- `url 2`: start-URL validation and same-origin/subtree checks.

No HTML parser dependency: the extractor is hand-written
(`src/html.rs`) and unit-tested.

## Breaking changes

None for published users: the crate was never published. For local
users of the pre-loop code: `Document` gained `description`,
`entries`, `extra`, and `date_modified` fields, so struct literals
that construct a `Document` field by field no longer compile; use
`Document::new(...)` plus the builder methods. `SearchResult`
gained `snippet`, `highlighted_snippet`, and `anchor` fields, and
the `GET /search` JSON now includes them. The route response stays
a JSON array.

## Design defaults (mine, not the user's)

See the end of SITE-SEARCH-FEATURES-REPORT.md. Headline ones: title
boost stays 3, occurrence cap 10, 32-term cap, crawl defaults
10,000 pages / depth 10 / 30 minutes / sequential / 100 ms delay,
snippets 40 words, profile slug rule as in tenancy.

## Unsure behaviors (for the user to verify)

- The in-memory index plus JSON files is the store; the database
  driver question is open (see features report).
- `search_ranked` builds snippets for every match before truncating
  to the limit; fine for small sites, wasteful for very large ones.
- Heading text is indexed at title weight but is not part of the
  snippet source, so a heading-only match shows the body's first 40
  words as its snippet.
- A corrupt profiles file loads as no profiles, silently.
- The provider registers `GET /search` unconditionally; it conflicts
  with an app's own `/search` route.

## Caveats (standing)

- Never run in a real app. The audit was mine, not independent.
- Design defaults are mine, not the user's.
- Database proofs are SQLite-only in this workspace; this crate
  uses no database, so that caveat does not apply to its tests.
- Redis was never tested live; this crate does not use Redis.
- No live crawl against a real site was run; all crawl proofs use a
  local loopback test server.

## Files changed (this crate only)

- `src/search.rs` (rewritten): Document fields, snippets,
  pagination, kind filter, caps, profiles registry.
- `src/crawl.rs` (new): CrawlConfig, SearchProfile, globs, crawl
  profile, observer, staged commit.
- `src/html.rs` (new): dependency-free HTML extractor.
- `src/http.rs`: `limit`/`page`/`kind` params, 1000-char query cap.
- `src/commands.rs`: `site-search:crawl`, `site-search:create-profile`,
  `site-search:profiles`.
- `src/provider.rs`: explicit struct-command registration.
- `src/config.rs`: profiles path, max crawl pages, crawl user-agent.
- `src/lib.rs`: module and type exports.
- `Cargo.toml`: `rupirate-crawler`, `tokio` (rt), `url`.
- `tests/package.rs`: 13 integration tests incl. local-site crawl
  and red-team cases.
- `README.md`, `DOCUMENTATION.md` (new), `CHANGELOG.md`.
- Reports: `SITE-SEARCH-FEATURES-REPORT.md`,
  `SITE-SEARCH-COMPLETION-REPORT.md`.

## Commit

Local commit SHA: `de62727f80ea8bbe7285ef9b813355b6ad952251` (code commit;
this report was filled in right after it).
