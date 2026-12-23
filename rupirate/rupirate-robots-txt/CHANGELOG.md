# Changelog

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.2.0 — 2026-12-15

- Phase A quality sweep. New concept types `Rule`/`RuleKind`, `AgentGroup`, `Decision` (via `check`), and shared `RobotsDirectives`; `crawl_delay_seconds`, `agents`/`groups`/`group_for`, `host` (Yandex `Host:`), builder `try_*` methods returning `BuildError`, `build_document`, strict `try_read_from_url`/`try_read_from_file`, `Robots::timeout`, `allow_local_files`, and agent-specific meta/header checks in `Robots`.
- Hostile fixes: builder rejects `#`/control/whitespace injection, non-token agents, non-URL sitemaps, and negative crawl delays; meta and header directives tokenize exactly (`none` expands, `noindexfoo` does not block, lookalike `X-Robots-Tag-Extra` ignored, parameterized directives no longer swallow `noindex`, repeated headers merge most-restrictive, agent keys case-insensitive); dot-segment and backslash URL forms cannot bypass a rule; `why_disallows` reports wildcard patterns and honours global/partial settings; parsing is linear on hostile documents; `Robots` refuses local file paths by default; `DOCUMENTATION.md` now ships in the crate.
- Deprecated: `RobotsTxt::create`, `RobotsMeta::create`, `RobotsHeaders::create`, `Robots::create`, `RobotsTxtError` (use `parse`/`new`/`Error`).
- Follow-up hardening in the same sweep: BOM handling, percent-encoded unreserved spellings (`/%61dmin`) match plain rules, near-linear glob matching, meta tags inside `<script>`/`<title>` ignored, HTML entities in meta attributes decoded, repeated meta tags merge most-restrictive-wins (a later `index` no longer cancels `noindex`), standard meta names are not agents, and a directive-shaped `X-Robots-Tag` head is global, not an agent.

## [0.1.5] - 2026-12-09

- Docs only: README.md and DOCUMENTATION.md links to DOCUMENTATION.md and LICENSE now use absolute GitHub URLs, so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

## [0.1.3] - 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::robots_txt::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.1.3.

All notable changes to `rupirate-robots-txt` will be documented in this file.

## [0.1.2] - 2026-12-08

- Docs only, no code changed. DOCUMENTATION.md now shows the facade install instructions first (`cargo add rupirate --features robots_txt`), matching the README. The direct install snippets now say 0.1.2.

## [0.1.1] - 2026-12-08

- Docs only, no code changed. README now shows the facade install
  instructions (`cargo add rupirate --features robots_txt`). The direct
  install snippets now say 0.1.1.

## [0.1.0] - 2026-12-08

- Initial release: robots.txt parsing and generation, URL allow checks,
  crawl delays, sitemaps, robots meta tags, X-Robots-Tag headers, and a
  `Robots` page checker, matching Spatie `robots-txt` (PHP and Rust).
