# rupirate-robots-txt — features report

Upstream: Spatie `spatie/robots-txt` (PHP) and its Rust port
`spatie/robots-txt-rust` (v1.0.3). Both were read in full (source, not
just docs) and the crate was built to match them. The starting point was
a 429-line parser/generator with 8 tests: `RobotsTxt::parse`,
`is_allowed`, a string `crawl_delay` per group, `sitemaps`, `to_text`,
and a builder. No URL handling, no meta tags, no headers, no HTTP.

## What was built

### RobotsTxt parsing and matching (`src/txt.rs`)

- `allows` / `allows_for` accept a path or a full URL. The query string
  is part of the match (even an empty `?`), the fragment is ignored, and
  a URL without a path is checked as `/`. `is_allowed` now routes
  through the same check, so it accepts full URLs too.
- Group selection is upstream's: exact agent match after trimming and
  lowercasing, wildcard fallback, and independent Allow/Disallow
  selection. An exact group without Allow entries falls back to the
  wildcard group's Allows; an exact group without Disallow entries does
  not fall back to the wildcard group's Disallows.
- Repeated groups replace the agent's earlier rules (delay kept unless
  re-set), matching PHP's per-map reset and the Rust port's clear.
- `crawl_delay()` / `crawl_delay_for()` return the delay as written
  (`Option<&str>`), with wildcard fallback. The old
  `crawl_delay(agent) -> Option<f64>` signature is gone; see the
  completion report.
- `why_disallows(path, agent)` returns `None` when allowed, otherwise
  `Disallow { user_agent, base_path }` reasons, specific group first,
  by literal prefix.
- `with_partial_matches()` / `exact_matches_only()` and
  `ignore_global_group()` / `include_global_group()`, consuming
  setters like upstream.
- `read_from` (fail-open) / `try_read_from` (returns `Error`) load a
  local file or HTTP(S) URL. `new` / `create` / `content()` match the
  Rust port.
- Directives without a colon (`User-agent *`, `Disallow /admin`) are
  accepted. Inline comments are stripped (PHP and RFC 9309).
- The glob matcher is upstream's backtracking algorithm, fixing a
  proven bug in the old segment matcher: `/a*b$` against `/aXbYb`
  wrongly allowed. A `*` never crosses a newline, and `$` also matches
  before a final newline (PCRE behaviour, as upstream).
- The builder reuses one group per agent, rejects newlines and carriage
  returns in agents, patterns, and sitemap URLs (output injection),
  rejects non-finite crawl delays, and keeps `crawl_delay(f64)` so the
  testbed's `robots()` handler still compiles unchanged.
- Sitemap collection is kept from the first version (upstream does not
  collect sitemaps) and `to_text` round-trips decisions, delays, and
  sitemaps (covered by proptest).

### RobotsMeta (`src/meta.rs`)

- `create` finds the first `<meta name="robots">` tag: single quotes,
  mixed case, and line breaks inside the tag work; attributes in a
  different order do not match. Only `noindex` / `nofollow`
  substrings count; `none` is not expanded, matching upstream.
- `may_index` / `may_follow` / `noindex` / `nofollow`, plus
  `read_from` for a file or URL.
- Extension beyond upstream: agent-specific tags
  (`<meta name="googlebot" content="noindex">`) are recorded, with
  `may_index_for` / `may_follow_for` / `noindex_for` / `nofollow_for`
  falling back to the global tag. Implemented with a manual scanner,
  no regex dependency, so there is no regex-denial-of-service surface.

### RobotsHeaders (`src/headers.rs`)

- `create` parses raw `X-Robots-Tag` lines, `from_pairs` takes
  name/value pairs including repeats, `read_from` fetches headers
  from a URL.
- `may_index` / `may_follow` / `noindex` / `nofollow` / `none`, each
  with a `_for(agent)` variant. Header names and directives are
  case-insensitive, agent keys are case-sensitive, the last header for
  an agent replaces earlier ones, and a specific agent's directives
  replace the global ones entirely. Faithful port of upstream.

