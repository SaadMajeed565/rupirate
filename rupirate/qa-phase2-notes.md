# QA Phase 2 — Functional Tests (notes)

Worker: Phase 2 (functional). Date: 2026-12-03 ~04:00–04:30 UTC.
Testbed: release binary `~/workspace/rupirate-testbed/target/release/rupirate-testbed`
(143,779,104 B, built 2026-12-03 03:51 UTC), PID 2657 after restore (see §0).
Raw logs: `qa-phase2-raw.log` (round 1: 95 PASS / 20 FAIL — most FAILs were harness
expectation errors, retested in round 2), `qa-phase2-raw2.log` (round 2: 8 PASS / 6 FAIL —
all 6 explained below), `qa-phase2-run.sh`, `qa-phase2-run2.sh`, `/tmp/p2/cli-batch.log`.
No package source modified. No testbed source modified.

## §0 Environment incident (VM reboot mid-task)

- At ~03:56 UTC the VM rebooted (uptime 0 min). /tmp wiped; every process killed
  (testbed server PID 48788, Meilisearch, 4 mocks, Postgres, MySQL).
- Home/workspace survived: release binary, SQLite DB (100,002 posts / 104 users),
  Meilisearch data, ray-captured.jsonl.
- System state did NOT survive: postgresql 16.15 + mysql-server 8.0.46 (apt-installed
  03:42 UTC) gone — no packages, no /var/lib/postgresql, no /var/lib/mysql.
  Optimizer binaries (jpegoptim/optipng/pngquant/gifsicle/cwebp) also gone.
- Restoration done by this worker (environment restore after infra reboot, not a
  discretionary restart): `services/start-services.sh start`, relaunched the EXISTING
  release binary detached per TESTBED.md (no rebuild), `apt-get install -y postgresql
  mysql-server` (exit 0), recreated `testbed_pg` (notes: 3 rows — emoji, RTL Arabic,
  500-char long) + `testbed_mysql` (notes: 2 rows — emoji, RTL), re-ran
  `tenants:migrate --tenant=acme` (recreated /tmp/acme-test.db, 401,408 B).
  Consequence: the ORIGINAL pg/mysql seed rows were lost with /var/lib, so Phase 1's
  "pg dump byte-identical to direct pg_dump" claim is no longer re-verifiable against
  the original data (dump routes re-verified 200 against recreated data).
- Mock-ray quirk found during restore: `services/mock-ray.py` writes
  `ray-captured.jsonl` relative to its CWD. Started from the testbed root this time,
  captures landed in `~/workspace/rupirate-testbed/ray-captured.jsonl` (3 lines),
  NOT `services/ray-captured.jsonl` (2 pre-reboot lines). Watching the wrong file
  initially looked like "ray sends nothing" — false alarm, see §2.

## §1 Verdict table (55)

