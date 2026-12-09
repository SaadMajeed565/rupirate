# FIX-REPORT — Rupirate post-QA fix program

**Date:** 2026-12-03 (program ran 2026-12-03 ~01:10–03:00 EST)
**Scope:** `~/workspace/rupirate/` (55 crates) + `~/workspace/rupirate-testbed/`
**Source:** QA-REPORT.md (verdict DO NOT SHIP as-is; 48 findings; final QA test run 581 passed / 0 failed / 90 ignored)
**Git:** local-only repo in `~/workspace/rupirate/`. QA baseline commit `98dc8c2`. **26 fix commits** since (listed below). Nothing pushed, nothing published, no renames.
**Method:** 1 coordinator + 6 workers (A deps, B package fixes, C testbed fixes, D memory-leak profiling, E READMEs + licensing, F design proposals). Test-first, separate fix commits, no resets/amends/rebases. Running log: FIX-LOG.md.

## Executive summary

**All fixable findings are fixed.** The dependency vulnerabilities are upgraded, the package security holes are closed, the testbed bugs are fixed and live-verified, the memory leak is isolated and fixed, and every README is complete with LICENSE/repository metadata. The full workspace test suite passes: **596 passed, 0 failed, 88 ignored, 160 binaries** (QA baseline 581/0/90; +15 passed from new regression tests, −2 ignored from the un-ignored doctests). `cargo audit`: 20 vulnerabilities → 1 (transitive only, not reachable — see below). `cargo deny check licenses`: ok. `cargo clippy --workspace --all-targets -- -D warnings`: exits 0.

