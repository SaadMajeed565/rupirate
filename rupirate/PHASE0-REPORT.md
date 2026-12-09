# PHASE 0 — Discovery Report: rupirate Laravel Rust workspace

**Date:** 2026-12-03
**Scope:** `~/workspace/rupirate/` (55 crates) + `~/workspace/rupirate-testbed/`
**Method:** read-only. Map built by direct file extraction from every
crate (`Cargo.toml`, `src/lib.rs`, `src/provider.rs`, `src/config.rs`,
command attributes, route strings, `README.md` first line, `tests/`,
`database/migrations/`, `resources/views/`) and cross-checked against
one worker's full report (R–S slice). The other four mapping workers
completed; their previews agreed on the headline finding (zero
inter-package dependencies) and the mechanical extraction independently
confirms it: **0 `rupirate-*` entries across all 55 `Cargo.toml` files**.
Working tree matches GitHub rupirate HEAD `af2228b` (local sync `e852abb`).
Background: QA-REPORT.md (48 findings), FIX-REPORT.md (596 tests passing
pre-hardening), EVALUATION-REPORT.md, BUILD-LOG.md — all treated as
background only; current files were read.

**Headline:** there is no dependency graph between the packages. Every
crate is a leaf. The per-package loop order is therefore decided by
attack surface (risk-first), not by dependencies. See §5.

## 1. Map — all 55 crates

Kind: `provider` = Laravel provider package (has a `*ServiceProvider`);
`plain-lib` = framework-agnostic Rust library (no `laravel-rust` dep).
Routes listed are real HTTP routes registered by the package; test-only
path literals are excluded (e.g. `rupirate-passport`'s `/api/me` appears
only in doc examples and tests, not as a registered route).