| Package | Verdict | One line of evidence |
|---|---|---|
| activitylog | WORKS | `activity_log` 21 rows, "created post" logged for API creates; `activitylog:clean` → 0 deleted |
| analytics | WORKS WITH CAVEATS | 2× `runReport` calls hit mock GA4 (log); `/admin/analytics` 500 is a testbed view bug (`p.page_views` vs struct field `views`) |
| backup | WORKS | `backup:list` → 2 zips (7.17 MB, 7.07 MB); `backup:run` verified Phase 1, not re-run |
| browsershot | NOT TESTED | `/tools/screenshot` → 200 `{"ok":false,"error":"chrome binary not found"}`; no Chrome in env |
| calendar-links | WORKS | `/tools` contains google.com/calendar link + ICS body |
| cashier | WORKS WITH CAVEATS | Webhook: valid 200 Received; tampered/wrong-secret/stale/no-sig → 400; unknown event 200; checkout graceful no-key; Stripe API calls NOT TESTED (hardcoded api.stripe.com, no base-URL override) |
| crawler | WORKS | `CrawlSite` job via `queue:work`: 22 pages, 9.48 s |
| data | WORKS | Valid 200; empty/missing/wrong-type → 422; malformed JSON → 422 `invalid JSON: missing field title`; no `#[derive(Data)]` (manual impl, as README shows) |
| db-dumper | WORKS | `/tools/dump` 200; `/tools/dump-pg` 200; `/tools/dump-mysql` 200 (after PG/MySQL reinstall) |
| dompdf | WORKS | Invoice PDF `%PDF-1.3`, 1,469 B; pdf-text round-trip 1,289 B / 1 page, text "Testbed invoice / Total: $42.00" |
| excel | WORKS | xlsx is real XLSX (PK magic); csv 105 lines; chunk import job 102 rows; corrupt/empty/huge fixtures NOT exercised (no testbed route) |
| feed | WORKS | RSS/Atom/JSON 200; unknown feed 404; unknown `?format=` silently falls back to RSS (documented in code, by design) |
| health | WORKS | `/health` JSON 200, 3 checks ok; `health:check` CLI all pass |
| holidays | WORKS | `/tools`: Christmas 2026-12-25 = holiday, US 2026 list rendered |
| honeypot | WORKS | Valid submit (≥3 s) 200; filled/missing/tampered/too-fast → 422; no-CSRF → 419 (framework) |
| image | WORKS | Upload 4×4 red PNG → thumb 5,005 B; noisy 200×200 PNG → thumb 177,689 B |
| image-optimizer | WORKS | After apt reinstall of binaries: noisy PNG upload `optimized: 1783` bytes saved; with binaries missing (post-reboot) chain silently saved 0 |
| inspire | WORKS | `GET /inspire` 200; `inspire:list` CLI prints quotes; NOTE: no README.md file exists |
| lighthouse | NOT TESTED | `/tools/lighthouse` → 200 `{"ok":false,"error":"lighthouse binary not found"}`; no binary in env |
| mailcoach-mailer | WORKS | `mailcoach-mailer:send-test` → mock logged `POST /api/transactional-mails/send` 200 |
| mailcoach-sdk | WORKS | `/admin/mailcoach` 200, contains "Testbed List" |
| markdown | WORKS | `/blog` renders markdown→HTML; digest mail body rendered with post links |
| medialibrary | WORKS | Uploads media_id 4/5/6 with thumb conversions; `media:regenerate` → 8 conversions; ProcessUpload job ok |
| missing-page-redirector | WORKS WITH CAVEATS | `/old-blog` → 301; `/old-blog/` (trailing slash) → 404, exact-match only |
| og-image | WORKS | CLI: SVG 279 B; PNG 19,910 B |
| opening-hours | WORKS | `/tools` open_now rendered; split days via `day(Mon, [...])` |
| package-tools | WORKS | `package:make qa2-pkg` scaffolded config/commands/views/migrations/tests/README/CHANGELOG (44 K, removed after verify) |
| passport | WORKS | Client-creds → token → `/api/passport-me` 200 `{"scopes":["read"]}`; bad scope 400 `invalid_scope`; wrong secret 401; password grant 400; revoke → reuse 401; introspect revoked `{"active":false}`; no-auth introspect 401; personal client + token issued |
| pdf | NOT TESTED | `/tools/pdf` + `pdf:make --html` → graceful "headless browser not found"; no Chrome in env |
| pdf-to-text | WORKS | dompdf→pdf-to-text round-trip returns text + page count (see dompdf) |
| period | WORKS | `/billing/subscription` 200 renders subscription period dates |
| permission | WORKS | CLI create-role/create-permission/cache-reset; service has full give/revoke/sync API |
| query-builder | WORKS | Exact filter: no-match total 0, exact-title total 1; partial `q` total 33,333; sort/page work; collection-based by design (no SQL pushdown — see Finding F5) |
| ray | WORKS WITH CAVEATS | Via `spawn_blocking`: captures land in mock (see §0). Direct `ray().send()` in async context PANICS — reproduced, see Finding F1 |
| response-cache | WORKS WITH CAVEATS | MISS→HIT, identical bodies (md5 match), forget→MISS, clear works, Set-Cookie NOT replayed; BUT key ignores auth and README shows whole-web-group wiring — see Finding F2 |
| robots-txt | WORKS | `/robots.txt` 200, `Disallow: /admin`, crawl-delay present |
| sanctum | WORKS | `POST /tokens` → token → `/api/me` 200 admin@testbed.local; no/bad token 401; `sanctum:prune-expired` → 0; ability-gated post create works |
| schedule-monitor | WORKS | `GET /schedule-monitor` 200; `schedule-monitor:list` / `:check` healthy |
| schema-org | WORKS | `/blog/seed-post-1` contains `application/ld+json` |
| scout | WORKS | `/api/search?q=quick brown fox` returns keys via Meilisearch; `scout:status` shows driver/host; Algolia/Typesense NOT TESTED |
| scramble | WORKS | `scramble:export` → valid OpenAPI 3.1.0, 64 paths; no live docs route by design |
| settings | WORKS | CLI set/get/forget round-trip; `GET /api/settings/site.name` 200; `/admin/settings` 500 is a testbed view bug (see F4) |
| simple-excel | WORKS | CSV write→read round-trip JSON `{"rows":2,"first":["id","name"]}` |
| site-search | WORKS | `/search` scored results; empty/no-match/2000-char/XSS queries all 200; `site-search:stats` 1000 docs |
| sitemap | WORKS | `/sitemap.xml` 200; `sitemap:generate` 0 URLs (service starts empty, by design) |
| socialite | WORKS WITH CAVEATS | `/auth/facebook` 302 to facebook.com; unknown provider 404; callback w/o valid state → 403 Forbidden; full callback untestable without real Facebook |
| spatie-image | WORKS | Upload: fit 800×600 + grayscale thumb saved |
| spreadsheet-ods | WORKS | ODS write→read round-trip JSON `{"bytes":2090,"rows_read_back":101}` |
| ssl-certificate | WORKS WITH CAVEATS | Local DER parse: valid, matches localhost; live example.com fetch NOT TESTED (proxy blocks external TLS) |
| suspicious-login | WORKS WITH CAVEATS | `check_and_record` runs on login; BUT default store is in-memory per-process → CLI `suspicious-login:list 101` says "No known logins" despite real logins |
| tags | WORKS | CLI create/list/delete round-trip; DB store shared web+CLI |
| temporary-directory | WORKS | `/tools` creates + deletes prefixed temp dir |
| tenancy | WORKS | `X-Tenant: acme` → 200 after migrate; unknown tenant → 404; `tenants:list/create/migrate` work |
| translatable | WORKS | `/api/translated-posts` 200; fr/de titles; `translatable:locales` |
| url-signer | WORKS | `/tools`: signed URL verifies, expiry returned |

