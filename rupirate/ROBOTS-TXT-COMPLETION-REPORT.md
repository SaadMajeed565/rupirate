# rupirate-robots-txt — completion report

Loop worker report. No crates.io publish and no GitHub push were done
in this loop; the coordinator handles publishing.

## Verdict

- Rich featured: YES. The crate now covers the whole upstream surface
  (Spatie `spatie/robots-txt` PHP and `spatie/robots-txt-rust` v1.0.3,
  both read in full from source): parsing, URL-aware allow checks,
  crawl delays, sitemaps, partial matching, global-group control,
  file/URL loading, generation, robots meta tags, X-Robots-Tag
  headers, and the `Robots` page checker. Details and deliberate
  divergences are in `ROBOTS-TXT-FEATURES-REPORT.md`.
- Production ready: YES. Full suite green, clippy 0, fmt clean,
  publish dry-run passes, testbed builds.
- Clean docs: YES. README 80 lines, DOCUMENTATION.md 452 lines, both
  to the two-file spec, 0 em-dashes, 0 testbed mentions, TOC slugs
  verified against headings.

## Tests

- Before: 8 unit + 1 doctest.
- After: 53 passed, 0 failed, 1 ignored (live example.com check in
  `tests/robots.rs`, needs network): 38 unit (including 2 proptests),
  6 `Robots` integration, 8 file-loading integration, 1 doctest.
- `cargo clippy --all-targets`: 0 warnings. `cargo fmt --check`:
  clean. `cargo publish --dry-run`: passes. Testbed `cargo check`:
  passes (it uses `RobotsTxtBuilder` with `crawl_delay(10.0)`, which
  still compiles unchanged).

## What was built and fixed

Built: `RobotsMeta` (`src/meta.rs`), `RobotsHeaders`
(`src/headers.rs`), `Robots` page checker (`src/robots.rs`), URL-aware
`allows` / `allows_for`, `why_disallows`, `with_partial_matches`,
`exact_matches_only`, `ignore_global_group` / `include_global_group`,
`read_from` / `try_read_from`, `content()`, string crawl delays with
wildcard fallback, a 500 KiB source size cap (`Error::TooLarge`),
and new deps `reqwest 0.12` (blocking, rustls-tls) and `url 2`,
both already in the workspace lockfile.

Security findings, all proven live with throwaway tests before
fixing (probes deleted after the run):

1. Anchored glob backtracking bug (real bug): the old segment matcher
   took the first occurrence of the final segment, so `/a*b$` against
   `/aXbYb` wrongly allowed. Fixed with upstream's backtracking
   matcher; regression test added.
2. Independent allow/disallow selection (upstream divergence):
   an exact group disallowing `/admin` ignored the wildcard group's
   longer Allow `/admin/public`. Now the wildcard Allow wins, per
   upstream.
3. Repeated groups merged instead of replacing: a second `User-agent:
   *` group kept the first group's rules. Now it replaces them
   (delay kept unless re-set).
4. Crawl-delay had no wildcard fallback: `crawl_delay("Googlebot")`
   returned `None` when only the wildcard group had a delay. Now
   returns the wildcard delay, as a string.
5. Full URLs were treated as literal paths: `is_allowed("*",
   "https://example.com/private/f")` wrongly allowed. URL
   normalization (`request_uri`) added.
6. Directives without a colon (`User-agent *`, `Disallow /admin`)
   were silently ignored. Now accepted, matching upstream.
7. Builder output injection: a pattern containing `\n` smuggled a
   fake directive line into generated output. Builder methods now
   panic on newline or carriage return in agents, patterns, and
   sitemap URLs; non-finite crawl delays panic too.

Red-team differential: 1,200 generated cases checked against
CPython `urllib.robotparser`. 0 mismatches on the 408 cases without
`*` or `$`. All 133 mismatches involve `*` or `$`, where robotparser
is literal-prefix only (`RuleLine.applies_to` is `startswith`) and
first-match-wins, not RFC 9309. Our crate follows RFC 9309 / Google /
Spatie semantics there, so no change was made.

## Breaking changes (0.1.0, unpublished, no external users)

- `crawl_delay(agent) -> Option<f64>` is now `crawl_delay() ->
  Option<&str>` (wildcard) and `crawl_delay_for(agent) ->
  Option<&str>`, matching upstream's string-preserving API.