| Crate | Kind | Purpose | Entry points |
|---|---|---|---|
| rupirate-activitylog | provider | Audit log of model changes with diffs | `ActivityLogServiceProvider`; cmd `activitylog:clean`; migration |
| rupirate-analytics | provider | Google Analytics 4 reporting | `AnalyticsServiceProvider` |
| rupirate-backup | provider | App + DB backups to local disk | `BackupServiceProvider`; cmds `backup:run/clean/list` |
| rupirate-browsershot | plain-lib | Headless-Chrome screenshots + PDFs via Chrome CLI | `Browsershot` builder; shells to Chrome |
| rupirate-calendar-links | plain-lib | Google/Outlook/Yahoo calendar links from an event | `CalendarLink` builders |
| rupirate-cashier | provider | Subscriptions + billing (Stripe wrapper) | `CashierServiceProvider`; cmd `cashier:info`; route `POST /stripe/webhook` |
| rupirate-crawler | plain-lib | Small web crawler: fetch pages, follow links | `Crawler`, observers; fetches arbitrary URLs |
| rupirate-data | provider | Typed data objects (DTOs) + validation | `DataServiceProvider`; `Data`/`Validator` |
| rupirate-db-dumper | plain-lib | Dump MySQL/Postgres/SQLite via their CLI tools | `DbDumper`; shells to `mysqldump`/`pg_dump`/`sqlite3` |
| rupirate-dompdf | provider | PDFs from HTML (no browser) | `DompdfServiceProvider`; MiniJinja view |
| rupirate-excel | provider | Spreadsheet import/export | `ExcelServiceProvider`; calamine + rust_xlsxwriter |
| rupirate-feed | provider | RSS, Atom, JSON feeds | `FeedServiceProvider`; route `GET /feed/{name}` |
| rupirate-health | provider | App health checks + JSON endpoint | `HealthServiceProvider`; cmd `health:check`; route `GET /health` |
| rupirate-holidays | plain-lib | Holiday calendars: country + year → dates | `Holidays` |
| rupirate-honeypot | provider | Spam protection for forms (HMAC tokens) | `HoneypotServiceProvider`; HMAC field |
| rupirate-image | provider | Image manipulation (Intervention-style) | `ImageServiceProvider`; `image` crate |
| rupirate-image-optimizer | plain-lib | Optimize images via CLI tools | `ImageOptimizer`; shells to jpegoptim/pngquant/gifsicle/svgo |
| rupirate-inspire | provider | Template package: random quotes + view | `InspireServiceProvider`; cmd `inspire:list`; route `GET /inspire`; view |
| rupirate-lighthouse | plain-lib | Run Google Lighthouse CLI, parse JSON report | `Lighthouse`; shells to Lighthouse CLI |
| rupirate-mailcoach-mailer | provider | Transactional mail through Mailcoach | `MailcoachMailerServiceProvider`; cmd `mailcoach-mailer:send-test` |
| rupirate-mailcoach-sdk | provider | Mailcoach API client | `MailcoachSdkServiceProvider`; HTTP API client |
| rupirate-markdown | provider | Markdown → HTML rendering | `MarkdownServiceProvider`; pulldown-cmark |
| rupirate-medialibrary | provider | Attach files + image conversions to models | `MediaLibraryServiceProvider`; cmds `media:clear/regenerate`; migration |
| rupirate-missing-page-redirector | provider | Redirect rules for missing pages | `MissingPageRedirectorServiceProvider`; middleware; migration |
| rupirate-og-image | provider | Open Graph images (1200×630) | `OgImageServiceProvider`; cmd `og-image:generate` |
| rupirate-opening-hours | plain-lib | Business opening-hours logic | `OpeningHours` |
| rupirate-package-tools | provider | Fluent package scaffolding | `PackageToolsServiceProvider`; cmd `package:make`; writes files |
| rupirate-passport | provider | OAuth2 authorization server | `PassportServiceProvider`; cmds `passport:client/token/purge`; routes `GET/POST /oauth/authorize`, `POST /oauth/token/revoke/introspect` (when `config.routes`, default prefix `/oauth`); migration; views |
| rupirate-pdf | provider | PDF from HTML/URL via headless browser | `PdfServiceProvider`; cmd `pdf:make` |
| rupirate-pdf-to-text | plain-lib | Extract plain text from PDF files | `PdfToText`; lopdf |
| rupirate-period | plain-lib | Date periods/intervals: overlap, contains | `Period` |
| rupirate-permission | provider | Database-backed roles + permissions | `PermissionServiceProvider`; cmds `permission:create-role/create-permission/cache-reset`; migration |
| rupirate-query-builder | provider | API filtering/sorting/includes/pagination | `QueryBuilderServiceProvider`; user-controlled query params |
| rupirate-ray | plain-lib | Send debug output to Ray desktop app (HTTP) | `Ray`; default `http://localhost:23517` |
| rupirate-response-cache | provider | Full-page response cache | `ResponseCacheServiceProvider`; middleware `cache_response`; cmds `response-cache:clear/forget` |
| rupirate-robots-txt | plain-lib | Parse + generate robots.txt | `RobotsTxt`, builders |
| rupirate-sanctum | provider | API-token auth (Bearer, abilities, expiry) | `SanctumServiceProvider`; guard `SanctumGuard`; middleware `CheckAbilities/CheckAbility`; cmd `sanctum:prune-expired`; migration |
| rupirate-schedule-monitor | provider | Monitor scheduled tasks, spot failures | `ScheduleMonitorServiceProvider`; cmds `schedule-monitor:list/check`; route `GET /schedule-monitor` (unauthenticated by default) |
| rupirate-schema-org | plain-lib | Schema.org builders producing JSON-LD | `Thing`, `Article`, `Product`, …; `to_script_tag` |
| rupirate-scout | provider | Full-text search (Meilisearch/Algolia/Typesense) | `ScoutServiceProvider`; cmds `scout:flush/status`; external API keys |
| rupirate-scramble | provider | Auto-generated OpenAPI 3.1 docs | `ScrambleServiceProvider`; cmd `scramble:export [--output] [--ui]`; writes files; no routes |
| rupirate-settings | provider | Typed, cached DB-backed key-value settings | `SettingsServiceProvider`; cmds `settings:list/get/set/forget`; migration |
| rupirate-simple-excel | plain-lib | Simple spreadsheet read/write (CSV, XLSX) | `SimpleExcel`; calamine + csv + zip |
| rupirate-site-search | provider | In-memory inverted-index site search | `SiteSearchServiceProvider`; route `GET /search?q=…`; cmds `site-search:stats/clear/save/load` |
| rupirate-sitemap | provider | XML sitemaps | `SitemapServiceProvider`; cmd `sitemap:generate`; route `GET /sitemap.xml` |
| rupirate-socialite | provider | OAuth login (Socialite-style) | `SocialiteServiceProvider`; routes `GET /auth/{provider}`, `GET /auth/{provider}/callback` (toggleable via `config.routes`, default prefix `/auth`); OAuth drivers |
| rupirate-spatie-image | plain-lib | Image manipulation, Spatie-style fluent API | `SpatieImage`; `image` crate |
| rupirate-spreadsheet-ods | plain-lib | ODS spreadsheet read/write | `SpreadsheetOds`; quick-xml + zip |
| rupirate-ssl-certificate | plain-lib | Fetch + validate SSL certificates | `SslCertificate`; rustls, x509-parser |
| rupirate-suspicious-login | provider | Detect logins from new devices/locations | `SuspiciousLoginServiceProvider`; cmds `suspicious-login:list/forget` |
| rupirate-tags | provider | Tag models | `TagsServiceProvider`; cmds `tags:create/delete/list`; migration |
| rupirate-temporary-directory | plain-lib | Managed temp dirs with auto cleanup | `TemporaryDirectory` |
| rupirate-tenancy | provider | Multi-tenancy (tenant DB switching) | `TenancyServiceProvider`; cmds `tenants:create/delete/list/migrate`; migration |
| rupirate-translatable | provider | Translatable model fields (JSON columns) | `TranslatableServiceProvider`; cmd `translatable:locales` |
| rupirate-url-signer | plain-lib | Signed URLs with HMAC + expiry | `UrlSigner`; HMAC-SHA256 |