Totals: WORKS 44 / WORKS WITH CAVEATS 8 / BROKEN 0 / NOT TESTED (live) 3
(browsershot, lighthouse, pdf — all blocked on missing Chrome/binary, graceful errors verified).

## §2 Known leads — reproduced / refuted

### (a) response-cache serves authed content to guests — REPRODUCED (library + docs), NOT REPRODUCED in this binary
- Code: `rupirate-response-cache/src/response_cache.rs:71-78` — `key_for_url`
  is `format!("{}:{}:{}", prefix, method, url)`; `key_for` is method + full URL
  only. No auth/cookie/user component; config (`config.rs`) has only
  `enabled / ttl_secs / prefix / add_cache_header` — no exclusion or auth option.
- Docs: `rupirate-response-cache/README.md` shows the wiring as
  `middleware.web(|web| { web.append(cache_response); })` — the WHOLE web group —
  with NO auth warning anywhere in the README. It does document the key format
  ("Cache key is method + full URL") and that `set-cookie` headers are never cached.
- Live in this binary: following the README verbatim is exactly what the testbed
  does NOT do — `src/routes/web.rs:12-16` scopes `cache_response` to public
  routes only, with a comment citing the leak. Verified: authed `GET /dashboard`
  200, then guest `GET /dashboard` → 401 (no leak). `GET /blog` MISS→HIT with
  byte-identical bodies (md5 match); `response-cache:forget` → next hit MISS.
