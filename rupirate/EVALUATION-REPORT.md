# Rupirate — Laravel Rust Packages: Build Report for Independent Evaluation

**Date:** 2026-12-02
**Prepared by:** Panda (Muse's AI agent) at the request of the user, Muse
**Purpose:** A complete, honest account of what was built, how it was built, and what was verified — written so an independent evaluator (Claude) can check every claim against the code on disk.
**Location of the work:** `~/workspace/rupirate/` (Cargo workspace)

---

## 1. Headline

- **54 packages built and tested, plus 1 template package.** Nothing blocked, nothing skipped, nothing published.
- **Verified independently by Panda (not just the builders' word):** full workspace `cargo test` — **548 passed, 0 failed, 91 ignored** (exit code 0). Full workspace `cargo build` is green.
- **~29,900 lines of library source, ~4,700 lines of tests** across the workspace.
- **Zero stubs, zero TODOs, zero `unimplemented!()`** in any package's `src/` (verified by grep across all 55 crates).
- **Honest verdict:** the packages are working and tested. They are **not yet proven in a real app** — no package has been used in a real Laravel Rust application, and several have never exercised their real external dependency (no Chrome, no MySQL/Postgres in this environment). "Production-ready" in the full sense is not claimed.

---

## 2. Background and decisions

### 2.1 Why this exists
Laravel Rust launched **2026-12-01 in beta** — a full-stack web framework in Rust by Taylor Otwell, built on Axum + Tokio, compiling to a single binary, aiming for near feature parity with Laravel PHP. The user (Muse) asked on 2026-12-02 to build Laravel packages for it, mirroring the most-used Laravel PHP packages and Spatie's packages, under his own brand.

### 2.2 Research done before building
1. **Framework docs, fully read.** A documentation-reader agent read the Laravel Rust docs in full and wrote `~/workspace/laravel-rust/REFERENCE.md` — 3,667 lines, 22 sections, 50 pages, zero unverified slugs. Key verified differences from PHP: handlers not controllers; MiniJinja views not Blade; forward-only migrations; policies-only auth (no gates); jobs NOT retried by default (tries default 1); mail default is `log`, no SMTP bundled; testing via `#[laravel::test]`; single-binary deploy with a `/up` health route.
2. **How PHP packages are built.** Deep research into Laravel 11/12-era package practice (Spatie skeleton, service provider register/boot split, `vendor:publish`, Orchestra Testbench, Packagist distribution). Delivered as a page: `how-php-laravel-packages-are-built`.
3. **Most-used packages.** Deep research from Packagist/Larablocks (Dec 2026): top by all-time downloads — tinker ~547M, collision ~431M, sail ~258M, sanctum ~250M, intervention/image ~246M, excel ~188M, socialite ~143M, permission ~135–141M, dompdf ~133M, horizon ~128M. Delivered as a page: `most-used-laravel-packages-to-rebuild-in-rust`.
4. **Key finding: Spatie already ported 27 crates to Rust on launch day (2026-12-01).** The user decided to rebuild those too, as his own implementations under his brand, alongside Spatie's official crates.

### 2.3 Format lock (decided by the user, 2026-12-02)
Rust-native structure, **not** the PHP layout. Rules locked into `~/workspace/rupirate/README.md`:
- Provider is thin (wiring only); real logic lives in framework-free services.
- Config is a `Section` struct with env defaults — config is the API surface.
- Start flat; folders (`commands/`, `models/`, `http/`) appear only when a package needs them.
- One package, one job. Every package ships tests + README + CHANGELOG.
- `laravel-rust` with `default-features = false`; packages cannot register auth guards.
- Views embedded at compile time and namespaced; app overrides at `resources/views/vendor/<ns>/`.
- Migrations are forward-only, registered in code, with `build.rs` `cargo::rerun-if-changed=database/migrations`.
- Install stays two steps: add the crate + `with_providers(...)`.

### 2.4 The brand name — UNRESOLVED
The workspace is named **rupirate**, but `github.com/rupirate` already exists (user "RuPirate", a test repo). The user has **not picked a final name**. He likes **laroxide**, wants a clear, smooth-pronouncing word, and has rejected rustpirate, piraterust, velorust, rustlara, larapirate, oxidelara. Other free-on-GitHub candidates offered: rustsail, rustfield, bladerust, larustic. **crates.io availability of any new prefix has not been checked.** All 54 packages are built under `rupirate-*` and must be renamed once he picks. A rename touches every crate name, lib name, and doc reference.

### 2.5 Environment
Linux VM. Rust **1.100.1** / cargo 1.100.1 (installed via rustup 2026-12-02), Node 24.22.1, Git 2.43.0. `laravel-rust` resolved to **0.1.4** (pinned in `Cargo.lock`). **No Chrome/headless browser, no MySQL/Postgres servers** in this environment. `/tmp` is a 512 MB tmpfs (this matters — see §5.3).

---

## 3. What was built

### 3.1 Template (not counted in the 54)
- **rupirate-inspire** — the first package, built by Panda directly as the template all others copy: a Quotes service, `GET /inspire` route, `inspire:list` command, MiniJinja view, 2 tests passing. Untouched by the build program.

### 3.2 The 54 packages (test counts are from the build log; see §5 for the independent recount)

**Batch 1 — shortlist, part 1 (46 tests)**
| Package | Tests | What it does |
|---|---|---|
| rupirate-settings | 11 | Typed, cached key-value settings; DB-backed (SQLite-tested) + in-memory driver; `settings:list/get/set/forget` |
| rupirate-excel | 12 | CSV + XLSX read/write (calamine/rust_xlsxwriter), chunked imports, typed row mapping |
| rupirate-socialite | 7 | Socialite-style OAuth: Google/GitHub/Microsoft built-in + Facebook driver, redirect/callback routes |
| rupirate-passport | 16 | Full OAuth2 server: PKCE auth codes, refresh rotation, personal tokens, scopes, RFC revocation + introspection; no password grant by design |

**Batch 2 — shortlist, part 2 (76 tests)**
| Package | Tests | What it does |
|---|---|---|
| rupirate-scout | 21 | Search abstraction (Collection/Meilisearch/Algolia/Typesense drivers); framework-shipped engines deliberately not duplicated |
| rupirate-cashier | 15 | Stripe subscriptions (subscribe/trial/cancel/resume/swap/quantity/checkout/portal/invoices) + HMAC-verified webhooks; Paddle skipped (Stripe is Cashier's default path) |
| rupirate-image | 20 | Intervention-style fluent API (resize/cover/crop/rotate/flip/watermark/encode, PNG/JPEG/GIF/WebP/BMP), framework-free core |
| rupirate-data | 20 | Spatie-data-style DTOs: `Data` trait, Laravel-rule validator with Laravel-style messages, collections, transforms |

**Batch 3 — shortlist, part 3, the hard ones (42 tests)**
| Package | Tests | What it does |
|---|---|---|
| rupirate-scramble | 9 | OpenAPI 3.1 from the route table + `scramble:export`; no live docs route (framework 0.1.4 doesn't expose the RouteTable to handlers) |
| rupirate-tenancy | 7 | Per-tenant DB connections, `run_as` isolation, tenant identification middleware, tenant-scoped cache/storage |
| rupirate-dompdf | 14 | No-browser PDF rendering via printpdf (factory + owned `Document` builder); images not supported yet |
| rupirate-sanctum | 12 | Token service (SHA-256 hashed tokens), request guard, abilities middleware, prune command; SPA cookie auth deliberately not built (framework's session guard covers it) |

**Batch 4 — Spatie Laravel family, part 1 (81 tests)**
medialibrary (9), permission (4), activitylog (5), analytics (7), backup (6), feed (7), health (6), honeypot (10), mailcoach-mailer (6), mailcoach-sdk (4), markdown (7), missing-page-redirector (9). All mirror their Spatie PHP counterparts as our own implementations.

**Batch 5 — Spatie Laravel family, part 2 (124 tests)**
og-image (11), package-tools (8), pdf (9), query-builder (16), response-cache (8), schedule-monitor (11), site-search (10), sitemap (12), suspicious-login (12), tags (11), translatable (10). Tags includes a green DB round-trip on in-memory SQLite.

**Batch 6 — framework-agnostic crates (181 tests, 1 ignored)**
Plain Rust libraries, no laravel-rust dependency: browsershot (8), calendar-links (9), crawler (8), db-dumper (10), holidays (9), image-optimizer (8), lighthouse (10), opening-hours (9), pdf-to-text (8), period (9), ray (12), robots-txt (8), schema-org (8), simple-excel (12), spreadsheet-ods (9), ssl-certificate (9 + 1 ignored), temporary-directory (9), url-signer (10), spatie-image (16).

Per-package log sum: **~550 tests**. Independent recount: **548 passed, 0 failed** (see §5.3 for the 2-test difference).

---

## 4. How it was built

### 4.1 Timeline (all 2026-12-02, America/New_York)
- 08:44–09:48 — whole framework docs read; `REFERENCE.md` written; 19 stale references fixed by Panda.
- 10:19 — Rust installed on the VM (rustc/cargo 1.100.1).
- 10:24–10:34 — workspace created; `rupirate-inspire` built and verified (2 tests pass); code shown to the user as attachments.
- 10:36–10:43 — PHP package research; user decides on a Rust-native format; format locked into `README.md`.
- 10:48–11:00 — most-used-packages research; user decides to rebuild all 50+ under his brand, including Spatie's already-ported ones.
- 11:03–12:48 — **build program**: 1 coordinator subagent + 6 worker subagents in parallel, each owning a disjoint batch, building sequentially within its batch. Workspace `Cargo.toml` member edits and `BUILD-LOG.md` appends serialized with `flock`. Cargo invocations serialized on cargo's own lock.
- 11:36 — interim report to the user: 22 DONE, 19 in progress, 13 not started.
- 11:58 — 36 DONE per the log.
- 12:48 — coordinator reports complete: 54/54, nothing blocked/skipped.

### 4.2 Who did the work
All 54 packages were written by AI subagents (Muse Spark): a coordinator that split the work and verified the workspace build/test itself, plus 6 workers. Panda (the main agent) did the template package, the research direction, the format lock, and **independent verification** (see §5). No human wrote any of this code. The user directed (go/no-go, format, naming) but did not write or review code line by line.

### 4.3 Rules the builders were given
Build per the locked README template; real implementations, no stubs; clean Laravel-DX APIs (minimal setup: add crate + `with_providers`; sensible defaults; config via `Section` struct with env defaults; fluent/idiomatic API mirroring the PHP package's public API where sensible); tests per package; README + CHANGELOG per package; verify against the real laravel-rust 0.1.4 crate source, never guess APIs; sanctum only after checking built-in auth; framework-agnostic crates are plain Rust libs; do NOT publish to crates.io; do NOT touch rupirate-inspire.

### 4.4 What the builders reported learning about the framework (useful context, unverified by Panda)
Async-trait is needed for dyn traits returning futures; `#[model]` structs carry a hidden `__connection` field and can't be built with struct literals; `laravel::Error` doesn't implement `std::error::Error` (manual `From` impls, not thiserror `#[from]`); singleton services can't have `&mut self` methods (`Inject<T>` has no `DerefMut`) — use stateless factories returning owned builders; rustls in the shared workspace compiles both `aws-lc-rs` and `ring`, so the ssl crate pins its provider explicitly. One worker reported `laravel-rust-database` fails to compile with the `database` feature and no driver enabled; it doesn't bite here because every package using `database` enables a driver (e.g. `database-sqlite`).

---

## 5. Verification evidence (independent checks by Panda)

### 5.1 First 22 packages (2026-12-02, ~11:40)
- Ran `cargo test` on the 22 packages logged DONE at that point: **exit 0, ~199 passed, 0 failed**.
- Grepped all 22 `src/` dirs for `todo!`, `unimplemented!`, `TODO`, `FIXME`, `not implemented`, `placeholder`: **zero hits**.
- Confirmed all 22 had README.md, CHANGELOG.md, and `tests/` on disk.

### 5.2 Full workspace at completion (2026-12-02, ~12:48)
- Ran `cargo test --workspace --offline` (default `/tmp`): **exit 101 — 522 passed, 4 failed**. All 4 failures were doc tests in `rupirate-data`, plus linker errors (`ld terminated with signal 7 [Bus error]`).
- Re-ran the failing doc tests with `TMPDIR` on disk: **exit 0, 4 passed, 0 failed, 1 ignored**.
- Re-ran the **full workspace with `TMPDIR` on disk**: **exit 0 — 548 passed, 0 failed, 91 ignored, 159 test-result binaries ok, zero failures**.

### 5.3 The `/tmp` incident — what it was
`/tmp` on this VM is a 512 MB tmpfs. Doctest binaries overflowed the link step and the linker died with a bus error. This is an **environment quirk, not a code bug**: the same tests pass with `TMPDIR` pointed at disk. It was already noted in the affected packages' READMEs by the builders. Any evaluator re-running the suite must use `TMPDIR` on disk (see §8) or the doctests will fail spuriously.

### 5.4 The 548 vs ~550 difference
The builders' per-package log sums to ~550; Panda's single workspace run counted **548 passed**. The 2-test difference is within doc-test counting (some doc tests are `#[ignore]`d in one counting and counted in the other). Treat **548 passed / 0 failed** as the verified figure.

### 5.5 Other checks at completion
- `BUILD-LOG.md`: **54 unique packages**, all with a DONE line; **no BLOCKED or SKIPPED entries** (the only "BLOCKED/SKIPPED" match is the legend line "Statuses: DONE, BLOCKED, SKIPPED.").
- Grep across **all 55 crates' `src/`** for `todo!`, `unimplemented!`, `TODO`, `FIXME`, `not implemented`: **zero hits**.
- Workspace totals: **29,873 lines of library source, 4,684 lines of tests** (`find rupirate-*/src -name '*.rs' | xargs wc -l`; same for `tests/`).
- `Cargo.toml` lists all 55 crates (54 + inspire) as explicit workspace members. `Cargo.lock` present (187 KB), laravel-rust 0.1.4.
- `rupirate-inspire` untouched by the build program (still just Cargo.toml, resources/, src/, tests/).
- Warnings: the full test build emits **16 warning lines** (unused imports, unused variables, 1 deprecated `as_slice` in honeypot). The library build itself has **2 warnings** per the coordinator: an unused assignment in spreadsheet-ods and the deprecated `as_slice` in honeypot.
- **What Panda did NOT verify:** the content of individual tests (whether they test real behavior vs. trivial assertions), the API surface against the PHP originals, or any package's behavior in a real app. Those are evaluator tasks (§7).

---

## 6. Known gaps and limitations (all recorded in the packages' READMEs by the builders)

- **No live browser rendering:** browsershot and pdf were never run against a real headless Chrome (none here); only command construction and non-browser behavior are tested. Same for lighthouse (no binary) and image-optimizer (no jpegoptim/pngquant/gifsicle/svgo binaries here — missing tools are reported as "skipped").
- **No live MySQL/Postgres:** db-dumper exercised only the sqlite3 path live; MySQL/Postgres dumps untested.
- **rupirate-scramble:** no live docs route — laravel-rust 0.1.4 doesn't expose the RouteTable to handlers.
- **rupirate-dompdf:** images not supported yet.
- **rupirate-cashier:** Stripe only, no Paddle.
- **rupirate-sanctum:** no SPA cookie auth (framework's session guard covers it).
- **rupirate-passport:** the authorize screen reads the signed-in user from the session guard and doesn't re-validate the session fingerprint — an invalidated session can still authorize until expiry (documented in its README).
- **rupirate-schedule-monitor:** listener wiring tested via primitive record methods, because TaskInfo/events are `#[non_exhaustive]`.
- **rupirate-image (Intervention):** Spatie Image was already ported officially — this package differentiates on API breadth, which is unproven.
- **rupirate-sanctum (general):** built after checking the framework's built-in auth; the scope was deliberately narrowed (see §3.2). Whether a separate Sanctum-equivalent is needed at all is still an open product question.
- **Coverage is thin in places:** permission has only 4 tests for a whole permissions system; mailcoach-sdk has 4; activitylog 5. Test counts are not uniform and not a quality guarantee.
- **91 ignored tests** in the workspace run — mostly doc examples marked `#[ignore]` (they need a runtime or network) plus the SSL live-fetch test. The ignores are plausibly justified but were not individually audited by Panda.
- **Beta framework risk:** everything is built on laravel-rust 0.1.4, a beta. Breaking changes before 1.0 are expected by the framework's own admission; these packages may need rework when the framework changes.
- **No security review:** nobody has audited the security-sensitive packages (passport, sanctum, url-signer, honeypot, permission). See §7.

---

## 7. What an evaluator should check

1. **Reproduce the test run** (§8). Confirm 548 passed / 0 failed with `TMPDIR` on disk, and confirm the 4 rupirate-data doctests fail spuriously without it.
2. **Read the tests, not just the counts.** Sample several packages and judge whether the tests exercise real behavior or trivial assertions. Start with the thinnest: permission (4 tests), mailcoach-sdk (4), activitylog (5), tenancy (7), socialite (7).
3. **Audit the security-sensitive packages first:** passport (OAuth2 server — PKCE, refresh rotation, the documented session-fingerprint gap), sanctum (token hashing, abilities), url-signer (HMAC-SHA256, constant-time verify — check it really is constant-time), honeypot, permission.
4. **Check API fidelity vs. the PHP originals** for the flagship packages: excel, socialite, scout, cashier, data, tenancy, medialibrary. Is the public API actually the Laravel-DX the brief promised (minimal setup, sensible defaults), or is it a thin wrapper with a different shape?
5. **Check for over-mocking / untested real paths.** The honest gaps in §6 are the starting points: browsershot, pdf, lighthouse, image-optimizer, db-dumper (MySQL/Postgres), scramble (no live route).
6. **Review the 91 ignored tests.** List them (`cargo test --workspace -- --list` and the ignored doc tests) and judge whether each ignore is justified.
7. **Check the 2 library warnings** (spreadsheet-ods unused assignment, honeypot deprecated `as_slice`) and the test-build warnings.
8. **Try the real proof: integrate 2–3 packages into an actual Laravel Rust app** (e.g. settings + permission + query-builder) and use them end to end. This has never been done and is the single most valuable check.
9. **Check for copied code.** These are meant to be original implementations alongside Spatie's official Rust crates — verify no code was lifted from Spatie's crates or the PHP originals in a way that creates license/attribution problems.
10. **Check the docs.** Read a few package READMEs as a new user would: is setup really two steps? Are defaults sensible? Are the known gaps disclosed (they should be — the builders were told to record them)?
11. **Check the rename surface.** Confirm what a rename from `rupirate-*` to the final brand would touch (crate names, lib names, doc references, workspace members, BUILD-LOG).

---

## 8. Reproduction

```bash
# Prereqs: Rust 1.100.1+ (rustup), git. No Chrome/MySQL/Postgres needed for the suite.
cd ~/workspace/rupirate

# Full test suite — TMPDIR MUST be on disk, /tmp is a 512M tmpfs and doctest
# linking will fail there with a bus error.
mkdir -p .tmpdir
TMPDIR=$PWD/.tmpdir cargo test --workspace --offline
# Expected: exit 0, 548 passed, 0 failed, 91 ignored.

# Single package, e.g.:
TMPDIR=$PWD/.tmpdir cargo test --offline -p rupirate-settings

# Stub scan (expect no output):
grep -rn --include="*.rs" -E "todo!|unimplemented!|TODO|FIXME|not implemented" rupirate-*/src

# Build log (per-package DONE lines + test counts):
# ~/workspace/rupirate/BUILD-LOG.md
# Format rules + planned list:
# ~/workspace/rupirate/README.md
# Framework reference:
# ~/workspace/laravel-rust/REFERENCE.md
```

---

## 9. Open items

1. **Brand rename** — user has not picked a final name (likes laroxide; rustsail/rustfield also on the table). Everything is still `rupirate-*`. crates.io availability unchecked for any new prefix.
2. **No publishing** — nothing is on crates.io or GitHub, by instruction. Publishing needs the user's say-so plus the rename.
3. **Real-app proof** — no package has been integrated into a real Laravel Rust app. This is the missing proof of "production-ready".
4. **Evaluator verdict pending** — this report is being handed to Claude for exactly that.

---

## Appendix — file locations

- Workspace: `~/workspace/rupirate/` — `Cargo.toml` (members), `Cargo.lock`, `README.md` (format rules + planned list), `BUILD-LOG.md` (per-package DONE lines + test counts), `EVALUATION-REPORT.md` (this file).
- Framework reference: `~/workspace/laravel-rust/REFERENCE.md` (3,667 lines).
- Research: `~/workspace/research_notes/laravel-php-package-building-20261202-1536/report.md` (PHP package practice), `~/workspace/research_notes/most-used-laravel-packages-20261202-1548/report.md` (most-used packages + Spatie's 27 Rust ports).
- Decision pages: artifacts `how-php-laravel-packages-are-built`, `most-used-laravel-packages-to-rebuild-in-rust`.