Counts: 36 provider packages, 19 plain libraries. Commands: 24 crates,
46 commands. Real HTTP routes: 9 crates (cashier, feed, health, inspire,
passport, schedule-monitor, site-search, sitemap, socialite). Migrations:
9 crates (activitylog, medialibrary, missing-page-redirector, passport,
permission, sanctum, settings, tags — tags ships 2 files — tenancy).
Views: 3 crates (dompdf, inspire, passport). Tests: 6 crates have no test
files — calendar-links, holidays, opening-hours, period, robots-txt have
an empty `tests/` dir and schema-org has no `tests/` dir at all; all 6
rely on inline unit tests only.

## 2. Testbed map — `~/workspace/rupirate-testbed/`

- Laravel Rust app (edition 2024, `publish = false`), `laravel-rust`
  0.1 with `database-sqlite`, `redis`, `sqs` features; `chrono`,
  `mimalloc`, `tokio`, `serde`, `tracing`.
- All 55 crates as path deps (`../rupirate/rupirate-*`). **36 providers
  registered** in `src/app.rs` (`with_providers`); the 19 plain libs are
  used as libraries. Session auth guard registered by the app; Sanctum
  bearer guard registered as a service.
- Routes: `src/routes/` — `web.rs`, `api.rs`, `channels.rs`; health
  route `/up`. Handlers: `src/http/handlers/` — admin, api, auth,
  billing, blog, exports, misc, posts, uploads, welcome. Middleware:
  Inertia handler + example middleware + `redirect_missing_pages`.
  Response-cache is deliberately scoped to public routes only (auth-leak
  note in `app.rs`).
- Models: Post, User (+ teams, comments, invoices, subscriptions,
  products). Migrations in `database/migrations/` (+ schema).
  Commands: seed, dispatch, index_posts. Tests: `tests/` — `api.rs`,
  `testbed_fixes.rs`, `welcome.rs`.
- Mock services (local only): OAuth 127.0.0.1:18080, Mailcoach 18081,
  GA4 18082, Ray UDP 23517, Meilisearch 127.0.0.1:7700. SQLite DB
  (134 MB, 100k seeded posts). No git repo in the testbed.
- `.env` present (local test env, fake creds per QA rules — key names
  only were recorded, never values). Local self-signed TLS cert/key in
  `services/localhost-{cert,key}.pem` (dev only, excluded from pushes).
- The testbed is the integration harness: it is NOT part of the
  per-package loop; it is exercised in the final cross-package red-team
  phase.