- Set-Cookie check: MISS vs HIT responses carry DIFFERENT `XSRF-TOKEN` and
  `laravel_session` values (fresh encrypted cookies per response) — the cache does
  NOT replay another visitor's session cookie. That part of the design is safe.
- Verdict: the vulnerability is real in the library as documented; the running
  testbed is protected only by its deliberate deviation from the README.
  Severity: High (for the library/README); the shipped testbed is not currently
  leaking. Fix direction: auth-aware key / opt-out for authed routes / README warning.

### (b) Ray panics in async handlers — REPRODUCED exactly
- Standalone repro (fresh crate `/tmp/ray-panic-test`, path-dep on rupirate-ray,
  tokio multi-thread runtime, `ray().send()` inside `block_on(async {...})`):
  ```
  BEFORE ray().send() inside async context
  thread 'main' panicked at tokio-1.54.1/src/runtime/blocking/shutdown.rs:51:21:
  Cannot drop a runtime in a context where blocking is not allowed. This happens
  when a runtime is dropped from within an asynchronous context.
  ```
- Root cause: `rupirate-ray/src/lib.rs:132-145` — `post()` builds a
  `reqwest::blocking::Client` and drops it at end of `post()`; every public send
  path (`send`, `send_result`, `label().send()`, `color().send()`, `clear_all()`)
  goes through it. There is NO async-safe send method in the public API.
  The README has no usage example at all and no warning.
- The testbed works around it (`src/http/handlers/misc.rs:82-91`: `spawn_blocking`
  around `ray().send(payload)`), and captures DO land in the mock via that path
  (2× "tools page" payloads in `~/workspace/rupirate-testbed/ray-captured.jsonl`).
  Note the POST itself appears to go out before the panic (panic is on client
  drop); the repro's payload did not appear in the capture file, but that run
  pointed at the mock via default localhost:23517 and the process died mid-shutdown —
  not conclusive either way, and irrelevant: the panic is the finding.
- Severity: High. Any user calling `ray().send()` from a handler (the obvious use)
  panics the request task. Fix direction: async client, or `spawn_blocking`
  inside `send()`, or at minimum a doc warning + `send_blocking` naming.

## §3 Findings (severity + evidence)

- F1 [High] Ray panics in async handlers — see §2(b).
- F2 [High] Response-cache auth-blind key + README shows whole-web-group wiring — see §2(a).
- F3 [Medium] Duplicate post title → unhandled 500 leaking SQL internals.
  `POST /api/posts` (sanctum, write ability) with title "QA2 probe post" twice:
  1st → 200 `{"id":100021,"slug":"qa2-probe-post"}`; 2nd → 500
  `{"message":"UNIQUE constraint failed: posts.slug (Connection: sqlite, Driver:
  SQLite, SQL: insert into posts (...) values (?, ?, ?, ?, ?, ?, ?, ?) returning
  *)","error":"sqlx_core::error::Error","file":"src/http/h..."}`.
  Cause: `src/http/handlers/posts.rs:62-67` builds slug from title with no
  uniquification and no error mapping. (Testbed handler, not a package; the
  packages in the path — activitylog/tags/site-search/scout — all ran fine.)
  Also: `status` validation is only `required, max_length(20)` (posts.rs:48-49),
  so `"status":"bogus-status"` is ACCEPTED and stored (post id 100022, slug "t").
- F4 [Medium] Two documented admin routes 500 in the shipped binary (testbed view
  bugs; packages work). `GET /admin/analytics` → 500 "undefined value
  (./resources/views/admin/analytics.html:10)": view uses `{{ p.page_views }}`
  but `PageVisit` has field `views` (`rupirate-analytics/src/analytics.rs:19-23`).
  The handler itself succeeds — mock GA4 logged 2× runReport 200s.
  `GET /admin/settings` → 500 "cannot unpack: value is not iterable
  (./resources/views/admin/settings.html:7)": view does
  `{% for key, value in all %}` over the `HashMap<String, Value>` returned by
  `Settings::all()`; MiniJinja iterates map keys and cannot unpack them.
  Phase 1's exercise.sh never hit either route, so this is new.
