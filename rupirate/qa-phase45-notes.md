# QA Phase 4 + 5 Notes — Worker b8d323b2

Started 2026-12-03 ~03:55 UTC. Testbed release binary PID 48788 on 127.0.0.1:8000, /up → 200.
APP_DEBUG=true in testbed .env (live). APP_DEBUG=false live test NOT possible without restart (forbidden) — static check only.

## Canaries (all FAKE, planted by me 2026-12-03)
- CANARY_AK_4F8Q2Z7X9K1M — fake API key
- CANARY_PW_9K3M7D2Q5W8X — fake password
- CANARY_TOK_Z5T8V2B6N9Q4R7 — fake token
- canary45@example.invalid — fake email
- CANARY_SECRET_S3CR3T_77 — fake webhook secret

## Phase 4 — Data-Leak Sweep
(to fill)

## Phase 5 — Robustness / Test Quality
(to fill)

## Findings
(to fill)

## Phase 4 — Data-Leak Sweep (done 2026-12-03 ~04:10 UTC)
Canaries planted: post id 100002 (title+body), settings canary.api_key (+canary.secret, later removed), query strings, Bearer header, failed-login password, contact form, Stripe webhook payload.
HITS:
- F1 (Medium): server access log logs full URL PATH incl. canaries (/tmp/testbed-server-release.log:156-159). Query strings NOT logged.
- F2 (Low): 404 pages echo requested URL (Inertia `url` field); /api/search echoes `q`.
- F3 (Low): testbed listener src/listeners/mod.rs:28 `info!(?other)` logs webhook customer email (canary email, log line 165). App code, not cashier.
- F4 (Medium, compounds Phase 3 cache-key issue): response-cache key = full URL incl. query string; cache row `laravel_cache_response-cache:GET:http://127.0.0.1:8000/blog?leak=CANARY_AK_...` persists secrets from query strings into the cache table (which is in the backed-up DB).
- F5 (Medium): backup zip (backup-20261203-035459.zip, 7.1MB, 21 entries, NO .env) contains database.sqlite with 6 canary hits (expected) + 228 live session rows (session IDs usable as cookies). Backups must be treated as fully sensitive.
- F6 (Medium, framework debug page): DEBUG=true 500 page renders app SOURCE around the error site (misc.rs:139-151 incl. hardcoded `.password("testbed")`). No APP_KEY/env on the page. APP_DEBUG=false live NOT TESTED (restart forbidden).
CLEAN: storage/logs/*, mock logs, ray-captured.jsonl (fixed payload), activitylog properties empty, contact response, sessions table (no canary), 500 page has no secrets.
DEBUG/Serialize FIXES (all test-first + separate fix commit, all green):
- db-dumper MysqlDumper/PostgresDumper Debug printed password: test bae6c02, fix 68fdce2.
- url-signer UrlSigner Debug printed key bytes: test dd07341, fix eb7d393.
- cashier StripeClient Debug printed secret key: test af83dd5, fix 29c07b8.
- scout AlgoliaEngine/MeilisearchEngine/AlgoliaSettings Debug printed API keys: tests 2b64dbf+47ef130, fix 80a81ec.
- tenancy tenants:list printed raw DB URLs: test e9f0de0, fix 32d02e9 (password -> ***). Live verification needs rebuild (forbidden) — package test is the evidence.
CLEAN BY DESIGN: sanctum (hash-only tokens, no Debug on NewAccessToken), passport public Client (has_secret bool; ClientRow pub(crate) Debug holds secret but never printed — Low latent), Mailcoach/Honeypot/Analytics/TypesenseEngine/MailcoachTransport (no Debug on secret holders), url-signer constant-time verify lib.rs:193, db-dumper passwords via env only, socialite callback omits tokens, User.password #[serde(skip)], /api/me id/name/email only, git history 1 commit with only fake test secrets.
URLS: socialite redirect = client_id+state+PKCE challenge only; passport authorize puts only single-use auth code in redirect query (by design); signed URLs = signature+expires only.
INCIDENTAL: /admin/settings 500 pre-existing (MiniJinja `{% for key, value in all %}` can't unpack settings.all(); testbed template bug, CLI+API fine). /tools/dump-pg transient 500 "dump binary not found: pg_dump" once, retry 200.
NOTE: testbed server restarted by another worker mid-sweep (PID 48788 -> 2657).

## Phase 5 — Robustness (in progress)
LOAD (qa45-load.py, stdlib threads): /up p50 4ms p95 375ms; /blog p50 85ms p95 4.6s p99 7.9s 1x500; /api/posts p50 13.3s p95 16.2s; /search p50 148ms p95 3.2s; POST /api/posts 16x200+4x500 p50 5.0s. Caveat: mutants compiling + other workers concurrent. RSS 56MB boot -> 244MB pre-load -> 1,676MB post-load, STILL 1,681MB 4+ min after; FDs 14->25->22. Partial-write atomicity: 20 POSTs, 18 rows (2 failed-after-insert at posts.rs:84 taggables / activitylog logger.rs:168, "database is locked").
KILL: Meilisearch 04:11:24-40 fast 500s, recovered; Postgres 04:13:18-28 fast 500s (cache-bust redo; first run invalidated by response cache on /tools/dump-pg), recovered; MySQL 04:13:55-04:14:08 fast 500s, recovered. 0 panics in server log throughout. All services verified up after.
MIGRATIONS: SQLite verified (fresh DB 25 migrations, all package tables, rerun no-op). PG/MySQL NOT TESTED live (binary is sqlite-only; scratch DBs testbed_pg_mig/testbed_mysql_mig created, unused). Static: 13 migration files, all schema-builder, no raw SQL.
MUTANTS: cargo-mutants 27.1.0 installed; permission run restarted with TMPDIR outside workspace after recursion failure; 50 mutants, running (qa-phase45-mutants-permission.log).

## Findings list (draft)
- F1 Medium: access log records URL paths (secrets in paths land in logs).
- F2 Low: error pages / search echo user-supplied URL/query input.
- F3 Low: testbed webhook listener logs customer email at INFO.
- F4 Medium: response-cache key includes query string (secrets persisted in cache table + backups).
- F5 Medium: backups contain live session IDs + full DB (treat as sensitive).
- F6 Medium: DEBUG=true 500 page renders source incl. hardcoded creds in shown lines.
- F7 High (fixed): Debug printed DB passwords/API keys/Stripe key/signing key (7 structs, 4 pkgs).
- F8 Medium (fixed): tenants:list printed raw DB URLs with embedded passwords.
- F9 Low (latent): passport ClientRow pub(crate) Debug holds client secret; never printed in-crate.
- F10 High: server RSS 244MB -> 1.68GB under modest load, no return after load.
- F11 Medium: /api/posts p50 13.3s under load (100k-post list); /blog p95 4.6s.
- F12 Medium: concurrent SQLite writes -> 500s (busy timeout); POST create not transactional (partial writes).
- F13 Low: /tools/dump-pg served stale cached dump during PG outage (dump endpoints cached).
- F14 Low (testbed): /admin/settings 500 (template unpack bug).

## Phase 5 — Mutants (permission COMPLETE 2026-12-03 ~04:45 UTC)
cargo-mutants 27.1.0, `cargo mutants -p rupirate-permission --timeout 300 --no-times`:
50 tested: 7 missed, 33 caught, 10 unviable. Log: qa-phase45-mutants-permission.log.
Missed (all killed by new tests, commits a83e0d1 + 0bb1b59):
1. commands.rs:33 cache_reset -> Ok(()) — killed by cache_reset_clears_stale_permissions.
2. permissions.rs:29 now -> Default — killed by created_timestamps_are_real_times_not_defaults.
3. permissions.rs:176 revoke_permission -> Ok(()) — killed by revoke_permission_removes_direct_permission.
4. permissions.rs:275 has_any_role -> Ok(true) — killed by has_any_role_is_false_without_matching_roles.
5. permissions.rs:290 can -> Ok(true) — killed by can_is_false_without_the_permission.
6. permissions.rs:294 has_any_permission -> Ok(true) — killed by has_any_permission_is_false_without_matching_permissions.
7. permissions.rs:309 forget_cached_permissions -> () — killed by cache_reset_clears_stale_permissions (command clears via that method; verified individually: test FAILED under the mutant).
Verification: applied all 5 first mutants at once -> exactly the 5 new tests failed, 4 originals passed; has_any_permission and forget mutants verified individually; reverted; suite green (10 tests).
Other packages: mailcoach-sdk/activitylog/tenancy/socialite NOT finished in-session; unattended chain running (qa-phase45-mutants-chain.sh, logs qa-phase45-mutants-<pkg>.log).
Workspace cargo check: exit 0, only pre-existing warnings (spreadsheet-ods:334, crawler:290, honeypot:140).

## Final findings list (F1-F14 as in notes above, plus)
- F15 Medium: permission's 4 original tests never asserted a false outcome or a revocation/cache-clear effect — 7/50 mutants survived (all now killed by 6 new tests).
- F16 Info: a concurrent worker's `git reset` dropped committed QA work (32d02e9); re-committed as 5becb56. Shared-master resets need coordination.