## 3. Dependency graph

- **Inter-package edges: none.** Zero `rupirate-*` dependencies in any
  of the 55 `Cargo.toml` files. Every crate is a dependency leaf.
  (Two crates share no code at all — even the four copies of
  `constant_time_eq` are independent implementations, see §6.)
- **Framework:** 36 crates depend on `laravel-rust` 0.1 with
  `default-features = false`; features used: `database` (activitylog,
  health, medialibrary, missing-page-redirector, passport, permission,
  sanctum, settings, tags, tenancy, translatable), `database-sqlite`
  (passport, sanctum, scout, settings, tags, translatable),
  `minijinja` (dompdf, inspire, passport), `search` (scout).
  19 crates have no `laravel-rust` dep at all.
- **Notable external deps:** `serde`/`serde_json` (nearly all),
  `tokio` (many), `chrono` (analytics, backup, calendar-links, feed,
  holidays, opening-hours, period + testbed), `reqwest` (crawler, ray),
  `image` (image, medialibrary, og-image, spatie-image), `calamine`
  0.38 (excel, simple-excel), `zip` 9 (simple-excel, spreadsheet-ods),
  `quick-xml` (spreadsheet-ods), `printpdf` (dompdf), `lopdf` 0.35
  (dompdf transitive, pdf-to-text direct), `pulldown-cmark`
  (markdown), `hmac`/`sha2`/`subtle` (cashier, honeypot, passport,
  url-signer, sanctum), `rand` 0.9 (sanctum), `rustls`/`x509-parser`
  (ssl-certificate), `schemars` (scramble), `regex` (crawler, data),
  `axum`/`http` (response-cache), `ab_glyph` (og-image).
- **Consequence:** the loop order cannot be derived from dependencies.
  It is set by attack surface instead (§5). A crate's fixes never
  require changing another crate; cross-crate effects are limited to
  shared external crates (e.g. a `calamine` upgrade touches excel +
  simple-excel together) and the testbed wiring.

## 4. Proposed processing order (risk-first) — REVISED, user-approved 2026-12-03

Because there are no inter-package dependencies, the order is set by
attack surface: auth, money, and tokens first; untrusted-input parsers
and network/CLI tools next; pure logic last. Each step is one package.
Revision: db-dumper, browsershot, pdf, crawler, schedule-monitor and
health moved earlier (Group 1 / early Group 2) at the user's direction;
passport stays package #1.

**Group 1 — Auth, money, tokens, authorization, and the highest-risk fetchers/endpoints (1–15)**
1. `rupirate-passport` — OAuth2 server: tokens, PKCE, refresh rotation
   (design proposal open, 6 questions).
2. `rupirate-sanctum` — API bearer tokens, abilities, expiry.
3. `rupirate-cashier` — Stripe money + webhooks, replay/idempotency
   (design proposal open, 6 questions).
4. `rupirate-socialite` — OAuth login, state/nonce, token exchange.
5. `rupirate-permission` — authorization: roles, permissions, guards.
6. `rupirate-tenancy` — tenant isolation, DB switching, tenant creation.
7. `rupirate-query-builder` — user-controlled filters/sorts → DB queries.
8. `rupirate-medialibrary` — file uploads, image conversions, paths.
9. `rupirate-scout` — external search APIs + user queries + API keys.
10. `rupirate-crawler` — fetches arbitrary URLs (SSRF surface). [moved up]
11. `rupirate-browsershot` — Chrome CLI, URL/flag injection. [moved up]
12. `rupirate-pdf` — headless-browser PDF, URL injection. [moved up]
13. `rupirate-db-dumper` — DB CLIs + credentials in commands. [moved up]
14. `rupirate-health` — health endpoint info disclosure. [moved up]
15. `rupirate-schedule-monitor` — unauthenticated status endpoint. [moved up]

**Group 2 — Network, signed values, user input (16–23)**
16. `rupirate-url-signer` — HMAC signed URLs, expiry, timing.
17. `rupirate-honeypot` — HMAC spam tokens, timing.
18. `rupirate-suspicious-login` — login anomaly detection.
19. `rupirate-data` — DTO validation, type confusion.
20. `rupirate-response-cache` — cache poisoning / auth leak.
21. `rupirate-site-search` — user query, deserialized index file.
22. `rupirate-settings` — DB settings, key validation, stale cache.
23. `rupirate-markdown` — stored XSS (fixed once in QA; re-attack).