**What is NOT done (by design):** the brand/rename (waits for the user's pick); cashier webhook idempotency (M8) and passport auth gaps (M14) — both have concrete design proposals written, awaiting the user's decision, and were deliberately NOT implemented; chrono migration (M18 — infeasible as an upgrade, see below); one transitive lopdf 0.35.0 advisory via printpdf → dompdf (not reachable).

## 1. Fixed findings (with commits)

### Dependencies (Worker A)
| Finding | Fix | Commits |
|---|---|---|
| C1 — `zip` RUSTSEC-2026-0369 (9.1 Critical) | zip → 9.9.0 only in lock (backup/simple-excel/ods upgraded; rust_xlsxwriter 0.90.2 → 0.105.0 to remove the last zip 4.6.1 holder; `ZipFile::name()` API adaptation). All 13 zip advisory instances gone. | zip changes in `61b70e0` (see caveat); `4962c15` |
| H5 — calamine/lopdf/quick-xml 7.5s | calamine 0.28.0/0.30.1 → 0.38.0; lopdf 0.35.0 → 0.42.0; quick-xml 0.38.4 → 0.42.0 (with 0.39+ API adaptations in spreadsheet-ods). Zero advisories remain for these three. | `e7bc0dc`, `d7a7a87`, `dd05fe5` |
| L10 — pin-project-lite 0.2.18 yanked | → 0.2.19 (lock-only). | `0f3b817` |

### Package code (Worker B) — 7/7 fixed
| Finding | Fix | Commits (test → fix) |
|---|---|---|
| H7 — Ray async panic | Native async API (`send_async`/`send_result_async`, variants, `clear_all_async` via reqwest async client); sync `post()` runs the blocking send on a dedicated OS thread. Ray 11/11 + 2 doctests pass, incl. the test reproducing QA's exact panic. README async section added. | `8f80203` → `8dd921e` (+ `3979ece`) |
| M11 — response-cache key includes query string | `key_for_url()` strips `?query`/`#fragment`; `key_for()` uses `Request::url()` (no query) instead of `full_url()`. Pre-existing integration test updated to the new secure behavior (not deleted), still asserting HIT/MISS semantics. 6 lib + 5 integration pass. | `9c1264f` → `15427f3` |
| L1 — 2 ignored doctests | `ignore` fences removed in rupirate-site-search and rupirate-sitemap; both pass 1/1. | `0ff9e5f` |
| L2 — clippy `-D warnings` (81 warnings) | `cargo clippy --fix` for mechanical lints + 10 hand fixes + 3 documented `#[allow]`s where the public API is intentional. **Full `cargo clippy --workspace --all-targets -- -D warnings` exits 0, no exclusions.** | `5a0ae60` |
| L5 — passport `ClientRow` Debug over secret | Hand-written `Debug` printing `"[redacted]"` (same pattern as QA Phase 4). Passport 6 lib + 12 integration pass. | `c1a1b7f` → `7ada0d0` |
| L7 — `--` URLs parsed as Chrome flags | `--` separator inserted immediately before the URL in browsershot, lighthouse, pdf. Code-level only (no Chrome here). All 3 failing tests confirmed pre-fix. | `ef9e1d0` → `15954c9` |
| L8 — missing deny.toml | `deny.toml` allowlisting all 41 license expressions in the tree. `cargo deny check licenses` → **licenses ok, exit 0** (was 735 rejections). | `61b70e0` |

### Testbed (Worker C) — 10 fixed, 1 verified already-safe, 1 documented by-design
New release binary built (145,793,368 bytes) and running (PID 18852, `/up` → 200). Tests: new `tests/testbed_fixes.rs` 9/9 pass. Package commits: M12 test `5311aed` + fix `c41047a`; L9 tenancy test `5db975c` + fix `ebfe91d`. Testbed has no git repo — changes are in place in `~/workspace/rupirate-testbed/`.

| Finding | Fix | Live verification |
|---|---|---|
| M10 — access log records secrets in URL paths | Framework kernel owns request logging; no app-level redaction possible, so the fix suppresses the whole `laravel::request` target (`LOG_LEVEL=info,laravel::request=off`). Canary paths absent from the log. Trade-off: in-request log lines lose request context; a framework change would be needed for redaction instead. | PASS |
| M12 — backups contain live session IDs | `BACKUP_EXCLUDE_TABLES` (default `"sessions"`); sanitized temp copy via sqlite3 CLI `DELETE` + `VACUUM`, fails closed. New backup zip: sessions **0 rows** (live DB has 213), users 104 intact. | PASS |
| M13 — DEBUG=true 500 page renders source | `APP_DEBUG=false`, restart. 500s are now generic Inertia Error pages (`{"status":500,"message":"Server Error"}`); no source, SQL, or file paths in any 500 body. | PASS |
| M15 — slow endpoints | `api_index` rewritten: DB-side filter/sort/count + `limit`/`offset`. Single-request `/api/posts` 0.22s (QA p50 13.3s); `/blog` 0.59s (QA p95 4.6s); load-test `/api/posts` 100/100 × 200, p50 1.6s (was 18.4s). Residual 1.6s under load is SQLite lock-wait on reads, not query cost. | PASS |
| M16 — concurrent writes not transactional | `store` in `transaction_with_attempts(3)` (post + activity + tags), Scout indexing after commit. Atomicity proven: rows created == 200 responses in every run. Re-run 20/20 × 200, exactly 20 new rows. First run 16/20 with 4×500 = SQLite `database is locked` under 10-way concurrent writers (retries can still lose under sustained races; no partial rows ever). Same lock causes occasional `/blog` 500s via per-request session upserts — a SQLite single-writer limit, not the M16 bug. | PASS (with caveat) |
| M19 — duplicate title 500 leaks SQL; bogus status accepted | `uniquify_slug` (`slug-2`, …); `status` validated `one_of("draft","published")`. Duplicate title → 200 with slug `-2`; `status:"bogus-status"` → 422. | PASS |
| M20 — /admin/analytics + /admin/settings 500 | `p.views` (was `p.page_views`); settings passes sorted `Vec<SettingRow>` iterated as `{% for row in rows %}` (MiniJinja can't unpack a HashMap). Both 200 authed. | PASS |
| L3 — 404/search echo user input | Verified already-safe, no change: Inertia 404 `url` is percent-encoded + JSON-escaped; Error page renders only status/message; `/api/search` echo is inside a JSON string served as `application/json` + `nosniff`; HTML 404 never echoes the URL. | PASS (no change) |
| L4 — webhook listener logs customer PII | Catch-all logs only `kind`, no payload/PII. Mock `customer.created` with canary email → 200, email absent from the log. | PASS |
| L6 — dump endpoint served stale cached 200s | `/tools/dump*` moved out of the `cache_response` group. `GET /tools/dump` twice → no `x-cache` header. `exercise.sh` dump failures now honestly 500 (PG/MySQL down) instead of stale cached 200s. | PASS |
| L9 — assorted Phase 2 lows | Missing setting key → 404; `/old-blog/` → 301; `/sitemap.xml` → 1002 URLs (was 0); `tenants:create` rejects a SQLite URL without `?mode=rwc` (names the fix) and accepts with it; feed `?format=bogus` still returns RSS — documented as by-design in TESTBED.md. | PASS |

### Memory leak H6 (Worker D) — ISOLATED and FIXED
Cause was in OUR code, not the framework and not a package: `GET /api/posts` loaded all 66,667 published rows per request (~250 MB transient) to serve a 25 KB page. The memory was allocator retention, not a true leak — mimalloc v3 only purges freed pages when a heap collection runs, and an idle server never collects. Worker D reproduced QA's numbers almost exactly (62 MB boot → 1,678 MB post-load) and ruled out the framework, response-cache, and query-builder with A/B tests. The fix is Worker C's M15 DB-side pagination (above). **Confirmed by load re-run of D's `qa45-load.py`: RSS boot ~77 MB → 126 MB immediately post-load (bar: well under ~300 MB; QA post-load was 1,678 MB), ~139 MB idle.** Coordinator independently verified: server RSS ~139 MB, `/api/posts` 0.13s.

### READMEs + licensing (Worker E) — 55/55 on every column
- MIT LICENSE at workspace root + all 55 crates (commit `95d97e3`).
- `repository = "https://github.com/SaadMajeed565/rupirate"` in all 55 crates + workspace root (commit `052462a`); descriptions added to rupirate-data and rupirate-image.
- Install-as-written via path deps in all 54 READMEs (testbed's `../rupirate/rupirate-x` form, correct for a sibling checkout) with an honest "not on crates.io yet" note; 19 broken `https://github.com/)` links fixed (commit `9837c8d`).
- Real usage examples in all 19 stub READMEs, taken verbatim from each crate's own passing doctest and compiled + run in a scratch crate (all 20 examples compiled and ran) (commit `79f213d`).
- Inspire README.md + CHANGELOG.md added (commit `49e9c69`).
- Per-package table (install / example / repository / LICENSE): **55/55 Y on every column** (full table in Worker E's handoff; verified by coordinator: 56 LICENSE files, 56 repository matches, inspire docs present, spot-check OK).

### Design proposals (Worker F) — written, NOT implemented
- [design-cashier-idempotency.md](sandbox://workspace/rupirate/design-cashier-idempotency.md) (424 lines) — M8. Core: durable DB-backed processed-event store (`cashier_webhook_events`, Stripe event id as PK), claimed by a single atomic `INSERT` after signature verification and before dispatch; duplicates return 200 with no listener firing; statuses `processing`/`processed`/`failed`, 5-min claim lease, 30-day retention via `cashier:purge-webhooks`, fail-closed (500) when the store is down. Explicitly at-least-once, not exactly-once. Notes cashier currently has no database at all, so the store is a new dependency surface (pluggable `WebhookEventStore` trait, DB default, in-memory for tests only).
- [design-passport-auth.md](sandbox://workspace/rupirate/design-passport-auth.md) (687 lines) — M14. Core: use the DB's own atomicity and the framework's own auth. (a) Token families: `family_id` on both token tables + `replaced_by`/`revoked_at` on refresh tokens; reuse of a rotated refresh token revokes the whole family; 10s grace window returning the already-issued pair for legitimate retries. (b) Atomic rotation: conditional update (`WHERE id=? AND revoked=false`, affected-row count is the decision) inside `db::transaction`. (c) PKCE: mandatory S256 for public clients, enforced at authorize + token steps, config `pkce_mode` (`public`/`all`/`off`, default `public`). (d) Session fingerprint: attach the framework's `Authenticate` middleware to the authorize routes in the provider.
- Open questions for the user (6 each, in the files): cashier — default on vs opt-in, DB dependency acceptable, table name, store raw payload (PII), retention default, duplicate observability; passport — logout cascade, grace window default, failed code exchange no longer burns the code, per-client PKCE opt-out, deleted/suspended accounts, `refresh_reuse_revokes_family` default off for a first release.

## 2. What remains open and why

| Item | Why open | Decision / work needed |
|---|---|---|
| Brand pick + rename (incl. Critical C2 spatie-image) | Waits for the user's brand pick. Nothing was renamed. `rename.sh` dry-run only, verified end-to-end in a scratch copy under laroxide. | User picks the brand (QA recommends rustfield as cleanest; laroxide needs legal clearance). |
| M8 cashier idempotency | Design proposal written; implementation needs the user's answers (default on/off, DB dependency acceptable, table name, payload storage, retention). | User answers the 6 open questions in design-cashier-idempotency.md. |
| M14 passport auth gaps | Design proposal written; implementation needs schema/API decisions (logout cascade, grace window, PKCE opt-out, etc.). | User answers the 6 open questions in design-passport-auth.md. |
| M18 chrono unmaintained (9 crates) | NOT migrated — infeasible as an upgrade: chrono types are in the public API of 6 of 7 direct crates (breaking major-version redesign, not an upgrade); the testbed calls chrono types directly; and it would not clear RUSTSEC-2026-0543 anyway because lopdf 0.42.0 itself depends on chrono. Advisory is "unmaintained", not a reachable vulnerability. jiff 0.2.46 already in the tree for a future planned major-version migration. | Planned major-version migration (or accept chrono). |
| lopdf 0.35.0 RUSTSEC-2026-0187 (transitive) | Last remaining `cargo audit` vulnerability. Transitive only via printpdf 0.8.2 → dompdf. printpdf 0.8 → 0.13 is a major API rewrite of dompdf's renderer; dompdf is untestable here (no Chrome); and dompdf only *writes* PDFs with lopdf — it never parses untrusted PDFs through it, so the parse-path advisory isn't reachable there. | Upgrade printpdf (major rewrite) or accept. |
| 9 `cargo audit` warnings | Unmaintained chrono/fxhash/kuchiki/paste/proc-macro-error/rustybuzz/ttf-parser + unsound rand 0.7.3. Unchanged from QA. | Upstream migrations. |
| M16 residual | 20 concurrent writes on SQLite can still 500 on lock contention (no partial rows). sqlx's SQLite URL parser has no `busy_timeout` knob; WAL deliberately not enabled (would make file-copy backups stale without a checkpoint). | Postgres/MySQL or file sessions for write-heavy load. |
| M10 trade-off | Suppressing the whole `laravel::request` target loses per-request log context; a framework change would be needed for redaction instead. | Accept, or framework-level redaction. |
| exercise.sh 56/2 | The 2 failures are `/tools/dump-pg` + `/tools/dump-mysql` → 500 because Postgres/MySQL are down (apt exit 100). They now honestly 500 instead of serving stale cached 200s. | Restore Postgres/MySQL or accept SQLite-only. |
| Mutants chain (mailcoach-sdk/activitylog/tenancy/socialite) | Unfinished since QA (killed by the reboot). Resume with `./qa-phase45-mutants-chain.sh`. | Run when wanted. |
| Test data in live DB | Clearly-labelled rows left in place (`WorkerC Conc *`, `WorkerC Verify *`, `Load test post *`) to avoid orphaning activity/tags rows. | Clean up when wanted. |

## 3. Verification evidence (coordinator, independent)

- **Full workspace test suite (coordinator re-run, TMPDIR on disk): exit 0 — 596 passed, 0 failed, 88 ignored, 160 test-result binaries.** Log: `.tmpdir/workspace-test-fix-final.log`. Matches Worker A's independent full run exactly (596/0/88). QA baseline was 581/0/90.
- **`cargo audit` (coordinator re-run): 1 vulnerability, 9 warnings.** Was 20 vulnerabilities. The 1 is lopdf 0.35.0 transitive via printpdf → dompdf (not reachable, see above).
- **`cargo deny check licenses` (coordinator re-run): licenses ok, exit 0.**
- **Clippy `-D warnings` (Worker B): exits 0, no exclusions** (8m01s run). Not re-run by the coordinator (8 min); the commit and the reported run are on record.
- **Live testbed (coordinator):** /up → 200 (PID 18852, RSS ~139 MB); `/api/posts` 200 in 0.13s; guest `/admin/analytics` + `/admin/settings` → 401 (not 500); `/tools/dump-pg` → 500 with no `x-cache` header; all Worker C package commits in the log.
- **READMEs (coordinator):** 56 LICENSE files, 56 repository matches, inspire docs present, descriptions verified by direct grep, robots-txt README spot-check OK.
- **Design proposals (coordinator):** both files exist on disk (424 + 687 lines), no code changed for them.
- **Memory leak (coordinator):** server RSS ~139 MB idle after the fix (QA post-load was 1,678 MB); Worker C's load re-run showed 126 MB post-load.
- **Git hygiene:** 26 forward-only fix commits since `98dc8c2`; no resets/amends/rebases. One attribution blemish: commit `61b70e0` (L8 deny.toml) also swept in Worker A's staged zip-9 upgrade because of `git add` timing — content correct and tested, only the commit message/attribution is wrong; left as-is per the no-reset rule. Working tree clean of tracked modifications (untracked QA/FIX working files only).

## 4. Blocked / needs the user (in priority order)

1. **Brand name pick** — the rename (incl. the Critical spatie-image collision) is blocked on it.
2. **Cashier idempotency design** — answer the 6 open questions in design-cashier-idempotency.md.
3. **Passport auth gaps** — answer the 6 open questions in design-passport-auth.md.
4. **Chrono migration** — accept chrono, or schedule a planned major-version migration (breaking public API).
5. **lopdf 0.35.0 transitive** — accept, or fund the printpdf 0.8 → 0.13 rewrite of dompdf's renderer.
6. **Postgres/MySQL** — restore them (apt exit 100) or accept SQLite-only verification.
7. **Push** — all 26 fix commits are local-only; the user says when to push to GitHub (and whether the design-proposal files go with them — they are untracked `.md` files in the repo root).