### Robots checker (`src/robots.rs`)

- `Robots::create`, `user_agent`, `with_txt`, `with_txt_from`
  (fail-open), `may_index`, `may_index_for`, `may_follow_on`.
- Discovery builds `/robots.txt` on the page's origin (scheme, host,
  port kept; credentials, query, fragment dropped). A denied
  robots.txt short-circuits the page request. An unreadable robots.txt
  is treated as empty; an unreadable page returns an error.
- HTTP is blocking reqwest with a 60-second timeout and at most ten
  redirects, the same client the workspace sibling rupirate-crawler
  uses.

### Shared loading and limits (`src/lib.rs`)

- `read_source` is shared by `RobotsTxt`, `RobotsMeta`,
  `RobotsHeaders`, and `Robots`. HTTP sends a User-Agent header
  (`rupirate-robots-txt` by default).
- Every source read is capped at 500 KiB (512,000 bytes, RFC 9309
  section 2.3). Larger sources return `Error::TooLarge` instead of
  being buffered. Local files must be UTF-8; HTTP bodies are decoded
  lossily because pages in the wild are not always UTF-8.
- `Error` has `Io`, `Http`, `Url`, and `TooLarge` variants.
  `RobotsTxtError` is kept as a type alias for compatibility.

## Deliberately not built (with reasons)

- Upstream PHP turns unknown directives into literal path rules: a
  `Sitemap:` line becomes a disallow pattern for the sitemap URL, and
  a `Crawl-delay:` line becomes `elay: 5`. The Rust port copies this.
  This crate ignores unknown directives instead. The garbage rules can
  never match a normalized path, and copying them would pollute
  `to_text` output with nonsense rules. Documented in README and
  DOCUMENTATION.md.
- Upstream does not strip inline comments in its Rust port (the PHP
  package does strip them). This crate strips them, following PHP and
  RFC 9309.
- Upstream's exact-Allow short-circuit compares the rule against the
  raw input, so the same rule behaves differently for a path and a
  full URL. This crate compares against the normalized request URI,
  so both forms agree. Documented.
- Upstream's `why_disallows` does not normalize the agent argument,
  so `why_disallows(path, "Googlebot")` misses the googlebot group.
  This crate lowercases and trims the agent, like `allows_for` does.
- Upstream's Rust port accepts directive names by prefix, so
  `DisallowX:` would count as a Disallow line. This crate requires
  the exact directive name.
- No async API. Upstream is blocking too; async callers use a
  blocking worker.
- No private-network (SSRF) filtering on fetched URLs. Upstream
  explicitly does not filter either; the docs warn to fetch only
  trusted URLs.
- No `Host:`, `Clean-param:`, `Request-rate:`, or other Yandex-style
  directives. Upstream Spatie does not support them either.

## New dependencies (justified)

- `reqwest 0.12` (`blocking`, `rustls-tls`): the `Robots` checker and
  `read_from` need blocking HTTP with TLS. Same crate and features
  the workspace sibling rupirate-crawler already uses; already in
  the workspace lockfile.
- `url 2`: origin parsing for robots.txt discovery. Also already in
  the lockfile. No regex dependency was added (meta tags are scanned
  by hand).

## Verification

- 53 tests pass (38 unit including 2 proptests, 6 `Robots` integration
  with 1 ignored live test, 8 file-loading integration, 1 doctest).
  Before the loop: 8 unit + 1 doctest.
- Differential check against CPython `urllib.robotparser` on 1,200
  generated wildcard-only cases: 0 mismatches on the 408 cases
  without `*` or `$`. All 133 mismatches involve `*` or `$`, where
  robotparser is literal-prefix only and not RFC 9309. See the
  completion report.
- Clippy 0 warnings, `cargo fmt --check` clean, `cargo publish
  --dry-run` passes, testbed `cargo check` passes.