**Group 3 — External tools + file parsers (24–33)**
24. `rupirate-lighthouse` — Lighthouse CLI, JSON parsing.
25. `rupirate-excel` — spreadsheet parsing (calamine DoS advisory).
26. `rupirate-simple-excel` — CSV/XLSX parsing (calamine DoS).
27. `rupirate-spreadsheet-ods` — ODS/zip parsing.
28. `rupirate-dompdf` — HTML→PDF, lopdf transitive.
29. `rupirate-pdf-to-text` — PDF parsing (lopdf).
30. `rupirate-image` — image parsing/manipulation.
31. `rupirate-spatie-image` — image manipulation.
32. `rupirate-image-optimizer` — external optimizer CLIs.
33. `rupirate-ssl-certificate` — TLS fetch + cert parsing.

**Group 4 — Output builders + endpoints (34–39)**
34. `rupirate-feed` — RSS/Atom/JSON feeds, XML.
35. `rupirate-sitemap` — XML sitemap generation.
36. `rupirate-robots-txt` — robots.txt parsing.
37. `rupirate-schema-org` — JSON-LD script tags.
38. `rupirate-activitylog` — audit log, PII/diffs in logs.
39. `rupirate-backup` — backups incl. DB, zip, retention.

**Group 5 — Services, mail, storage (40–46)**
40. `rupirate-analytics` — GA4 API, keys.
41. `rupirate-mailcoach-sdk` — Mailcoach API client, keys.
42. `rupirate-mailcoach-mailer` — transactional mail.
43. `rupirate-tags` — tag store, DB.
44. `rupirate-translatable` — JSON translations.
45. `rupirate-missing-page-redirector` — redirects, open-redirect check.
46. `rupirate-temporary-directory` — temp dir lifecycle, cleanup.

**Group 6 — Pure logic + template (47–55)**
47. `rupirate-calendar-links` — URL generation/encoding.
48. `rupirate-holidays` — date logic.
49. `rupirate-opening-hours` — time logic.
50. `rupirate-period` — date intervals.
51. `rupirate-ray` — debug data over HTTP to localhost.
52. `rupirate-scramble` — OpenAPI export, file writes.
53. `rupirate-og-image` — OG image rendering, fonts.
54. `rupirate-package-tools` — scaffolding, file writes.
55. `rupirate-inspire` — template; done last so it absorbs the
    consolidated patterns from the whole program.

The testbed is not in the loop; it is the harness for the final
cross-package red-team phase.
## 5. Red-team plan for Step A2 — three tiers (user-confirmed)

Per the user's scope clarification, every package's A2 pass spans three
tiers, so testing feels like the real world:

- **Tier 1 — Simple:** malformed / empty / huge / unicode / negative
  inputs, missing fields, wrong types, boundary values, nulls.
- **Tier 2 — Medium:** injection (SQL / template / header / log),
  path traversal, SSRF, auth flaws (IDOR, missing checks, privilege
  escalation), crypto misuse, race conditions / TOCTOU, replay,
  verbose errors and data leaks (secrets, PII, internal paths in logs,
  errors, responses, caches, temp files).
- **Tier 3 — Dangerous (real-world-grade, local-only):** destructive
  payloads, data-corruption scenarios, resource exhaustion / DoS (zip
  bombs, unbounded allocations, catastrophic regex, missing timeouts),
  auth bypass attempts, idempotency/replay attacks, and high-impact
  exploit chains. **Only** against our own local code and test data in
  the local/test environment — never against external systems, real
  users, or real credentials — and only as safe local reproductions
  plus failing regression tests, never weaponized exploits. **Tier 3
  runs only inside the resource-limited, no-network sandbox**
  (`scripts/tier3-sandbox.sh`: `unshare` net/mount/uts/ipc/pid
  namespaces + `prlimit` + `timeout` + `env -i`; verified: network
  blocked, limits enforced, `cargo test` works inside). See
  PHASE0.5-REPORT.md for the sandbox evidence and limits.

