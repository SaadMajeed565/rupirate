# HARDENING-LOG — rupirate production-readiness + security program

Running log. Append timestamped entries as work proceeds. Never record a
secret value here — locations and types only.

## 2026-12-03 ~07:42 EST — Phase 0 (Discovery) started

- Coordinator spawned; 5 worker subagents fanned out, 11 crates each
  (A–C, F–L, M–P, R–S, S–U slices, alphabetical).
- Recon: 55 crates confirmed in `~/workspace/rupirate/`; local git HEAD
  `e852abb` (sync from GitHub rupirate `af2228b`); working tree matches
  GitHub HEAD for source files.
- No CI: no `.github/` directory, no workflows. No workspace
  `rustfmt.toml` or `clippy.toml`. `deny.toml` present (license allowlist,
  added as QA fix L8). Testbed has its own `rustfmt.toml` + `AGENTS.md`.
- `cargo audit` (2026-12-03): **2 vulnerabilities, 9 warnings.**
  - NEW since the fix program: `calamine 0.38.0` RUSTSEC-2026-0628
    (crafted .xls/.xlsb/.ods cause panics and unbounded allocations —
    DoS). Affects `rupirate-excel` and `rupirate-simple-excel`
    (both pin `calamine ^0.38`). `cargo deny check` also fails on this
    advisory (bans/licenses/sources ok).
  - Known: `lopdf 0.35.0` RUSTSEC-2026-0187 (transitive via
    printpdf → dompdf, not reachable for parsing — per FIX-REPORT).
  - Warnings (unmaintained/unsound, all previously known): chrono 0.4.45
    RUSTSEC-2026-0543, fxhash 0.2.1, kuchiki 0.8.1, paste 1.0.15,
    proc-macro-error 1.0.4, rustybuzz 0.20.1, ttf-parser 0.15.2 +
    0.25.1, rand 0.7.3 unsound RUSTSEC-2026-0097.
- Secrets scan (git history + working tree, values never printed):
  - Pickaxe hits all trace to the baseline commit `6321556` (initial
    build) + QA Phase 4 test commit `af83dd5` + QA report commit
    `98dc8c2`. Verified by token-length analysis only: `sk_live` /
    `sk_test` matches are 11-char placeholders (`sk_live_...`) in
    `rupirate-cashier/README.md`, `src/config.rs`, `tests/package.rs`;
    the Phase 4 test uses a 27-char fake test key; `client_secret`
    appears only as a field name / empty default in
    `rupirate-passport/src/http.rs` and `tests/package.rs`.
    **No real secrets found in git history.**
  - Working tree: no `sk_live`/`sk_test`/`AKIA`/`ghp_`/`xoxb-` values
    outside the placeholders above. Testbed `.env` exists (local test
    env, fake creds per QA rules) — key names only recorded, never
    values. Local dev TLS cert/key in
    `rupirate-testbed/services/localhost-{cert,key}.pem` (self-signed
    localhost, excluded from pushes).
- Duplicated utilities found (function-name grep across `src/`):
  - `constant_time_eq` in 4 crates: cashier/webhook.rs,
    honeypot/honeypot.rs, passport/passport.rs, url-signer/lib.rs.
  - `xml_escape` in 2 crates: simple-excel/lib.rs,
    spreadsheet-ods/lib.rs; `escape_xml` in 2 more:
    og-image/og_image.rs, sitemap/sitemap.rs (two names, same job).
  - `percent_decode` in 2 crates: query-builder/params.rs,
    site-search/http.rs.
  - No `util*.rs` / `helpers*.rs` / `common*.rs` files anywhere.

## 2026-12-03 ~07:43 EST — Scope clarification from the user (for Step A2)

- The red-team pass must span **three tiers — simple, medium, and
  dangerous** — so testing feels like the real world.
- Dangerous = real-world-grade attacks (destructive payloads,
  data-corruption scenarios, resource-exhaustion/DoS, auth bypass
  attempts, other high-impact attacks), but ONLY against our own local
  code and test data in the local/test environment — never against
  external systems, real users, or real credentials, and only as safe
  local reproductions plus failing regression tests, never weaponized
  exploits.
- Recorded here and to be written into PHASE0-REPORT.md as the planned
  red-team intensity for Step A2.

## 2026-12-03 ~07:43 EST — Worker 5/5 (R–S slice) completed

