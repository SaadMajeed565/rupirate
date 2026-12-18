# rupirate-robots-txt Phase A quality sweep (2026-12-15)

Crate: `rupirate-robots-txt` 0.1.5 to **0.2.0** (local only; nothing
published or pushed, no commit). Facade constraint moved `0.1` to
`0.2` so the facade still resolves.

## DX / API

Before: three parse spellings (`parse`/`new`/`create`) per type with
no canonical one; `why_disallows` returned an empty list for
wildcard denials and ignored the global/partial settings; crawl
delay only as a string; no view of groups/rules; builder panicked
on some invalid values and silently accepted others; `Robots`
read arbitrary local files by default and ignored agent-specific
meta tags and headers.

After: concept types `Rule`/`RuleKind`, `AgentGroup`, `Decision`
(`check`), and shared `RobotsDirectives` (exact tokens,
`has`/`parameter`); `crawl_delay_seconds`, `agents`/`groups`/
`group_for`, `host` (Yandex `Host:`), `is_disallowed`; builder
`try_*` methods returning `BuildError`, `build_document`,
`RobotsTxt::builder`, group chaining; strict
`try_read_from_url`/`try_read_from_file` and
`RobotsMeta::read_from_url`; `Robots::new`, `timeout`,
`allow_local_files`, `may_follow_on_for`, and agent-specific
meta/header checks in `may_index_for`. Deprecated aliases:
`create` on all four types and `RobotsTxtError`.

## Defects fixed (hostile pass)

1. **Builder directive injection.** A `#` in an agent, pattern, or
   sitemap commented out the rest of the rendered line; whitespace,
   control characters, non-token agents, relative patterns,
   non-URL sitemaps, and negative crawl delays were accepted. All
   are rejected now, by panic in the plain methods and by
   `BuildError` in the `try_*` methods.
2. **Header parsing.** `X-Robots-Tag-Extra: noindex` matched by
   prefix; `noindex, unavailable_after: <date>` lost the `noindex`
   to colon splitting; `nonexistent` contained `none`; a later
   `index` header silently replaced an earlier `noindex`; agent
   keys were case-sensitive. Exact name, exact tokens, agent-prefix
   grammar, most-restrictive merge, case-insensitive agents.
3. **Meta parsing.** Substring matching blocked on `noindexfoo` and
   on `data-note="noindex"`, scanned the agent name itself, missed
   content-first attribute order and unquoted values, honoured
   commented-out tags, and did not expand `none`. Attributes parse
   in any order, directives tokenize from `content` only, comments
   are skipped, `none` means both.
4. **URL bypass.** `/public/../admin`, `%2e%2e` segments,
   backslashes, and `https:example.com/admin` evaded
   `Disallow: /admin`. Request URIs normalize like a crawler's.
5. **Local-file read through `Robots`.** `may_index("/etc/passwd")`
   read the file. HTTP(S) only by default; local files are an
   explicit opt-in. `RobotsHeaders::read_from` refuses paths too.
6. **Quadratic parsing.** Group/rule/sitemap de-duplication was
   O(n^2) inside the 500 KiB cap; index maps make it linear.
7. `DOCUMENTATION.md` was missing from the published include list.

## Features added / blocked

Added above. Blocked, documented: async fetching (blocking
reqwest only, run on a blocking worker) and private-network
filtering for `read_from` (documented warning; strict URL entry
points exist, but no SSRF filter is claimed).

## Evidence

68 tests passed, 1 ignored (44 unit incl. proptest, 9 phase_a, 6 robots, 8 txt, 1 doc), verified in an isolated copy of the four crates with a private target (`cargo test --offline -j 2`, workspace lock was contended by other batches); the same tree state is in `~/workspace/rupirate/`.

## Caveats

Never run in a real app; audit was the author's own. Behaviour
changes called out: `none` expansion, header merge and agent
case, `Robots` local-file refusal, builder validation strictness.

## Second pass (sweep F2 verification)

The first pass died before verification (Evidence was TBD). This
pass re-read the whole crate and added: BOM handling,
percent-encoded unreserved matching, near-linear glob matching,
script/title meta exclusion, entity decoding, repeated meta tags
merge most-restrictive, standard meta names are not agents,
directive-shaped `X-Robots-Tag` heads are global, local-file pages
without a preset document check meta/headers, and linear directive
dedup. Framework overlap checked in installed laravel-rust 0.3
source: only the head `Robots` enum exists; no robots.txt handling.