**Red-team checklist additions (user-approved 2026-12-03):** panics on
untrusted input, integer overflow, unsafe blocks, fuzzing of parsers,
insecure defaults. **Process rules:** cite file:line for every
finding; re-verify advisories with fresh tooling runs (never reuse
earlier audit numbers). **Chrono migration: DEFERRED** — tracked as a
follow-up, not attempted in this program.
## 6. Repo-wide issues (separate from per-package findings)

1. **No CI.** No `.github/` directory, no workflows. Nothing runs
   tests, clippy, fmt, audit, or deny on push. (The fix program got
   clippy `-D warnings` green, but nothing keeps it green.)
2. **No workspace lint/format config.** No workspace `rustfmt.toml`
   or `clippy.toml` (only the testbed has a `rustfmt.toml`). Format
   and lint rules are unenforced at workspace level.
3. **Dependency vulnerabilities — 2, plus 9 warnings** (`cargo audit`,
   2026-12-03; `cargo deny check`: advisories FAILED, bans/licenses/
   sources ok).
   - **NEW since the fix program:** `calamine 0.38.0`
     RUSTSEC-2026-0628 — crafted .xls/.xlsb/.ods files cause panics
     and unbounded allocations (DoS). Hits `rupirate-excel` and
     `rupirate-simple-excel` (both pin `calamine ^0.38`); no fixed
     upgrade is available yet. This is the top repo-wide dependency
     risk and lands in the Group 3 packages' Step A.
   - Known: `lopdf 0.35.0` RUSTSEC-2026-0187 (stack overflow via
     deeply nested PDF objects), transitive via printpdf → dompdf;
     not reachable for parsing per FIX-REPORT (dompdf only writes).
   - Warnings (unmaintained/unsound): chrono 0.4.45
     RUSTSEC-2026-0543, fxhash 0.2.1, kuchiki 0.8.1, paste 1.0.15,
     proc-macro-error 1.0.4, rustybuzz 0.20.1, ttf-parser 0.15.2 +
     0.25.1, rand 0.7.3 unsound RUSTSEC-2026-0097.
4. **Duplicated utilities (security-relevant).** No shared util crate;
   the same helpers are re-implemented per crate:
   - `constant_time_eq` in 4 crates: cashier (`webhook.rs`),
     honeypot (`honeypot.rs`), passport (`passport.rs`), url-signer
     (`lib.rs`).
   - `xml_escape` in 2 crates (simple-excel, spreadsheet-ods) and
     `escape_xml` in 2 more (og-image, sitemap) — two names, same job.
   - `percent_decode` in 2 crates (query-builder, site-search).
   - No `util*.rs` / `helpers*.rs` / `common*.rs` files anywhere.
   Recommendation for the program: consider one shared internal
   helper (or a documented copy-paste rule with tests) — a bug in any
   copy is a bug in one place only if they stay in sync.
5. **Secrets in git history: none real.** Pickaxe scan over all 74
   local commits (`sk_live`, `sk_test`, `AKIA`, `ghp_`, private-key
   headers, `client_secret`, `xoxb-`) + working-tree pattern scan:
   all hits are 11-char placeholders (`sk_live_...` / `sk_test_...`)
   in `rupirate-cashier/README.md`, `src/config.rs`,
   `tests/package.rs`, a 27-char fake test key in the QA Phase 4 test
   commit `af83dd5`, and `client_secret` as a field name / empty
   default in `rupirate-passport`. No real secrets found. (No secret
   values are printed anywhere in this report or the log.)
6. **Brand / naming (open, blocks rename).** `rupirate` is taken on
   GitHub; the user has not picked a replacement (laroxide /
   rustfield / rustsail). QA Phase 6: `rupirate-spatie-image` uses
   Spatie's brand (Critical), `rupirate-ray` and
   `rupirate-mailcoach-*` borrow Spatie commercial product names
   (High). Nothing is renamed in this program without the user's pick.
7. **Chrono unmaintained (RUSTSEC-2026-0543).** `chrono` types are in
   the public API of 6–7 crates; migration to jiff/time is a breaking
   major-version redesign, not an upgrade — deferred by the fix
   program, still open.
