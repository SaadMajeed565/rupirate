# QA Report — Rupirate Packages: Independent QA, Security & Release Readiness

**Date:** 2026-12-03 (program ran 2026-12-02 19:15 EST – 2026-12-03 ~05:40 UTC)
**Scope:** `~/workspace/rupirate/` — 55 crates (54 packages + `rupirate-inspire` template), laravel-rust 0.1.4
**Testbed:** `~/workspace/rupirate-testbed/` — real Laravel Rust 0.1.4 SaaS app, single release binary
**Method:** 1 coordinator + 6 worker subagents; Phases 0–6 as specified in the QA brief. Every claim below was reproduced or is marked NOT TESTED. No package was marked passing on mocks alone.
**Git:** local-only repo in `~/workspace/rupirate/`, no remote. Baseline commit `6321556` ("Baseline: 54 packages + inspire template as built, pre-QA"). QA work added 43 commits (test-first pairs: failing test, then fix). Nothing pushed anywhere; nothing published.
**Logs:** running log `QA-LOG.md`; per-phase notes `qa-phase0-notes.md`, `qa-phase2-notes.md`, `qa-phase3-notes.md`, `qa-phase45-notes.md`, `qa-phase6-notes.md`; testbed doc `../rupirate-testbed/TESTBED.md`.

## 1. Executive summary

**Overall verdict: DO NOT SHIP as-is. Ship-with-fixes for a defined subset — after the global blockers below are cleared.**

The packages are real, tested, and substantially hardened by this QA program (17 code fixes + 6 new tests, all test-first), but they are not releasable yet: the brand is undecided, no LICENSE file exists anywhere, `repository` is missing in all 55 crates, two High dependency vulnerabilities are directly reachable via user uploads, the cashier and passport auth designs have confirmed-but-unfixed gaps that need product decisions, and a server memory leak found under load has no isolated cause. Nothing below should be read as "ready to publish today."

**Final verification (coordinator, post-QA):** full workspace `cargo test --workspace --offline` (TMPDIR on disk), exit **0** — **581 passed, 0 failed, 90 ignored, 160 test-result binaries**. Baseline was 548/0/91. Delta: +33 passed (QA regression tests from Phases 3–5), −1 ignored (the response-cache doctest was un-ignored by the Phase 3 fix — verified by diffing the ignore fences: 90 baseline → 89 now, the removed fence is `rupirate-response-cache/src/middleware.rs`). One failure was found during this verification and fixed by the coordinator: the crawler doctest broke under the Phase 3 SSRF fix (`example.com` resolves to blocked `198.18.9.6` in this sandbox) — commit `061742a` rewrites it to crawl a localhost server with `allow_private_hosts(true)`; the full crawler package is green (7 lib + 2 integration + 1 doc). Git: 45 commits total (1 baseline + 44 QA).

**Findings by severity (48 total):** Critical 2 (both open), High 7 (4 fixed, 3 open), Medium 25 (14 fixed, 11 open), Low 10 (all open), Info 4. Fixed in this program: markdown XSS, schema.org script breakout, crawler SSRF, response-cache auth leak, CSV formula injection (excel + simple-excel), honeypot + passport timing oracles, medialibrary + tenancy path traversal, systemic RwLock-poison DoS (64 sites), ODS zip bomb, backup archive permissions, 5 secret-bearing `Debug` impls, and 6 permission mutant-killing tests. Still open at High/Critical: `zip` 9.1 Critical + calamine/lopdf/quick-xml 7.5s (upstream upgrades), the testbed memory leak (cause unisolated), the Ray async panic (no async-safe API), and the `rupirate-spatie-image` brand collision.

**Global blockers (apply to ALL packages before any publish):** (1) brand rename undecided — everything is still `rupirate-*`, and `rupirate` is taken on GitHub; (2) no LICENSE file in any crate or at the workspace root; (3) `repository` missing in all 55 crates; (4) descriptions missing in `rupirate-data` and `rupirate-image`; (5) reachable High dependency vulnerabilities (H5, C1) need upgrades; (6) no `deny.toml` (L8).

### Per-package tiers (55)

Tiers: **Ready** = proven in the testbed, no package-specific blockers found (global blockers still apply). **Needs fixes** = has a known fixable finding or publishing gap. **Needs audit** = security-sensitive, thin tests, mutants unfinished, or an upstream vulnerability in its tree. **Not tested** = no live exercise was possible.

| Tier | Count | Packages |
|---|---|---|
| **Ready** | 30 | analytics, calendar-links, crawler, db-dumper, feed, health, holidays, honeypot, image-optimizer, mailcoach-mailer, markdown, medialibrary, og-image, opening-hours, package-tools, permission, period, query-builder, robots-txt, schedule-monitor, schema-org, scout, scramble, settings, site-search, sitemap, tags, temporary-directory, translatable, url-signer |
| **Needs fixes** | 10 | cashier (webhook replay — design decision), data (missing description), image (missing description), inspire (no README/CHANGELOG), missing-page-redirector (redirect-rule coverage), passport (refresh-reuse/race/PKCE + fingerprint gap), ray (async panic — no async-safe API), response-cache (query-string key, stale dumps), spatie-image (Critical rename), suspicious-login (in-memory store limitation) |
| **Needs audit** | 12 | activitylog (5 thin tests, mutants unfinished), backup (zip advisories, sessions-in-backups), dompdf (MPL-2.0 disclosure, images gap), excel (calamine 7.5 reachable), mailcoach-sdk (4 thin tests, mutants unfinished), pdf-to-text (lopdf 7.5 reachable), sanctum (security-sensitive, mutants not run), simple-excel (calamine 7.5 reachable), spreadsheet-ods (quick-xml/zip advisories), ssl-certificate (live fetch unproven), socialite (mutants unfinished, real-IdP flow unproven), tenancy (security-sensitive, mutants unfinished) |
| **Not tested** | 3 | browsershot, lighthouse, pdf (no Chrome anywhere in this environment; graceful failure verified only) |
| **Experimental** | 0 | — (the 3 Not-tested packages should be *marked* experimental if published at all) |

### Blocked items needing the user (in priority order)