- Covered: ray, response-cache, robots-txt, sanctum, schedule-monitor,
  schema-org, scout, scramble, settings, simple-excel, site-search.
- Key facts: **none of the 11 depends on any other rupirate-* crate**;
  7 provider packages, 4 plain libraries; no `resources/views/` in any;
  only sanctum + settings ship migrations in this slice.
- Notable: sanctum token handling (SHA-256 digest stored, Bearer
  `id|secret`); response-cache key is method+URL, refuses
  Authorization/Cookie requests; schedule-monitor exposes unauthenticated
  `GET /schedule-monitor` by default; site-search `GET /search?q=…`
  with hand-rolled percent-decoding; scramble writes files to disk.
- Workers 1–4 still running.

## 2026-12-03 ~07:45 EST — Phase 0 mapping complete

- All 5 workers completed. One full report received (R–S slice);
  the other four workers' previews agreed on the headline finding.
  Map was built by direct mechanical extraction from all 55 crates
  (`Cargo.toml`, `lib.rs`, provider/config, command attributes, route
  strings, README first lines, tests/, migrations/, views/) and
  cross-checked against the received worker report.
- **Confirmed: zero inter-package dependencies.** All 55 crates are
  leaves. 36 provider packages, 19 plain libraries. 46 commands
  across 24 crates (three registration forms found:
  `#[laravel::console::command("…")]`, `#[command(name = "…")]`,
  and struct commands via `app.commands().add::<…>()` — the first
  extraction missed the struct form and was corrected). Real HTTP
  routes in 7 crates; `passport`'s `/api/me` is a doc example + test
  only, not a registered route. Migrations in 9 crates, views in 3.
- Testbed mapped from `src/app.rs` + `Cargo.toml`: 36 providers
  registered, all 55 crates as path deps, routes/handlers/models/
  mock services as recorded in PHASE0-REPORT.md §2.
- PHASE0-REPORT.md written: map (§1), testbed (§2), dependency graph
  (§3), proposed risk-first order (§4), three-tier red-team plan
  (§5, per user clarification), repo-wide issues (§6), open questions
  (§7). No package code, tests, or config were edited; no commits
  made; nothing published or pushed.
- Top repo-wide items: no CI; no workspace rustfmt/clippy config;
  cargo audit 2 vulns (NEW calamine RUSTSEC-2026-0628 + known lopdf
  RUSTSEC-2026-0187) + 9 warnings; cargo deny advisories FAILED;
  duplicated `constant_time_eq` ×4, `xml_escape`/`escape_xml` ×4,
  `percent_decode` ×2; no real secrets in git history (placeholders
  + fake test keys only); `target-audit/` build junk committed to
  GitHub (480 files, not pulled); testbed has no git repo;
  Postgres/MySQL down; full test suite not yet re-run on the pulled
  code (user asked, awaiting answer).
- Awaiting user approval of the §4 order before Step A starts.

## 2026-12-03 ~07:50 EST — Correction after late worker reports

- The four remaining mapping workers' full reports arrived after the
  Phase 0 report was first delivered. Two findings corrected the map;
  both were verified directly against the code before applying:
  - `rupirate-passport` DOES register routes (`GET/POST /oauth/authorize`,
    `POST /oauth/token/revoke/introspect`, gated on `config.routes`,
    default prefix `/oauth` — `src/provider.rs:39-56`). The first
    draft wrongly listed none: the mechanical route extraction only
    saw literal `"/…"` strings and the prefix is a variable.
  - `rupirate-socialite` DOES register `GET /auth/{provider}` and
    `GET /auth/{provider}/callback` (`src/provider.rs:39-45`).
  - Real-route count corrected 7 → 9 crates. Tests note corrected:
    5 crates have an empty `tests/` dir, schema-org has none at all.
    Tags ships 2 migration files.
- PHASE0-REPORT.md updated in place (§1 rows + counts) and a §8
  addendum appended with the Step-A-relevant details from the late
  reports (browsershot/crawler SSRF guards, cashier HMAC 300 s,
  data validate-on-decode default false, db-dumper env passwords,
  spreadsheet-ods 32 MiB cap, temporary-directory non-crypto
  uniqueness, markdown sanitize_events, tenancy X-Tenant header,
  passport secret printed once, and more).
- No change to the proposed order (§4) or the repo-wide issues (§6):
  the corrections strengthen, not weaken, the risk-first ranking
  (passport and socialite were already Group 1).