- F5 [Medium] `GET /api/posts` takes 11–17 s per request in the RELEASE binary
  (server log: 129 slow statements; e.g. `rows_returned=66667 elapsed=11s`).
  Attribution: `posts.rs:20-24` loads ALL published posts with `.get()` (no LIMIT)
  and only then passes the Vec to `QueryBuilderService::builder(posts).paginate()`.
  The query-builder package is collection-based BY DESIGN (no SQL pushdown), so
  this is the testbed's usage pattern, not a package defect — but the shipped
  app's main list endpoint is unusably slow at the seeded 100k-row volume.
  Filters/sorts themselves verified correct (§1).
- F6 [Medium] QA infra fragility from the reboot (§0): apt installs + /var/lib do
  not survive a VM reboot; original PG/MySQL seed rows lost; mock-ray's relative
  capture path depends on CWD. Not a package defect; flagging for the coordinator.
- F7 [Medium] README install accuracy: 27 of 55 READMEs tell users
  `rupirate-x = "0.1"` (crates.io) — nothing is published, so the literal
  two-step install FAILS with a cargo resolution error. List: activitylog,
  analytics, backup, cashier, data, feed, health, honeypot, image,
  mailcoach-mailer, mailcoach-sdk, markdown, medialibrary,
  missing-page-redirector, og-image, package-tools, pdf, permission,
  query-builder, response-cache, schedule-monitor, scout, site-search, sitemap,
  suspicious-login, tags, translatable. The other 27 use path deps; inspire has
  no README at all.
- F8 [Medium] Cashier has no base-URL override: `StripeClient` hardcodes
  `https://api.stripe.com/v1` — Stripe API calls cannot be pointed at a mock, so
  subscribe/checkout/portal/invoices API paths are NOT TESTED live (webhook path
  fully verified). No mention of this in the cashier README.
- F9 [Low] Honeypot HMAC verified with plain `==` (non-constant-time):
  `rupirate-honeypot/src/honeypot.rs:140`
  `if expected.as_slice() == given.as_slice()` (Phase 0 finding, re-confirmed
  by reading the code; behaviour otherwise fully correct, §1).
- F10 [Low] Feed unknown `?format=` silently serves RSS — documented in code
  (`FeedFormat::from_name`: "anything else is RSS, the default"), by design.
- F11 [Low] `GET /api/settings/<missing-key>` → 200 `{"key":...,"value":null}`
  instead of 404 (testbed handler choice).
- F12 [Low] `/old-blog/` (trailing slash) → 404; redirector is exact-match only.
- F13 [Low] Socialite callback without a valid provider state/code → 403
  "Forbidden · Laravel" (framework-level rejection of a forged callback).
- F14 [Low] Suspicious-login default store is in-memory per-process: the web
  server records logins, but a CLI process sees an empty store, so
  `suspicious-login:list 101` reports "No known logins" after real logins.
  Documented in README, but makes the list/forget commands useless out of the box.
- F15 [Low] `tenants:create` does not validate the database URL (documented);
  one transient 500 on first `GET /tenant` (X-Tenant: acme) right after
  `tenants:migrate` — 200 on retry 9.85 s later (likely SQLite lock/contention).
- F16 [Low] Sitemap service starts empty: `sitemap:generate` → 0 URLs;
  `--crawl` found only the homepage in Phase 1 (by design, same-host crawl).
- F17 [Info] 19 agnostic READMEs contain the bare broken link
  `https://github.com/)` (all 24-line stubs). All 19 have zero usage examples.