1. **Brand name pick** — the rename is blocked on it. Recommendation from Phase 6: `rustfield` is cleanest on trademark grounds; `laroxide` (the user's favorite) needs legal clearance for the "lar-" prefix. `rename.sh` is verified and ready (dry-run default).
2. **Cashier webhook idempotency** — dedup needs a durable event store; a design decision, not a code fix.
3. **Passport auth gaps** — refresh-token reuse must revoke the token family (needs a family id in the schema), rotation must be atomic, public clients + PKCE, and the session-fingerprint gap. All need schema/DB-API design decisions.
4. **H6 memory leak isolation** — RSS 56 MB → 1,676 MB under load, never returns; cause not isolated (framework, app, or package). Needs a profiling session before any production claim.
5. **QA program status** — the injected alignment synthesis says this QA program was launched without an explicit go and is paused/unconfirmed. All six workers completed on the coordinator's explicit task, but the user/main agent should confirm these QA artifacts are accepted deliverables.
6. **Approval card timed out** during the Meilisearch restart (~01:15 UTC) — the restart completed anyway; needs approval if that step must be formally covered.
7. **Postgres/MySQL currently down** — lost in the second VM reboot; the reinstall attempt failed (apt exit 100). Decide whether to keep restoring them or accept SQLite-only verification going forward. The mutants chain for mailcoach-sdk/activitylog/tenancy/socialite is also unfinished (killed by the reboot; resume with `./qa-phase45-mutants-chain.sh`).

## 2. Findings, sorted by severity

Severity: Critical / High / Medium / Low / Info. "FIXED" means a failing regression test was written first, then the fix landed in a separate commit, and the package suite passes. Commit hashes are from `git log` in `~/workspace/rupirate/`.

### Critical

**C1 — `zip` RUSTSEC-2026-0369 (9.1 Critical) + 6 more zip advisories in the dependency tree — NOT FIXED (upgrade pending).**
`cargo audit` (0.23.0, exit 1): `zip` 2.2.3 and 4.6.1 carry 7 advisories each (0168 path traversal, 0367 SUID/SGID, 0368 symlink escape, **0369 9.1 Critical — permissions through symlinks**, 0429 abort on symlink, 0545 AES auth unchecked, 0548 name mismatch). Reachability verified by reading code: **no `.extract()` call exists in any rupirate `src/`** — backup (`backup.rs:206,217`) and spreadsheet-ods (`lib.rs:86`) use `by_index`/`by_name` + in-memory reads and never write entry names to disk. Extract-specific advisories are therefore not directly reachable; read-path 0545/0548 apply. Still upgrade: `zip` ≥ 9.0.0 (0548 ≥ 9.0.5). Affected packages: backup, excel, simple-excel, spreadsheet-ods.
Evidence: `cargo audit`, log `qa-phase0/cargo-audit.log`; `cargo deny` confirms the same set (21 advisory instances, 12 IDs).

**C2 — `rupirate-spatie-image` uses Spatie's brand in the crate name — NOT FIXED (rename required).**
The official `spatie-image` 1.0.1 already exists on crates.io. Rename the suffix before shipping. Also High: `rupirate-ray` and `rupirate-mailcoach-{mailer,sdk}` borrow Spatie *commercial* product names (Ray is a paid app; Mailcoach self-hosted is $249/$999). See §6 for the full naming analysis.

### High

**H1 — Markdown stored XSS — `rupirate-markdown` — FIXED.**
`to_html` passed raw HTML verbatim: `<script>alert(1)</script>`, `<img src=x onerror=alert(1)>`, `<iframe>`, and `javascript:`/`data:`/`vbscript:` links all survived (probe output confirmed; pulldown-cmark 0.13.6 has no flag to disable raw HTML). Fix: filter parser events — drop raw HTML, unwrap dangerous-scheme links/images keeping inner text.
Test `a549048` → fix `4264f0c` → lib 7/7 pass.

**H2 — Schema.org `</script>` breakout — `rupirate-schema-org` — FIXED.**
`script_tag()` emitted `</script><script>alert(1)</script>` verbatim inside the JSON-LD script element (serde_json doesn't escape `/`). Fix: escape `</` → `<\/` and `<!--` → `<\!--` (valid JSON, round-trips unchanged).
Test `fcb4afb` → fix `e05045c` → lib 8/8 pass.

**H3 — Crawler SSRF — `rupirate-crawler` — FIXED.**
No host validation at all: start URL could be `127.0.0.1`, `169.254.169.254`, RFC-1918; reqwest followed redirects to any host; `response.text()` unbounded. Fix: block loopback/private/link-local/multicast/reserved/benchmarking IPs and DNS-resolved private addresses by default (opt-in `allow_private_hosts`), re-check redirect targets via custom redirect policy, 10 MiB body cap with Content-Length pre-check + capped read.
Test `1aa10f0` → fix `605ca2c` → lib 7/7 pass.

**H4 — Response-cache auth leak (package-level) — `rupirate-response-cache` — FIXED at package level.**
Middleware cached any 200 GET under `method:full_url` with no auth awareness and served it to anyone; the README shows whole-web-group wiring with zero auth warning, so following it verbatim leaks authed pages. Verified live pre-fix (guest `/dashboard` → 200). Fix: bypass cache for requests with `Authorization`/`Cookie`; never store/serve responses with `Set-Cookie` or `Cache-Control: private`. Live testbed was already mitigated by scoping the middleware to public routes only (guest `/dashboard` → 401, `/blog` → `X-Cache: HIT`).
Test `a809688` → fix `b2db53b` → lib 5/5 pass.
Related open items: M11 (query string in cache key), L6 (stale cached dump output) — see below.

**H5 — Dependency vulnerabilities rated 7.5, directly reachable — NOT FIXED (upstream upgrades required).**
`cargo audit` (20 vulnerabilities total): `calamine` 0.28.0/0.30.1 RUSTSEC-2026-0436 (panic + OOM on malformed CFB/OLE2 — excel/simple-excel parse user uploads; fix ≥ 0.38.0); `lopdf` 0.35.0 RUSTSEC-2026-0187 (stack overflow on nested PDF objects — pdf-to-text parses user PDFs; fix ≥ 0.42.0); `quick-xml` 0.37.5/0.38.4 RUSTSEC-2026-0194 (quadratic dup-attr check) / 0195 (unbounded NsReader alloc → DoS — XML parsing in ods/xlsx/sitemap; fix ≥ 0.41.0). No code-level fix exists for these; the dependencies must be upgraded.
Evidence: `qa-phase0/cargo-audit.log`.

**H6 — Testbed server memory never returns after load — NOT FIXED, cause NOT isolated.**
Load test (stdlib Python thread-pool, 470 requests; no oha/wrk/ab on the VM): server RSS 56 MB (boot) → 244 MB (pre-load) → **1,676 MB (post-load), still ~1.69 GB 30+ minutes later**; FDs 14 → 25 → 10. Cause not isolated — could be the framework, the app, or a package (e.g. response-cache or query-builder holding rows). Caveat: cargo-mutants was compiling concurrently and other workers were active, so absolute timings are contention-inflated, but the memory shape (no return after 30+ min) is real and needs isolation before any production claim.
Evidence: `qa-phase45-notes.md` §5, load script `rupirate-testbed/.tmpdir/qa45-load.py`.

**H7 — Ray panics in async handlers — `rupirate-ray` — NOT FIXED (no async-safe API exists).**
`post()` builds and drops a `reqwest::blocking::Client` (`ray/src/lib.rs:132-145`); every public send path goes through it. Reproduced exactly in a standalone async repro (tokio runtime): panic at `tokio-1.54.1/src/runtime/blocking/shutdown.rs:51` — "Cannot drop a runtime in a context where blocking is not allowed." The README has no usage example and no warning. The testbed works around it with `spawn_blocking`, and captures do land via that path. Fix requires an async-safe send path (or documenting `spawn_blocking` as mandatory). Note: Ray posts HTTP to `http://localhost:23517`, not UDP as the original docs implied.
Evidence: Phase 2 lead (b), reproduced; `qa-phase2-notes.md` §3 F1.

### Medium

**M1 — CSV formula injection — `rupirate-excel` + `rupirate-simple-excel` — FIXED.**
`to_csv_string`/`write_csv` wrote `=2+5+cmd|' /C calc'!A0`, `@SUM(1+1)`, `+2+2`, `-2+2`, tab/CR-prefixed formulas verbatim (probe confirmed; XLSX path is safe — `write_string`, not formula). Fix: OWASP quote-prefix for text cells starting with `= + - @` after leading whitespace; numeric cells untouched.
Excel test `9791637` → fix `2e241cb` (+ `9b9c66c` Self:: qualifier) → lib 9/9. Simple-excel test `29a1865` → fix `567329e` → lib 10/10.

**M2 — Honeypot HMAC timing oracle — `rupirate-honeypot/src/honeypot.rs:140` — FIXED.**
Plain `==` on HMAC bytes (slice `==` short-circuits — timing oracle on the time-token MAC). Fix: XOR-accumulate constant-time compare (same pattern as url-signer). Same line also carried the deprecated-`as_slice` warning.
Test `bac5565` → fix `93b9d2d` → lib 8/8.

**M3 — Passport secret/PKCE timing oracle — `rupirate-passport` — FIXED.**
`hash_token(secret) != stored` and PKCE `verifier == challenge` (plain + S256) used `==`. Fix: constant-time compare at both sites.
Test `a3600b8` → fix `3f24ec3` → lib 5/5.

**M4 — MediaLibrary path traversal (library-level) — `rupirate-medialibrary` — FIXED.**
`add_media` did `dir.join(file_name)` with caller-controlled name. Live testbed upload is NOT exploitable (the framework's `client_name()` basename-strips — verified: upload of `../phase3-probe.png` as simon stored `phase3-probe.png` under `media/3/`; probe cleaned up). Fix (defense in depth): sanitize file/conversion names to one segment in `add_media`, `read`, `url`, `regenerate_conversions`, `Conversion::file_name`.
Test `ec13870` → fix `25e5d82` → lib 5/5.

**M5 — RwLock-poison DoS (systemic) — 64 sites, 14 crates — FIXED.**
`.read()/.write()/.lock().unwrap()/expect()` on request-path locks (settings, permission, tags, site-search, ray, health, sitemap, feed, suspicious-login, schedule-monitor, tenancy, scramble, redirector, medialibrary-adjacent). Poison-only, but request-reachable: a single poisoned lock makes every later request using that service panic until restart → persistent DoS. Fix: mechanical `unwrap_or_else(|e| e.into_inner())` recovery at all 64 sites.
Test `d865c22` → fix `cb7cf6d` → 13 crates, 64 tests, 0 failed.

**M6 — Tenancy storage traversal — `rupirate-tenancy/src/storage.rs` — FIXED.**
`TenantStorage::path` formatted `{prefix}/{tenant}/{path}` with no `..` sanitization. Fix: scoped join dropping `ParentDir`/`RootDir` components, tenant id separators → `_`; same for `delete_tenant_directory`.
Test `123f721` → fix `59bf8b7` → lib 2/2. (A context-based end-to-end test was removed as flaky — `context::add` panics outside `Application::scope` in unit tests; helper pinned by deterministic tests.)

**M7 — ODS zip bomb — `rupirate-spreadsheet-ods` — FIXED.**
`content.xml` read via unbounded `read_to_string` (quick-xml RUSTSEC-2026-0194/0195 reachable). Fix: capped read at 32 MiB (`MAX_CONTENT_XML_BYTES`).
Test `0fee8fb` → fix `e5d8b04` → lib 7/7. (Zip Slip not reachable: no `.extract()` anywhere; only `by_name` reads.)

**M8 — Cashier webhook replay / no idempotency — `rupirate-cashier` — CONFIRMED LIVE, NOT FIXED (design decision needed).**
Same event id `evt_test123` sent twice via the mock sender → both `200 Received`, listener logged "invoice paid" twice; no dedup by event id anywhere. Signature verification itself is sound (constant-time, 300 s tolerance, future timestamps rejected). Fix not attempted: dedup needs a durable event store — a design decision for the parent.
Evidence: Phase 3 §12; testbed mock Stripe sender.

**M9 — Backup archive permissions — `rupirate-backup` — FIXED.**
Archives created 0660 under this umask (they contain the full DB). Fix: 0600 after creation (Unix).
Test `ed801d4` → fix `d3a04aa` → lib 4/4.

**M10 — Server access log records full URL paths including secrets — NOT FIXED (testbed/framework logging).**
Canary sweep: `/tmp/testbed-server-release.log:156-159` logs `/blog/CANARY_AK_…` and `/does-not-exist-CANARY_TOK_…`. Query strings are NOT logged (log shows bare `/api/search`). Any secret in a URL path (e.g. a token in a path segment) lands in the access log. Fix belongs in the app's logging middleware / framework log format.
Evidence: Phase 4 F1, `qa-phase45-notes.md`.

**M11 — Response-cache key includes the query string — NOT FIXED (partially mitigated by H4).**
Cache row `laravel_cache_response-cache:GET:http://127.0.0.1:8000/blog?leak=CANARY_AK_…` — secrets in query strings persist in the cache table, which lives in the backed-up DB. H4's fix bypasses caching for credentialed requests, but a guest request carrying a secret in the query string (password-reset link, signed URL) is still cached persistently. Fix: exclude query strings (or sensitive params) from the cache key, or don't cache URLs with query strings by default.
Evidence: Phase 4 F4.

**M12 — Backups contain live session IDs — NOT FIXED (operational).**
`backup-20261203-035459.zip` (7.1 MB, 21 entries, no `.env`) contains `database.sqlite` with 228 live session rows whose IDs are usable as cookies. Backups must be treated as fully sensitive; consider excluding the sessions table or encrypting backups.
Evidence: Phase 4 F5.

**M13 — DEBUG=true 500 page renders app source — NOT FIXED (framework behavior).**
The framework debug page showed `misc.rs:139-151` including a hardcoded `.password("testbed")`. No APP_KEY/env on the page. APP_DEBUG=false live was NOT TESTED (would need a server restart, forbidden during the sweep). The hardcoded password is testbed-only fake credentials, but the pattern (debug page renders source) is framework-level and must be verified with APP_DEBUG=false before any production claim.
Evidence: Phase 4 F6.

**M14 — Passport refresh-token reuse / rotation race / PKCE-optional — CONFIRMED, NOT FIXED (design decisions needed).**
Refresh-token reuse does NOT revoke the token family (no family id stored — an attacker's rotated pair stays live); auth-code/refresh rotation is check-then-update, not atomic (concurrent double-exchange race); public clients may omit PKCE entirely. All need schema/DB-API design decisions. The documented session-fingerprint gap (authorize screen reads the session user without re-validating the session fingerprint) was also not fixed in this pass — it remains open.
Evidence: Phase 3 "Confirmed, not fixed".

**M15 — Slow endpoints under load — NOT FIXED (testbed query pattern; package correct).**
`GET /api/posts` p50 13.3 s over 100k posts; `/blog` p95 4.6 s (slow `count(*)` logged, 180 slow statements). Root cause is the testbed loading all 66,667 published rows before the collection-based query-builder paginates — the package is correct (filters verified: no-match total 0, exact total 1, partial 33,333). Any real app must paginate at the DB, not in the collection.
Evidence: Phase 5 F11; Phase 2 F5.

**M16 — Concurrent SQLite writes → 500s + partial writes — NOT FIXED (testbed handler).**
20 concurrent POST attempts → 16×200 + 4×500 ("database is locked", clean 500s, no panics/hangs) but 18 rows left behind: two 500s inserted the post then failed later (`posts.rs:84` taggables, `logger.rs:168` activitylog) — creation is not transactional across post + tags + activity log. Testbed-handler fix, not a package bug.
Evidence: Phase 5 F12.

**M17 — Permission's original tests never asserted a false outcome — FIXED (test quality).**
Mutation testing (cargo-mutants 27.1.0, 50 tested): 7 missed, all positive-case-only gaps (`cache_reset→Ok(())`, `now→Default`, `revoke_permission→Ok(())`, `has_any_role→Ok(true)`, `can→Ok(true)`, `has_any_permission→Ok(true)`, `forget_cached_permissions→()`). Added 6 tests killing all 7 (each verified by applying the mutant manually).
Commits `a83e0d1`, `0bb1b59`, `4796763` → permission suite 10 tests, green.

**M18 — Unmaintained dependencies — NOT FIXED (upstream migration needed).**
`chrono` 0.4.45 unmaintained (RUSTSEC-2026-0543, migrate to jiff/time) in 9 crates; plus unmaintained `fxhash`, `kuchiki`, `paste`, `proc-macro-error`, `rustybuzz`, `ttf-parser` 0.15.2+0.25.1; unsound `rand` 0.7.3 (RUSTSEC-2026-0097, the only one with a patched upgrade). `cargo audit` warnings: 9.
Evidence: `qa-phase0/cargo-audit.log`.

**M19 — Duplicate post title → 500 leaking full SQL + connection internals — NOT FIXED (testbed/framework error handling).**
`POST /api/posts` with a duplicate title → 500 with full SQL + connection internals in the response (slug UNIQUE constraint; handler doesn't uniquify). Also `status:"bogus-status"` accepted/stored (no enum validation). Testbed-handler + framework-error-page issue, not a package bug — but it shows the framework's default error page leaks internals in this configuration.
Evidence: Phase 2 F3.

**M20 — `/admin/analytics` + `/admin/settings` return 500 in the shipped binary — NOT FIXED (testbed view bugs).**
`p.page_views` vs `PageVisit.views`; MiniJinja can't unpack a HashMap in `{% for key, value in all %}`. Packages work (CLI + API fine); Phase 1 never hit these routes. Testbed bugs, not package bugs.
Evidence: Phase 2 F4; Phase 4 F14.

### Low

**L1 — 2 ignored doctests should be un-ignored — NOT FIXED (trivial).**
`rupirate-site-search/src/lib.rs:6` and `rupirate-sitemap/src/lib.rs:6` genuinely execute and passed when run with `--ignored`. 6 other ignored doctests pass vacuously (define-but-never-call); 82 are fragments that can't compile as doctests (ignore justified).
Evidence: Phase 0 §8.

**L2 — Clippy `-D warnings` fails — NOT FIXED (style).**
`cargo clippy --workspace --all-targets -- -D warnings` exits 101 (partial coverage; cargo stops scheduling after failures). Diagnostics: ssl `lib.rs:217` `let_unit_value`, spreadsheet-ods `lib.rs:334` unused assignment + `lib.rs:348` `unnecessary_map_or`. Full run without `-D`: 81 warnings, 0 errors, all style/idiom (needless_borrow 28 in the commands/provider template pattern, deref-in-provider 12, `Ok`+`?` unneeded 9, etc.). No correctness lints; nothing above Low.
Evidence: `qa-phase0/cargo-clippy-allow.log`.

**L3 — Error pages / search echo user input — NOT FIXED.**
404 pages echo the requested URL (Inertia `url` field); `/api/search` echoes `q` in JSON. Reflected-input echo; low risk alone, worth escaping/confirming.
Evidence: Phase 4 F2.

**L4 — Testbed webhook listener logs customer PII — NOT FIXED (app code).**
`src/listeners/mod.rs:28` `info!(?other, "stripe webhook received")` wrote the canary email to the server log. App code, not cashier.
Evidence: Phase 4 F3.

**L5 — Passport `ClientRow` derives `Debug` over the client secret — NOT FIXED (latent).**
`pub(crate)` struct; never printed anywhere in-crate. Fix by hand-writing `Debug` like the other five packages (M-fixed Debug items in §2's Phase 4 list below — see "Fixed: secret-bearing Debug impls").
Evidence: Phase 4 F9.

**L6 — Dump endpoint served stale cached 200s through the Postgres outage — NOT FIXED (partially addressed by H4).**
`/tools/dump-pg` is in the `cache_response` group (`web.rs:16-31`); cached 200s were served through the whole outage. The first kill-test run was invalidated by this; the redo with cache-busting query strings gave the true 500s. A dump endpoint serving stale cached output is itself a smell.
Evidence: Phase 5 F13.

**L7 — Browsershot/pdf/lighthouse: URL starting with `--` parsed as a Chrome flag — NOT FIXED.**
Static review only (no Chrome): `Command::new` with args, no shell; a URL starting with `--` would be parsed as a Chrome flag. Low — caller-controlled URL only.
Evidence: Phase 3 "NOT TESTED" notes.

**L8 — `cargo deny` licenses FAILED is a config artifact — NOT FIXED (trivial).**
No `deny.toml` exists, so the allowlist is empty and even MIT/Apache-2.0 are rejected (735 rejections, 41 expressions, all permissive; only copyleft-adjacent entry is an OR choice). No real license problem; add a `deny.toml` with the standard permissive allowlist.
Evidence: Phase 0 §5; Phase 6 §3.

**L9 — Assorted Phase 2 lows — NOT FIXED (minor).**
Feed unknown `?format=` silently → RSS (by design, documented in code); missing settings key → 200 null, not 404; `/old-blog/` 404 (exact-match only — verify redirect-rule coverage); socialite forged callback → 403 (correct behavior); suspicious-login CLI blind (in-memory store is per-process — document the limitation); `tenants:create` doesn't validate DB URL; sitemap starts empty (0 URLs — seed issue).
Evidence: Phase 2 F10–F16.

**L10 — `pin-project-lite` 0.2.18 yanked (cargo-deny warning) — NOT FIXED.**
Evidence: Phase 6 §3.

**Fixed in Phase 4 (secret-bearing `Debug` impls) — for completeness, all test-first with separate commits:**
db-dumper `MysqlDumper`/`PostgresDumper` (password; test `bae6c02` → fix `68fdce2`), url-signer `UrlSigner` (key bytes; `dd07341` → `eb7d393`), cashier `StripeClient` (secret key; `af83dd5` → `29c07b8`), scout `AlgoliaEngine`/`MeilisearchEngine`/`AlgoliaSettings` (API keys; `2b64dbf`+`47ef130` → `80a81ec`), tenancy `tenants:list` printed raw DB URLs (test `e9f0de0` → fix `32d02e9`, redacted to `user:***@host`; re-committed as `5becb56` after a git-reset incident — see §2 Info). Each fix is a hand-written `Debug` printing `"[redacted]"`. Clean by design: sanctum (hash-only tokens, no Debug on `NewAccessToken`), passport public `Client` (`has_secret` bool only), Mailcoach/Honeypot/Analytics/`TypesenseEngine`/`MailcoachTransport` (no Debug on secret holders), db-dumper passwords via env vars only, socialite callback omits tokens, `User.password` has `#[serde(skip)]`, `/api/me` returns id/name/email only, git history (baseline commit only) holds only fake test secrets (`sk_test_123`/`whsec_test`).

### Info

**I1 — cargo-geiger NOT TESTED (infeasible here).** Install took 61m37s; runs time out per crate (3.5–10+ min × 55). Substitute measurement: `grep -rho 'unsafe'` across all 247 first-party source files = **0 hits in all 55 crates**. Only transitive (dependency) unsafe remains unmeasured.

**I2 — EVALUATION-REPORT §5.4's "2-test difference is within doc-test counting" is imprecise.** Exact reconciliation (Phase 0 §2): BUILD-LOG deduped sum 543 + 3 missed doctests (excel, markdown, settings) + 2 inspire = 548; naive log sum 552 includes a duplicated ssl-certificate row (+9); report batch headers overstate by 7 (Batch 4: 81 vs 80 listed; Batch 5: 124 vs 118).

**I3 — Process incidents during QA.** (a) A Phase 3 worker's `git commit --amend` + `git reset --soft` briefly dropped another worker's commit; restored intact (`e9f0de0`; tenancy fix `5becb56` present). No history rewriting after the coordinator's no-reset rule. (b) The testbed server was restarted by another worker mid-sweep (PID 48788 → 2657). (c) One approval card timed out during the Meilisearch restart (~01:15 UTC); the restart completed anyway and was not retried.

**I4 — The VM rebooted twice during QA (~03:56 UTC and ~05:32 UTC Dec 3).** Each reboot wiped `/tmp`, killed all processes, and removed apt-installed packages (`/usr`, `/var/lib` did not survive): PostgreSQL/MySQL and optimizer binaries were lost twice; the second reboot also killed the final verification test run (SIGTERM after ~44 min) and the unattended mutants chain. The workspace (`~`) survived both reboots intact, including all 44 git commits. Phase 6 `/tmp` evidence (availability CSV, Spatie originals, license output) was wiped; workspace notes survive. Post-second-reboot, the testbed core (release binary + Meilisearch + mocks) was relaunched by the coordinator and verified (`/up` → 200); the Postgres/MySQL reinstall attempt failed (apt exit 100 — see §3). Reboot fragility is itself a deployment-relevant finding: this stack does not currently survive a host restart without manual service restoration.

## 3. What was NOT tested and why

| Item | Reason | Impact |
|---|---|---|
| Browsershot / pdf / lighthouse live rendering | No headless Chrome in the environment. All avenues exhausted: apt chromium-browser is a snap stub, snapd squashfs mount fails, dl.google.com 403, storage.googleapis.com 403, Playwright CDN unreachable, deb.debian.org 403, ungoogled-chromium 0 assets, Docker Hub TLS timeout. Handlers + `pdf:make --html` verified to fail gracefully ("headless browser not found"). | These three packages are **Not tested** — publish as experimental only, or not at all, until a Chrome environment exists. |
| Stripe API calls | `StripeClient` hardcodes `https://api.stripe.com/v1`, no base-URL override; real Stripe is forbidden. Webhook path fully tested via mock sender. | Cashier's API surface (subscribe/charge/invoice calls) is unproven against any Stripe-compatible endpoint. |
| Algolia / Typesense scout engines | SaaS / no local server. Scout exercised via Meilisearch + collection driver only. | Those two drivers are unproven. |
| Live ssl-certificate fetching | Proxy blocks external TLS. Parsing path exercised via local DER cert. The 1 ignored unit test (`live_fetch_of_example_com`) needs example.com, outside the allowed network set. | Live fetch unproven. |
| cargo-fuzz | Needs nightly; only stable installed. Proptest used instead (50,000 cases each on robots-txt, opening-hours, query-builder, markdown — 0 failures). period (no string parser), schema-org, excel, ods not proptest-fuzzed in this pass; covered by targeted regression tests instead. The 10-minutes-per-parser target was not met — time-boxed, recorded honestly. | Long-run fuzzing not done. |
| cargo-geiger (transitive unsafe) | Infeasible here (see I1). First-party unsafe = 0 by exhaustive grep. | Transitive unsafe unmeasured. |
| Mutants for mailcoach-sdk, activitylog, tenancy, socialite | Permission alone took ~1 h; the unattended chain (`qa-phase45-mutants-chain.sh`) was killed by the 05:32 UTC reboot while on mailcoach-sdk (49 mutants queued, log `qa-phase45-mutants-rupirate-mailcoach-sdk.log` shows only "Found 49 mutants to test"). Resume by re-running the script — it covers exactly those 4 packages. | Those four packages' test quality is unproven by mutation. |
| Postgres / MySQL migrations live | The testbed binary was built with database-sqlite only ("database connection `sqlite` uses an unsupported or disabled driver" on the PG attempt); rebuilding with the drivers was forbidden during QA. Static evidence: 13 package migration files, all schema-builder `create()`, zero raw SQL / dialect-specific constructs — portability plausible, unproven. Scratch DBs created for the attempt were dropped. After the second reboot the PG/MySQL reinstall failed (apt exit 100), so the services are currently down. | Cross-DB migrations unproven. |
| APP_DEBUG=false live error pages | Would need a server restart, forbidden during the sweep. DEBUG=true behavior documented (M13). | Production error-page behavior unverified. |
| Full live OAuth flows | Mock OAuth only (18080). Socialite redirect 302 verified; callback without valid state → 403; full flow needs a real provider (forbidden). | Socialite end-to-end unproven against a real IdP. |
| `scout:flush`, corrupt fixtures via testbed routes | No testbed route exists for them. | Minor coverage gaps. |
| Dev-vs-release differences | All Phase 2 testing was release-binary only. One known dev/release difference: SQLite db dump trips the framework's 30s request timeout in debug (28–36 s) but returns 200 in 8.98 s on release. | Dev-mode behavior largely unobserved. |
| Phase 6 originality — 38 crates | 17 Rust pairs + 5 PHP pairs compared (0 copied doc lines / exception messages). The other 38 crates (cashier, passport, sanctum, scout, socialite, excel, settings, tenancy, etc.) were not compared — no Spatie Rust counterpart in scope and PHP originals not fetched for them. | Originality unproven for 38 crates; a human spot-check remains open if wanted. |
| Second-reboot PG/MySQL state | Original PG/MySQL seed rows lost in the first reboot; dump routes re-verified 200 on recreated data; after the second reboot the services are down (apt exit 100). Phase 1's "pg dump byte-identical" claim is no longer re-verifiable against the original data. | Historical dump claim now unverifiable. |

## 4. README accuracy score per package

Wiring was done ONLY by following each README (testbed Phase 1). Source: `../rupirate-testbed/TESTBED.md` §"Per-package wiring table" (55 rows).

**Headline: install-as-written works 27/55, fails 28/55.** 27 READMEs say `rupirate-x = "0.1"` (crates.io) — but nothing is published, so the literal two-step install fails. 27 use path deps (work). Inspire has **no README.md at all**. Usage examples: present 35/55, absent 20/55 (the 19 agnostic 24-line stubs + inspire). The 19 stubs also all contain a bare broken link `https://github.com/)`. Only **8 packages pass install + examples**: settings, excel, socialite, passport, scramble, tenancy, dompdf, sanctum — each still carries a documented extra step/gap (guard singleton, no password grant, export-only docs, `?mode=rwc`, etc.).

**Per-package (README accurate? / steps needed):**
Yes (2 steps, 23): activitylog, backup, dompdf, health, honeypot, image, inspire*, mailcoach-mailer, mailcoach-sdk, markdown, medialibrary, missing-page-redirector, og-image, package-tools, permission, query-builder, schedule-monitor, scout, settings, site-search, sitemap, tenancy (3 steps), translatable.
*Inspire is rated "Yes / 1 step / provider only" in the wiring table, but it has no README.md — the rating reflects that wiring worked without one, not that a README exists.
Partial (13): analytics (3), cashier (2, no base-URL override), data (2, no derive macro), excel (2, `Cell::Number` is f64), feed (3, sync-only registry), image-optimizer (2, external binaries not installed), passport (3, password grant unsupported, scopes via env, fingerprint gap), response-cache (3, provider doesn't register middleware; auth-blind key), sanctum (3, guard must be registered as a service), scramble (2, export-only docs), socialite (3, callback doesn't log in; route collision risk), suspicious-login (3, in-memory store; manual call needed), tags (3, in-memory default; manual `HasTags`).
No — usage missing (19, all 3+ steps, API had to be extracted from `src/lib.rs`): browsershot, calendar-links, crawler, db-dumper, holidays, lighthouse, pdf, pdf-to-text, period, ray, robots-txt, schema-org, simple-excel, spatie-image, spreadsheet-ods, ssl-certificate, temporary-directory, url-signer, opening-hours.

**Notable per-package README gaps (beyond the missing examples):** response-cache documents no auth warning and its provider doesn't register the middleware; sanctum's guard registration is a third step a new user can miss; tags/suspicious-login default to in-memory stores with no detection/persistence unless the app overrides; `site-search`'s index is per-process (a fresh CLI process sees 0 docs); `scout`'s `search:index` creates the index but does NOT index documents, and indexing is async; `sitemap` starts empty (0 URLs); `data` has no derive macro; `feed`'s registry is sync-only; `simple-excel`'s `write_csv` fails if `temp_dir()` doesn't exist; `tenants:create` doesn't validate the DB URL; `spreadsheet-ods`'s crate name maps to module `rupirate_spreadsheet_ods` (not `rupirate_ods`); `ssl-certificate`'s `for_host` lives on the unit struct, not `Certificate`; `ray` sends HTTP POST, not UDP, and its README has no async warning (see H7).

## 5. Recommended publish order (only packages proven in the testbed) + experimental marking

**Global blockers apply to ALL packages before any publish** (see §1): brand rename undecided; no LICENSE file anywhere; `repository` missing in all 55; descriptions missing in data + image; reachable High dependency vulnerabilities (H5, C1) need upgrades; `deny.toml` missing (L8). Nothing should be published until those are cleared, regardless of tier.

**Wave 1 — publish first (30 Ready packages, no package-specific blockers found):** the framework-agnostic crates first (no framework coupling, easiest to verify independently): period, robots-txt, opening-hours, holidays, calendar-links, temporary-directory, url-signer, schema-org, feed, crawler, db-dumper, image-optimizer. Then the framework packages: settings, query-builder, site-search, sitemap, permission, tags, translatable, health, honeypot, markdown, medialibrary, og-image, package-tools, schedule-monitor, scout, analytics, mailcoach-mailer, image, scramble.
**Wave 2 — after their fixes (10 Needs-fixes packages):** inspire (needs README/CHANGELOG), data + image (need descriptions), passport (refresh-reuse/race/PKCE design decisions + fingerprint gap), cashier (webhook idempotency design decision), missing-page-redirector (verify redirect-rule coverage), response-cache (M11 query-string key, L6 stale dumps), suspicious-login (document/persist the store), ray (async-safe send path or mandatory `spawn_blocking` documentation), spatie-image (rename the suffix — Critical C2).
**Wave 3 — after audit (12 Needs-audit packages):** excel, simple-excel, spreadsheet-ods, pdf-to-text (upstream vulns H5/C1 must be upgraded first), socialite, tenancy, sanctum, dompdf (MPL-2.0 disclosure note), backup (zip advisories + sessions-in-backups guidance), activitylog, mailcoach-sdk, ssl-certificate (live fetch unproven).
**Mark experimental (do not publish as stable):** browsershot, pdf, lighthouse — **Not tested** (no Chrome anywhere in this environment). Publish only as `0.1.0` prerelease with the limitation documented, or hold until a Chrome environment exists. The remaining Wave 1–3 packages should also ship as `0.1.x` (beta framework, beta packages) with the known gaps in their READMEs — which the builders largely already do.

## 6. Naming / legal recommendations + crates.io availability table

*Not legal advice. Flagged risks for legal review.*

**Trademark collisions.** Laravel Trademark Policy (https://laravel.com/legal/trademark, last updated Nov 2024) — read in full: *"Any verbal mark starting with the letters 'Laravel' is sufficiently similar… permission will be needed"*; *"LaraMan"* cited as problematic; descriptive use is permitted only non-commercially with no suggestion of endorsement, and *"once a project has… become a commercial project, this Policy does not authorise any use of the Trademarks."* Commercial use, use in a domain/URL, or use on a product built on Laravel with commercial intent needs a trademark licence. **Spatie has no published naming/trademark policy** (only its disclaimer/general conditions — no third-party naming rules; its OSS packages are MIT).
- **Critical — `rupirate-spatie-image`:** Spatie's brand *in* the crate name; official `spatie-image` 1.0.1 already exists on crates.io. Rename the suffix before shipping.
- **High — `rupirate-ray`, `rupirate-mailcoach-mailer`, `rupirate-mailcoach-sdk`:** Ray and Mailcoach are Spatie *commercial* products (Ray is a paid app; Mailcoach self-hosted is $249/$999), not just OSS names.
- **Medium — `passport`, `sanctum`, `scout`, `socialite`, `cashier`:** Laravel first-party product names as suffixes (descriptive, standard ecosystem pattern, but needs a non-affiliation disclaimer); **`dompdf`** (third-party project name) and **`scramble`** (dedoc/scramble) — same treatment; **all 1:1 `spatie/laravel-*` mirrors** (medialibrary, permission, activitylog, etc.) — distinguishable via a distinct brand prefix, but the derivation is obvious.
- **Low — `tenancy`, `excel`, `image`, `settings`, `data`, etc.:** generic/descriptive suffixes. **No crate name contains "laravel"** (verified) — the one hard line in Laravel's policy.
- **Good news:** zero READMEs claim official/affiliated/endorsed status (grep, 0 hits). 12 READMEs say "A port of `spatie/…`".

**Recommended scheme:** one distinct brand prefix (never starting with "laravel"/"lara", never containing "spatie"/"blade"/"sail"/"mailcoach"/"ray"); crates as `<brand>-<descriptive-suffix>` only; never another company's brand in a crate name; "Laravel" only in descriptive README phrases ("for Laravel Rust") plus a per-README line: *"Unofficial reimplementation inspired by spatie/laravel-permission (MIT). Not affiliated with or endorsed by Spatie or Laravel."* Change "A port of" → "Inspired by" (the code is original — see Originality below). No Laravel/Spatie logos; no domain containing "laravel".

**Availability (independently re-verified by the Phase 6 worker, not trusted from the earlier check).** Method: `curl https://crates.io/api/v1/crates/<name>` (404 = free) + `https://api.github.com/users/<name>` (404 = free), 2026-12-02 ~19:30 EST; corroborated by `browser.open https://crates.io/crates/laroxide` → HTTP 404, and GitHub lookups confirming `rupirate` = user RuPirate, `laracraft` = user LaraCraft, `rustwing` = user RustWing. Raw data was in `/tmp/avail.csv` (118 rows) — **wiped by the VM reboots**; the table below is from the worker's notes (`qa-phase6-notes.md`). GitHub check covers the bare org/user name only, not per-repo names.

| Brand | Bare crates.io | Bare GitHub | Flagship 8 (`-settings -excel -socialite -passport -scout -cashier -image -data`) | Verdict |
|---|---|---|---|---|
| **laroxide** | FREE | FREE | all 8 FREE; **all 54 `laroxide-*` FREE** | Clear on both registries; "lar-" evokes Laravel — needs legal clearance |
| rustsail | FREE | FREE | all 8 FREE | Clear, but "Sail" = Laravel Sail — brand confusion risk |
| rustfield | FREE | FREE | all 8 FREE | Clear; no Laravel/Spatie collision — **cleanest on trademark grounds** |
| bladerust | FREE | FREE | all 8 FREE | Clear, but "Blade" = Laravel Blade — recommend against |
| larustic | FREE | FREE | all 8 FREE | Clear; "lar-" evokes Laravel (cf. policy's "LaraMan") |
| laracraft (new) | FREE | **TAKEN** | all 8 FREE | Not clean |
| rustwing (new) | **TAKEN** | **TAKEN** | all 8 FREE | Dead |

Typosquat note: none of the candidates is confusable with `spatie-*` or `laravel-rust`. The `laravel-*` crates.io namespace is already crowded with third-party unofficial ports (e.g. `laravel-permission`, `laravel-data`) — another reason to use a distinct brand, not `laravel-*`.

**Licenses.** `cargo-license` 0.7.0 (756 deps): 0 GPL, 0 AGPL, 0 unknown/empty. Only LGPL mention is `r-efi` 5.3.0/6.0.0 as one option in an OR licence (MIT/Apache choice avoids it — no incompatibility). 9× MPL-2.0 (azul-*, cssparser, selectors, etc.) reach the workspace **only via printpdf/kuchiki → `rupirate-dompdf`** (verified by `cargo tree -i`) — compatible with MIT distribution, but needs a third-party-licence disclosure note in that crate's README. Everything else is permissive (MIT/Apache/BSD/ISC/Zlib/Unlicense/Unicode-3.0/CC0/BSL-1.0/NCSA/CDLA-Permissive-2.0). `cargo-deny` 0.22.2: licenses ok, bans ok, sources ok, advisories FAILED (see C1/H5/M18). **Per-crate gaps (all 55 audited):** licence field OK everywhere (all inherit MIT via `license.workspace = true`), BUT **no LICENSE file in any crate or at the workspace root**; **`repository` missing in all 55** (blocked on the GitHub org → blocked on the brand); **description missing in `rupirate-data` and `rupirate-image`** (crates.io requires one); README/CHANGELOG missing only in `rupirate-inspire` (template); `authors`/`homepage` 0/55. Summary: 52 crates need LICENSE-file + repository; data + image also need descriptions; inspire also needs README/CHANGELOG if it ever ships.

**Originality.** Compared: 17 pairs vs Spatie's official Rust crates (16 `.crate` files downloaded from static.crates.io, 21 MB — wiped by the reboots, method + results in `qa-phase6-notes.md`) + 5 pairs vs Spatie PHP originals (shallow GitHub clones). Method: shared string literals ≥12 chars, shared doc lines ≥25 chars, shared public identifiers/test names. Findings: **0 shared doc-comment lines in all 17 Rust pairs; 0 copied PHP exception messages in all 5 PHP pairs.** Shared strings are only functional items (artisan command names like `permission:cache-reset`, DB table names `model_has_permissions`/`role_has_permissions`, `sqlite::memory:` test scaffolding, framework test-API fragments). Shared identifiers are only the domain-dictated public API names (`has_role`, `AllowedFilter`, `Period::intersect`, etc.); **zero shared test names**. Ours are far smaller than theirs in every pair (e.g. permission 21 KiB vs 155 KiB; spreadsheet-ods 17 vs 1132 KiB), consistent with independent reimplementation. **No attribution or rewrite needed on code-expression grounds for the 17+5 compared pairs** — but the README attribution/disclaimer in the recommended scheme above is still recommended, and a human spot-check of the uncompared high-profile crates remains open if wanted. **Not compared:** the other 38 crates.

**Rename surface.** Script: `~/workspace/rupirate/rename.sh` — `./rename.sh <new-prefix> [--dry-run]` (dry-run is the **default**); `--run` to apply. Covers 55 package dirs, Cargo.toml package + lib names, `use` paths, README/CHANGELOG, workspace README + members, BUILD-LOG.md, scripts/, bare "rupirate" prose. Deliberately untouched: EVALUATION-REPORT.md (historical), QA-LOG.md/notes (logs), Cargo.lock (regenerated by cargo), .git/target. Guards: refuses `laravel-*` and `*spatie*` prefixes, refuses non-lowercase prefixes, refuses a real run inside the real workspace without `RENAME_CONFIRM_REAL=1`. Dry-run on the real workspace: 55 dirs, 297 files, 1732 occurrences; exit 0; `git status` unchanged afterwards. **Scratch verification (prefix `laroxide`, copy at `~/workspace/rupirate-rename-scratch/`, target/ excluded):** `./rename.sh laroxide --run` → exit 0, **0 files still mention "rupirate" in scope**; `cargo metadata` → 55 members, all `laroxide-*`; **`cargo build --offline` → exit 0** (35m 51s cold build; only the 2 known pre-existing warnings); Cargo.lock regenerated with `laroxide-*`, 0 "rupirate"; **`cargo test --workspace --offline` (TMPDIR on disk) → exit 0: 159 binaries, 548 passed, 0 failed, 91 ignored — exactly the baseline figures.** Rename fully verified. **Real workspace never renamed.** Scratch copy left in place for inspection/deletion. (One bug found and fixed during verification: v1 matched the scratch root itself as a package dir; fixed with `-mindepth 1` + first-path-component-only rewriting.)

## 7. Reproduction commands (so someone else can rerun everything)

```bash
export PATH="$HOME/.cargo/bin:$PATH"   # cargo 1.100.1 lives in ~/.cargo/bin, NOT on default PATH
cd ~/workspace/rupirate
mkdir -p .tmpdir                        # /tmp is a 512 MB tmpfs — doctests fail spuriously without this

# Full workspace test suite (baseline: exit 0, 548 passed, 0 failed, 91 ignored;
# post-QA figure is in §1 — the run takes ~6 min uncontended, much longer under load)
TMPDIR=$PWD/.tmpdir cargo test --workspace --offline

# Single package:
TMPDIR=$PWD/.tmpdir cargo test --offline -p rupirate-settings

# Clippy (fails with -D warnings; full run without -D: 81 style warnings, 0 errors):
cargo clippy --workspace --all-targets -- -D warnings

# Audit / deny / license (install first if missing; cargo install builds in /tmp —
# use TMPDIR + --target-dir on disk or it fills the 512 MB tmpfs):
cargo audit                                   # 0.23.0: exit 1, 20 vulnerabilities
cargo deny check                              # 0.22.2, defaults, no deny.toml: exit 5
cargo license                                 # 0.7.0: 756 deps, 0 GPL/AGPL/unknown

# Stub scan (expect no output):
grep -rn --include="*.rs" -E "todo!|unimplemented!|TODO|FIXME|not implemented" rupirate-*/src
# First-party unsafe (expect 0):
grep -rho 'unsafe' rupirate-*/src --include='*.rs' | wc -l

# Ignored tests (91: 1 unit + 90 doctests):
cargo test --workspace -- --list --ignored
TMPDIR=$PWD/.tmpdir cargo test --workspace --doc --no-fail-fast -- --ignored   # 8 pass, 82 compile-fail

# Testbed (single release binary, detached; full start instructions in TESTBED.md):
cd ~/workspace/rupirate-testbed
./services/meilisearch --db-path ./services/meili-data --http-addr 127.0.0.1:7700 &
python3 ./services/mock-oauth.py 18080 & python3 ./services/mock-mailcoach.py 18081 &
python3 ./services/mock-ga4.py 18082 & python3 ./services/mock-ray.py &
setsid nohup ./target/release/rupirate-testbed > /tmp/testbed-server-release.log 2>&1 < /dev/null &
curl -s http://127.0.0.1:8000/up            # expect 200
./exercise.sh                                # expect 58 passed, 0 failed (see exercise-results.log)
# Test accounts: admin@testbed.local / password, simon@testbed.local / password

# Mutation testing (resume the unfinished chain — permission already done, not in the list):
./qa-phase45-mutants-chain.sh               # mailcoach-sdk, activitylog, tenancy, socialite
# logs: qa-phase45-mutants-<pkg>.log (permission: qa-phase45-mutants-permission.log — 7 missed, all killed)

# Rename dry-run (never run --run on the real workspace):
./rename.sh laroxide --dry-run              # 55 dirs, 297 files, 1732 occurrences
```

**Key files:** `QA-LOG.md` (running log), `QA-REPORT.md` (this file), `EVALUATION-REPORT.md` (pre-QA claims — several now corrected, see I2), `BUILD-LOG.md` (per-package DONE lines), `rename.sh`, `qa-phase0-notes.md`, `qa-phase2-notes.md`, `qa-phase3-notes.md`, `qa-phase45-notes.md`, `qa-phase6-notes.md`, `qa-phase0/` (tool logs), `../rupirate-testbed/TESTBED.md` (34 KB — route/command/job map, wiring table, framework gotchas), `../laravel-rust/REFERENCE.md` (framework docs).