## 2026-12-03 — Package #1 passport: Step B fixes + Step C verify + Step D DONE

- **Audit:** Panda re-read the whole crate (2,484 lines, commit 1aa1a7b),
  verified by running. Report `PASSPORT-AUDIT.md`: 39 findings
  (1 Critical, 6 High, 14 Medium, 18 Low). Step A approved by user
  ("fix them all").
- **Step B (fixes):** All 39 fixed. Headline: refresh-token reuse
  revokes the family (R-C1) with a 10s grace window that rotates from
  the successor token (plaintext pair unrecoverable — only hashes
  stored); atomic CAS claims + one-transaction issuance (R-H1, R-M1,
  R-M4); PKCE mandatory S256 for public clients, `plain` rejected
  everywhere (R-H2, R-H5); authorize routes behind `Authenticate`
  middleware (R-H3); authorize request bound to the session, not
  hidden form fields (A-M6); revocation requires client auth and
  enforces ownership (R-H4); revoking a refresh token also revokes
  its access token (R-M8); cross-client refresh cannot burn the
  victim's token (R-M7); `Cache-Control: no-store` on token responses
  (R-M6); storage errors are a fixed `server_error` (R-M2); `TokenPair`
  redacts `Debug` (R-M3); audit logging (A-M3); input validation +
  length caps (A-M1, R-L5); lifetime overflow guards (A-L2);
  `getrandom` directly (R-L4); personal-access ownership check
  (A-L13); `revoke_client` cascades (A-L12); token routes throttled
  (A-M4); secrets hidden by default (R-L3); purge keeps the reuse
  tripwire and guards access-token deletion while a live refresh
  token references it. New deps: `getrandom` 0.4, `log` 0.4 (both
  clean in `cargo audit`; the 11 workspace vulns are pre-existing
  and none are passport's).
- **Design decisions (documented in README):** Q1 explicit revocation
  does NOT cascade to the family; Q2 grace 10s; Q3 failed exchange
  does NOT burn the code; Q4 no per-client `--no-pkce` (server
  `pkce_mode=off` only); Q5 no account suspension check in passport;
  Q6 `refresh_reuse_revokes_family` default true.
- **Tests:** 27 integration + 10 unit + 6 doctests (all `no_run`,
  all compile). Red-team suite covers family revocation (single and
  multi-generation), grace-window rotation, concurrent double
  exchange (exactly one succeeds), failed exchange not burning the
  code, public-client PKCE rejection, revocation auth/ownership,
  cross-client refresh, tampered authorize form, purge tripwire
  survival. Clippy clean, fmt clean.
- **Bugs found and fixed during Step B:** (1) the auth-code claim
  referenced a nonexistent `revoked_at` column on `oauth_auth_codes`
  (removed); (2) the FK cascade from `oauth_access_tokens` to
  `oauth_refresh_tokens` deleted the reuse tripwire when the access
  token was purged — fixed by guarding access-token deletion while a
  live refresh token references it (documented in the code and README).
- **Commits (6):** 5d7b7db migrations, 15551e7 hardening, 513efeb
  red-team tests, c782b01 docs + audit report, d705596 multi-generation
  family test, 59c22cd fmt. Local HEAD 59c22cd. NOT pushed (pushes
  need the user's say-so).
- **Step C (re-attack):** the red-team suite re-exercises every fixed
  finding; the multi-generation family test proves reuse kills the
  whole family, not just one pair. `cargo audit` confirms the two new
  deps introduce no vulnerabilities.
- **Step D:** completion report `PASSPORT-COMPLETION-REPORT.md`.
  Awaiting the user's go for package #2 (sanctum).

## Sanctum (#2) — 2026-12-04 — DONE

- **Audit:** `SANCTUM-AUDIT.md` — 21 findings (0 Critical, 1 High,
  5 Medium, 15 Low), audited commit `e852abb`. High R-H1: the guard
  never checked `tokenable_type` — a `User` token with `["*"]`
  authenticated as `Admin` id 1 (proven live, throwaway test,
  deleted after). Mediums: no audit logging (A-M1), tokens never
  expire by default with no list API (A-M2), missing indexes (A-M3),
  test gaps (A-M4), `CheckAbilities::new([])` letting any token
  through (R-M1, proven live).
- **Fixes (Step B):** all 21. Guard type check (strict, no opt-out);
  `can_all(&[])` false; audit logging via `log` (never a token or
  secret value); `list_tokens_for` / `revoke_for_user` /
  `revoke_all_for_type`; input caps on `create_token`; overflow-safe
  expiry; bearer cap at 256 chars; `SANCTUM_REFRESH_LAST_USED_AT`
  (default true); index migration `2026_12_04_000001`; `current_token`
  re-checks expiry; `#[serde(skip)]` on the stored hash; all five
  doctests compile (`no_run`). One new dep: `log` 0.4 (already a
  workspace dep), no new vulns.
- **Design decisions (documented in README):** Q1 guard type check
  strict, no opt-out; Q2 empty ability list denies; Q3 never-expire
  default stays `0` (upstream parity); Q4 audit logging via `log`;
  Q5 `current_token` re-checks expiry; Q6 index migration, no down
  (framework is forward-only); Q7 orphaned tokens are the app's job
  plus the `revoke_all_for_type` escape hatch.
- **Tests:** 31 passed (was 12 + 5 ignored): 3 lib + 9 integration
  + 14 red-team + 5 doctests (0 ignored). 5 tests fail on the
  pre-fix code (cross-type auth, empty abilities, current_token
  expiry, audit logging, input validation). Red-team suite run 3x
  in a row after the parallel-safety fix, 14 passed each time.
  Clippy clean, fmt clean.
- **Bugs found and fixed during Step B:** (1) jiff's `.minutes()`
  panics outside ±10,518,456,960 — the `i64::MAX` test caught the
  first version of the expiry fix; (2) two tests draining the shared
  log buffer in parallel could steal each other's records — the
  buffer is now never drained, tests peek and filter for their own
  marker.
- **Deliberately left alone:** R-L2 slow hash (238-bit secret makes
  brute force infeasible; schema change with no gain); R-L3 token
  binding (accepted design); R-L4 rate limiting (crate has no
  routes); R-L5 timing oracle (no proportionate fix); R-L10 `Debug`
  half (the `#[model]` macro derives it unconditionally).
- **Commits (7):** 51338a2 core security, 0fdd318 audit logging,
  4943b8c service hardening, 875114b indexes, 5368e84 doctests,
  f717781 log-test parallel safety, 9e311a4 docs. Local HEAD
  9e311a4 (plus this log entry). NOT pushed (pushes need the user's
  say-so). Workspace `Cargo.lock` deliberately not committed.
- **Step C (re-attack):** the red-team suite re-exercises every
  fixed finding; 5 tests verified to fail on the audited code, the
  index test verified to fail without the migration file.
- **Step D:** completion report `SANCTUM-COMPLETION-REPORT.md`.
  Awaiting the user's go for package #3 (cashier).

## Socialite (#4) — 2026-12-04 — DONE
- **Audit:** `SOCIALITE-AUDIT.md` (commit 295e7a1), 16 findings:
  0 Critical, 0 High, 5 Medium, 11 Low. OAuth core sound, and
  almost entirely the framework's (state, PKCE, token exchange).
  Findings in the Facebook driver and in completeness gaps.
- **Fixes (user: "fix them all with your defaults"):** Graph API
  v19.0 -> v26.0 as a constant the tests assert (A-M1); Facebook
  email no longer marked verified (A-M2, approved behavior change);
  per-login nonce bound to the browser, constant-time check before
  the profile is fetched (R-M1); Facebook driver on the no-redirect
  `for_provider()` client (R-L1); provider errors become a generic
  502, description logged never reflected (A-L5); login routes
  throttled 60/min per IP, own bucket (A-L6); audit logging via the
  `log` facade, never the code, state, or a token (A-L7); `drivers()`
  hardcoding documented (A-L2); default callback, one-pending-login,
  and the stateless limitation documented (A-L1, A-L3, A-M3).
  Stateless mode NOT built (needs a framework change).
- **Tests:** 7 passed (5 doctests ignored) -> 25 passed, 0 ignored:
  1 lib + 11 package + 8 red-team + 5 doctests (`no_run`). Real
  flow now covered (dummy credentials + HTTP fake): Google and
  Facebook end to end, S256 PKCE wiring, Graph API version,
  unverified Facebook email. Red-team: forged callback, state
  reuse, wrong-provider callback, missing/wrong nonce, provider
  error reflection, throttle.
- **Bugs found during Step B:** (1) the first nonce check returned
  "skip" when the session held a nonce but the cookie was missing,
  so the callback fell through to a real network call and hit the
  30s timeout — a missing cookie is now a mismatch, caught by the
  red-team test; (2) the HTTP fake's pattern must match the whole
  URL, so the `/me` fake needed a trailing wildcard for its query
  string.
- **Deliberately left alone:** A-M3 stateless (framework change);
  R-L2 ID token exp/iat/nonce (framework; `aud` and `iss` checked);
  R-L3 callback panic without a session (framework); A-L8 route
  collision (app-level prefix choice).
- **Commits (3):** 01e17ab fix + 0.2.0 bump, d528e99 tests,
  88ae6e3 docs. Local HEAD 88ae6e3 (plus this log entry and the
  completion report). NOT pushed, NOT published (user decides).
  Workspace `Cargo.lock` deliberately not committed.
- **Step C (re-attack):** full suite 25 passed; clippy 0 warnings;
  fmt clean; `cargo publish --dry-run` passes (14 files);
  testbed `cargo check` passes. The QA mock-OAuth flow was not
  re-run against the testbed; the crate's own real-flow tests cover
  the same path with the HTTP fake.
- **Step D:** completion report `SOCIALITE-COMPLETION-REPORT.md`.
  Awaiting the user's go to publish 0.2.0 and for package #5
  (permission).

## Permission (#5) — DONE 2026-12-05

- **Audit:** 14 findings (0 Critical, 0 High, 5 Medium, 9 Low),
  `PERMISSION-AUDIT.md`, commit 611f0c8.
- **Fix (Step B):** all 14 fixed, version 0.2.0. `has_all_roles(&[])` /
  `has_all_permissions(&[])` now deny (deliberate Spatie break);
  `log`-facade audit logging for grants, revokes, syncs, deletes
  (info) and middleware denials (warn); new `RequireRole` /
  `RequirePermission` middleware (any/all, model_type, guard; 403
  deny, fail closed on DB error); sync dedupes names and passes `tx`
  explicitly; `revoke_*` errors on missing names; dead cross-guard
  check removed; CLI `--guard` option on both create commands;
  `database-sqlite` added as a real dependency (standalone `cargo
  check` failed without a backend, same gap as sanctum); cache kept
  in-process-only per the approved default, limitation stated bluntly
  in the README. README rewritten (crates.io first, path without
  `/rupirate/`, no testbed mention, "Inspired by" wording, 0
  em-dashes). CHANGELOG 0.2.0 entry.
- **Tests:** 25 passed -> 40 passed, 0 failed: 2 lib + 7 middleware
  (session-auth HTTP tests) + 25 package + 4 red-team + 2 doctests.
  Red-team: empty-list denial even for a user holding everything,
  sync dedupe plus atomicity on unknown name, cross-guard assignment
  fails both ways, out-of-band revoke stays stale until reset (pins
  the documented cache limitation).
- **Bugs found during Step B:** (1) Parser command structs are not
  auto-discovered by `app.discover()` (only `#[command]` functions
  are), so the create commands needed explicit
  `app.commands().add::<...>()` in the provider; (2) the tool
  pipeline wrote literal `<redacted>` bytes into 5 lines across 3
  files (the `sqlite::memory:` URL, `Option<RememberToken>`, two
  `make_user` lines copied from redacted output), repaired byte by
  byte; (3) `RequireRole::<User>::new([])` needs `[] as [String; 0]`
  for type inference.
- **Deliberately left alone:** shared cache store (approved, a real
  feature); no `DOCUMENTATION.md` (README is the full guide, like
  cashier); `can()` returning false is not logged (a read, not an
  event).
- **Commits (3):** 1349998 fix + 0.2.0 bump + tests, db71204 docs,
  plus this log entry and the completion report. Local HEAD
  db71204 (plus this commit). NOT pushed, NOT published (user decides).
  Workspace `Cargo.lock` deliberately not committed.
- **Step C (re-attack):** full suite 40 passed; clippy 0 warnings;
  fmt clean; `cargo publish --dry-run` passes (16 files, 155.5 KiB);
  testbed `cargo check` passes; testbed suite 12 passed with
  services up, including the new `tests/permission.rs` round-trip
  test (assign, check passes, revoke, check fails). The 3
  testbed_fixes failures seen mid-run were Meilisearch/mock-service
  "Connection refused" with services down, unrelated to permission.
- **Step D:** completion report `PERMISSION-COMPLETION-REPORT.md`.
  Awaiting the user's go to publish 0.2.0 and for package #6
  (tenancy).