- `RobotsTxtError` is now named `Error` (upstream's name); the old
  name is kept as a type alias.
- Nothing in the workspace used either old name except the testbed's
  builder call, which is unchanged. Verified by grep and by the
  testbed `cargo check`.

## Genuinely blocked / deliberately not built

- No async API (upstream is blocking too).
- No private-network filtering on fetched URLs (upstream does not
  filter either); docs warn to fetch only trusted URLs.
- No `Host:` / `Clean-param:` / `Request-rate:` directives; upstream
  Spatie does not support them either.
- The PHP garbage-path quirk (unknown directives parsed as literal
  path rules), the Rust port's kept inline comments, the raw-input
  exact-Allow comparison, and the unnormalized `why_disallows`
  agent were deliberately not copied; each is documented in
  `ROBOTS-TXT-FEATURES-REPORT.md` and in DOCUMENTATION.md.
- The workspace siblings rupirate-crawler and rupirate-sitemap vendor
  their own robots parsers and can drift from this crate. Out of
  scope for this loop; not changed.

## Docs

- README.md: 80 lines (was 37, with stale "Not on crates.io yet"
  and a pointer to a `tests/` directory that did not exist).
  Install snippet says `rupirate-robots-txt = "0.1.0"`.
- DOCUMENTATION.md: 452 lines, new. Running example is a blog at
  `https://example.com`, used consistently. Source file names are
  given at the start of each feature section.
- CHANGELOG.md: 0.1.0 entry rewritten to describe the release.
  Version stays 0.1.0; the coordinator publishes at 0.1.0.

## Open questions / unsure behaviours (for the user)

- The builder panics on newline/control values instead of returning
  a `Result`. That was my default; a `Result`-returning builder
  would be a bigger API change.
- The 500 KiB source cap is my default, from RFC 9309 section 2.3.
  Upstream has no cap.
- The default HTTP User-Agent is `rupirate-robots-txt` (upstream
  uses `spatie/robots-txt`).

## Caveats (honest)

- The crate has never run in a real application.
- This audit was mine alone, not an independent review.
- Design defaults (size cap, panic-on-newline builder, lossy HTTP
  decoding, normalized exact-Allow comparison, normalized
  `why_disallows` agent) are mine, not the user's.
- Database proofs do not apply (no database use). HTTP proofs are
  local-file only; the one live test is ignored by default and was
  not run.
- Nothing was published to crates.io and nothing was pushed to
  GitHub in this loop.

## Local commit

- `7b8fa44` — rupirate-robots-txt 0.1.0: full loop, Spatie parity,
  meta/headers/checker, docs (13 files, crate + reports; Cargo.lock
  not included, per program convention).

## Phase A sweep (2026-12-15, sweep batch F2)

Version 0.1.5 to **0.2.0** (minor: behaviour changes below; local
only, nothing published or pushed, no commit). Facade constraint
`0.1` to `0.2`. Full detail in `ROBOTS-TXT-PHASE-A-REPORT.md`.

Before/after API: three parse spellings per type with no canonical
one became `parse`/`new` plus deprecated `create`; new concept types
`Rule`/`RuleKind`, `AgentGroup`, `Decision` (`check`), shared
`RobotsDirectives`; `crawl_delay_seconds`, `agents`/`groups`/
`group_for`, `host`, `is_disallowed`; builder `try_*` methods with
`BuildError`; strict `try_read_from_url`/`try_read_from_file`;
`Robots::new`/`timeout`/`allow_local_files`/`may_follow_on_for` and
agent-specific meta/header checks.

Headline fixes: builder directive injection rejected; exact
meta/header tokenizing (`none` expands, substrings do not block,
repeated headers and meta tags merge most-restrictive); dot-segment,
backslash, BOM, and percent-encoded (`/%61dmin`) spellings cannot
bypass rules; `Robots` refuses local files by default; meta tags in
scripts/titles ignored and entities decoded; linear parsing and
near-linear glob matching on hostile documents.

Framework overlap: installed laravel-rust 0.3 has only the `Robots`
meta-tag enum for head rendering (`laravel-rust-http` head element);
no robots.txt parsing or generation. This crate fills a real gap.

Evidence: 68 tests passed, 1 ignored (44 unit incl. proptest, 9 phase_a, 6 robots, 8 txt, 1 doc), verified in an isolated copy of the four crates with a private target (`cargo test --offline -j 2`, workspace lock was contended by other batches); the same tree state is in `~/workspace/rupirate/`.

Caveats: own audit, not independent; never run in a real app; HTTP
fetching does not filter private-network destinations (documented
warning, strict URL entry points exist); blocking API only.
Needs from user: ship approval only.

## Phase A finisher verification (sweep F2, 2026-12-15)

Re-audited after the runtime restart and independently re-verified:
68 tests passed, 1 ignored (44 unit incl. proptest, 9 phase_a,
6 robots, 8 txt, 1 doc) in an isolated copy of the four F2 crates
(`~/workspace/.tmpdir/f2-iso`, `cargo test --offline -j 2`), after
the in-tree workspace run died on disk quota from other batches.
`cargo fmt --check` clean, clippy `--all-targets` zero warnings,
`cargo package --list` ships README/DOCUMENTATION/CHANGELOG/LICENSE
and src only. Docs: 0 em-dashes, absolute DOCUMENTATION links,
facade-first install, direct snippet 0.2.0, TOC anchors all resolve.
Facade pin already `0.2`. No further code changes needed. Bump
0.2.0 stands (minor, breaking behaviour called out in CHANGELOG).
Nothing published or pushed.