8. **No crates are published.** Everything is version 0.1.0,
   installed via path deps only; `repository` is set to the rupirate
   GitHub repo and LICENSE (MIT) files exist per FIX-REPORT. No
   crates.io releases, no publish setup.
9. **Build junk committed to GitHub.** The rupirate repo contains a
   `target-audit/` build directory (480 files) that was committed by
   the hardening push; it was deliberately NOT pulled locally. It
   should be removed from GitHub and gitignored.
10. **Working-tree clutter (untracked, not in git):** lock files
    (`.build.lock`, `.cargo-lock.lock`, `.cargo-toml.lock`,
    `.fix-log.lock`), `.tmpdir-raytest/`, `mutants.out/` +
    `mutants.out.old/`, `qa-phase2-raw.log` / `qa-phase2-raw2.log`,
    `qa-phase0/` (5 MB QA baseline logs). The `.gitignore` was
    extended for testbed artifacts by the hardening push, but the
    workspace-root clutter has no ignore entries.
11. **Testbed has no git repo.** Its changes cannot be reviewed,
    committed, or reverted; the testbed is the only harness for the
    whole workspace.
12. **Postgres/MySQL down; mutants chain unfinished** (carried from
    QA/FIX): verification is SQLite-only; the cargo-mutants chain for
    mailcoach-sdk / activitylog / tenancy / socialite never finished
    (resume with `./qa-phase45-mutants-chain.sh`).
13. **Test state of the current tree is unverified.** The last green
    full run (596 passed / 0 failed) predates the 9 hardening commits
    pulled from GitHub (local sync `e852abb`). The user was asked
    whether to run the full suite on the pulled code; no answer yet.
14. **No secret scanner / no fuzzing infra in the workspace.**
    `gitleaks` is not installed; no `cargo-fuzz` setup. `proptest`
    is used (dev-only) in markdown, opening-hours, query-builder,
    robots-txt only.
15. **Known open design questions (from FIX-REPORT):** cashier
    webhook idempotency (M8) and passport auth gaps (M14) each have a
    design proposal with 6 open questions (`design-cashier-
    idempotency.md`, `design-passport-auth.md`) — implementation needs
    the user's answers.

## 7. Open questions / decisions needed before Step A

1. **Approve the §4 order** (risk-first, 55 packages) or reorder.
2. **Brand pick** — still undecided; blocks the rename and the
   spatie-image Critical. (No rename happens in this program without
   the pick.)
3. **Cashier (M8) + passport (M14) design answers** — Step A for
   those two packages can audit without them, but Step B
   implementation needs the user's answers to the 6+6 open questions.
4. **Run the full test suite on the pulled code?** — asked, awaiting
   the user's answer; the Step A baseline depends on it.