- F18 [Info] Not tested live in this phase: browsershot/pdf/lighthouse (no
  Chrome), Stripe API (F8), Algolia/Typesense scout engines, ssl live fetch
  (proxy blocks external TLS), `scout:flush` (destructive to shared Meilisearch
  index — deliberately not run), `backup:run` (heavy; Phase 1 verified),
  corrupt/empty/huge fixture files (no testbed route exercises them).
- F19 [Info] Shared-state caveat: `health:check` reported 100,022 posts vs
  100,002 seeded — +20 posts from concurrent QA workers. All counts in this
  report are snapshots of a shared DB. My own writes: posts 100021
  ("QA2 probe post") + 100022 ("t", bogus-status), tags/roles/permissions
  `qa2-*` (deleted after verify except role/permission rows), settings key
  (set then forgotten), passport clients 2 + 3 (test-only), 3 uploads
  (media 4/5/6), 1 personal token. `qa2-pkg` scaffold removed.
- F20 [Info] Dev-vs-release: all Phase 2 testing was against the RELEASE binary.
  Nothing observed that works in dev but not release or vice versa in this phase.
  (Phase 1's debug-only 30 s timeout on `/tools/dump` → 503 was not re-tested;
  release serves it in ~9 s.)

## §4 README accuracy (per package)

Columns: Install-as-written (path dep = PASS; `= "0.1"` crates.io = FAIL, unpublished;
no README = FAIL) | Usage example in README (YES/NO).

- PASS + YES (8): settings, excel, socialite, passport, scramble, tenancy,
  dompdf, sanctum. (All 8 carry a documented extra step or gap — see §5.)
- FAIL (crates.io "0.1") + YES (27): activitylog, analytics, backup, cashier,
  data, feed, health, honeypot, image, mailcoach-mailer, mailcoach-sdk, markdown,
  medialibrary, missing-page-redirector, og-image, package-tools, pdf, permission,
  query-builder, response-cache, schedule-monitor, scout, site-search, sitemap,
  suspicious-login, tags, translatable.
- PASS (path) + NO (19): browsershot, calendar-links, crawler, db-dumper,
  holidays, image-optimizer, lighthouse, opening-hours, pdf-to-text, period, ray,
  robots-txt, schema-org, simple-excel, spatie-image, spreadsheet-ods,
  ssl-certificate, temporary-directory, url-signer. (All 24-line stubs: "See the
  crate documentation (cargo doc --open -p …) and the integration tests under tests/".)
- FAIL + NO (1): inspire — no README.md file at all.
- Net: install-as-written works for 27/55 (path deps); fails for 28/55
  (27 crates.io + inspire). Usage examples present in 35/55, absent in 20/55.

## §5 API fidelity vs PHP original (spot checks, live)

- excel: `Cell::Number(f64)` — README documents it explicitly (line 88); matches
  the testbed's `Cell::Number(u.id as f64)`. No `i64` cell; a Laravel dev writing
  integers must cast — minor, documented.
- passport: full OAuth2 server (PKCE codes, refresh rotation, personal tokens,
  scopes, revoke + introspection) — matches PHP Passport's model minus the
  password grant (deliberately excluded, README line 10). Scope allow-list via
  `PASSPORT_SCOPES` env is a Rust-side extra, documented.
- sanctum: token hashing (SHA-256), abilities middleware, prune — matches PHP
  Sanctum's token API; SPA cookie auth deliberately absent (framework session
  guard covers it, README says so). The per-user-type guard singleton is a
  3rd wiring step the README documents.
- cashier: Stripe-only, no Paddle (README); webhook HMAC verify + typed events
  match Cashier's webhook handling. Missing: base-URL override (F8).
- scout: collection/Meilisearch drivers live-verified; Algolia/Typesense drivers
  exist in code but untestable here (no SaaS). `search:index` creates the index
  only; documents must be indexed separately (async — search right after indexing
  returns []).
- query-builder: Spatie-style `allowed_filters / allowed_sorts / paginate` over
  collections — same mental model as spatie/laravel-query-builder, but over
  in-memory collections, not SQL (see F5).
- data: Spatie-data-style DTOs but NO derive macro — the trait is implemented
  manually; a dev expecting `#[derive(Data)]` will be surprised (README shows
  the manual impl; no derive is mentioned).
- feed: `FeedRegistry::register` takes a SYNC builder — cannot query the DB;
  testbed registers static demo items. PHP spatie/laravel-feed builds feeds
  from queries; here the user must cache data elsewhere first. README does not
  call this out.
- tags: default store in-memory; DB persistence needs an explicit store swap;
  `HasTags` implemented manually per model (both documented).
- permission: full give/revoke/sync/roles_of API in the service — matches
  spatie/laravel-permission's model; CLI exposes only create + cache-reset.
- tenancy: header/domain/subdomain identification + `run_as` — matches
  stancl/tenancy's model at the API level; SQLite tenant URLs need `?mode=rwc`.
- response-cache: matches spatie/laravel-responsecache's shape EXCEPT the PHP
  package is auth-aware by default (it does not cache authed responses unless
  configured); the Rust port has no auth concept at all (F2).
- ray: mirrors Spatie Ray's `send/label/color` API, but PHP Ray is async-safe
  by nature of PHP's request model; the Rust port's blocking client panics in
  async handlers (F1). No `send_async` / non-blocking variant exists.
- socialite: redirect/callback routes + drivers match Socialite's shape; the
  callback returns the profile as JSON and does NOT log the user in (README
  states this) — unlike PHP Socialite, where the app logs the user in itself.
- scramble: export-only OpenAPI 3.1 (no live docs route) — documented; PHP
  Scramble serves live docs. Framework limitation, disclosed in README.
- dompdf: `load_html/load_view/set_paper/render` matches Dompdf's shape; images
  not supported yet (README says so).
- suspicious-login: detection (new device/location, /24 proxy) matches the PHP
  package's model; the in-memory default store + manual `check_and_record` call
  (no framework login event) are Rust-side gaps, both documented.
- image / spatie-image: Intervention-style fluent API (`resize/cover/crop/
  rotate/flip/watermark/encode`) — matches Intervention Image's model; two
  packages overlap heavily (image = Intervention-style, spatie-image = Spatie-style
  on the same `image` crate).

## §6 Commands / jobs verified (CLI batch, release binary)

PASS: inspire:list, health:check (3/3 ok), cashier:info, settings list/get/set/
forget round-trip, tags create/list/delete, permission create-role/create-
permission/cache-reset, sanctum:prune-expired (0), schedule-monitor list/check,
scout:status, site-search:stats (1000 docs), translatable:locales,
activitylog:clean (0), backup:list (2 zips), sitemap:generate (0 URLs),
scramble:export (valid OpenAPI 3.1.0, 64 paths), og-image:generate SVG + PNG,
mailcoach-mailer:send-test (mock 200), pdf:make graceful Chrome error,
passport:purge (8 rows), passport:client (+ --personal), passport:token,
response-cache:clear/forget, tenants:list/migrate, package:make (full scaffold),
media:regenerate (8 conversions), testbed:dispatch-demo + queue:work — all 4 jobs
(SendDigest mailed via log mailer; ExportUsers 6,842 B xlsx; CrawlSite 22 pages
9.48 s; ImportSpreadsheet 102 rows) + 1 leftover ProcessUpload (media_id 5).
NOT RUN (deliberate): scout:flush (destructive to shared index), backup:run
(heavy; Phase 1 verified), media:clear (destructive), tenants:create/delete
(extra tenants), site-search:clear (would wipe shared in-memory index view).
NOTE: `suspicious-login:list` requires `<USER_ID>`; `passport:token` requires
--client; `passport:token` on a non-personal client correctly errors
("client 2 isn't a personal access client"). CLI `exit=$?` values in the batch
log are the tail-pipeline's, not the commands' — outputs are the evidence.
One remaining job in `jobs` is a workflow-advance job (onboard-user, 3-day sleep),
not stuck.