5. **Chrono migration** — accept chrono, or schedule the breaking
   major-version migration (affects 6–7 crates' public API)?
6. **Confirm the three-tier red-team intensity (§5)** is as intended
   — recorded here as user-confirmed scope for Step A2.
7. **Remove `target-audit/` from GitHub?** — build junk in the remote;
   needs a push to fix, which needs the user's say-so.

## 8. Addendum — corrections and details from the late worker reports

The four remaining mapping workers' full reports arrived after this
report was first written. Two of their findings corrected the map
(verified directly against the code before applying):

- **Correction — passport routes:** `PassportServiceProvider` DOES
  register routes when `config.routes` is true (default prefix
  `/oauth`): `GET/POST /oauth/authorize`, `POST /oauth/token`,
  `POST /oauth/revoke`, `POST /oauth/introspect`
  (`rupirate-passport/src/provider.rs:39-56`). The first draft wrongly
  listed no routes — the mechanical extraction only saw literal
  `"/…"` strings and the prefix is a `config.prefix` variable.
- **Correction — socialite routes:** `SocialiteServiceProvider` DOES
  register `GET {prefix}/{provider}` and
  `GET {prefix}/{provider}/callback` when `config.routes` is true
  (`rupirate-socialite/src/provider.rs:39-45`). Real-route count is 9
  crates, not 7.
- **Correction — tests:** the 6 no-test-file crates are not all the
  same: calendar-links, holidays, opening-hours, period, robots-txt
  have an *empty* `tests/` dir; schema-org has *no* `tests/` dir.

Step-A-relevant details confirmed by those reports (each traces to a
file the worker read):

- **browsershot:** SSRF/path guards block private/metadata hosts and
  output-path escapes by default (opt-out flags exist); raw `arg()`
  rejects capture-flag overrides.
- **crawler:** defaults depth 3, 100 pages, same-host-only, 100 ms
  delay, 10 s timeout, 10 MiB body cap; SSRF guard blocks
  loopback/RFC-1918/link-local/metadata IPs by default.
- **cashier:** webhook HMAC-SHA256 + 300 s tolerance; bad signature →
  400, missing secret → 500; `STRIPE_SECRET` / `STRIPE_WEBHOOK_SECRET`
  from env; Stripe is the source of truth (no local subscription
  tables).
- **data:** `DATA_VALIDATE_ON_DECODE` defaults to false — invalid
  objects can be decoded unless the caller validates.
- **db-dumper:** DB passwords passed via `MYSQL_PWD` / `PGPASSWORD`
  env vars (not argv); hand-written `Debug` redacts them; raw `.arg()`
  pass-through to the dump binaries exists.
- **markdown:** `sanitize_events` drops raw HTML blocks/inline HTML
  from the pulldown-cmark stream; link/image URL schemes not confirmed.
- **sitemap:** also crawls (framework HTTP client, `max_pages` cap,
  off-site/binary targets skipped); `save()` writes XML to disk.
- **spreadsheet-ods:** `content.xml` capped at 32 MiB via
  `.take(MAX+1)` (decompression-bomb guard on that entry; unclear
  whether other ZIP entries have caps).
- **temporary-directory:** uniqueness from PID + time nanos + atomic
  counter — not cryptographic randomness; `with_prefix` rejects path
  separators / `..` / NUL / backslash.
- **tenancy:** identification by domain (default), subdomain, or
  `X-Tenant` header (client-controlled, unknown tenants rejected);
  tenant DB URLs validated by `validate_database_url` in
  `tenants:create`.
- **socialite:** redirect uses random state + PKCE; callback omits
  tokens from `ProfileResponse`.
- **passport:** `passport:client` prints the client secret once;
  client secrets compared in constant time; redirect URIs exact-match.
- **analytics:** GA4 via framework client, 30 s timeout, 10,000-row
  cap; `ANALYTICS_ACCESS_TOKEN` bearer.
- **backup:** zip archives written with mode 0600; SQLite DB copied
  and `sessions` rows deleted from the archived copy only.
- **medialibrary:** 20 MiB file cap, `sanitize_file_name` helper;
  writes under configurable `disk_root`.
- **permission:** `create_on_assign` can auto-create roles/permissions;
  permissions cached in-process, manual `permission:cache-reset`.
- **query-builder:** own percent-decoding, allow-listed filters/sorts
  only, in-memory collections (no SQL surface in the crate itself).
- **health:** `WritableDirectoryCheck` creates/deletes a probe file;
  endpoint exposes check names/messages publicly.
- **pdf:** shells to headless Chrome with timeout + child reaping;
  `--` separator guards a leading-dash URL.
- **lighthouse:** URL placed after a `--` separator; raw extra CLI
  args via `.arg()`; parses untrusted Lighthouse JSON.
- **og-image:** reads a TTF font file from a configured path; code
  notes a font-file size limit as a crafted-TTF DoS guard.
- **package-tools:** `package:make` rejects paths with NUL bytes;
  generates source files from string templates.
- **mailcoach-sdk:** widest external-API surface in its slice (lists,
  subscribers, campaigns, automations) with a bearer token.
- **pdf-to-text:** uses `lopdf` 0.42 directly (the upgraded version —
  distinct from the `lopdf` 0.35.0 transitive advisory via dompdf).
- **suspicious-login:** fingerprints by /24 IPv4 + /64-ish IPv6 +
  UA device string; default store is in-memory only (lost on restart).
- **translatable:** DB features declared but core types do no DB I/O
  themselves (unresolved from the skim — a Step A check).
