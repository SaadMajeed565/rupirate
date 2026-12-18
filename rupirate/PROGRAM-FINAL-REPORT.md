# Rupirate program — final integration report

Date: 2026-12-15. Integration pass after all package builders finished.
**Nothing was published to crates.io and nothing was pushed to GitHub in
this program.** Local git commits only (see Commits). Ship needs the
user's explicit go (see Ship plan and Needs from user).

## Headline state

- **69 packages wired into the facade** (`rupirate` 0.4.0 prepared):
  37 existing local packages + `rupirate-socialite` 0.2.2 (crates.io
  only, frozen) + **31 new packages** built in Phase B. 68 local crates
  + facade = 69 workspace members. No package is pending; `mcp` was
  wired in this integration pass (dep, `mcp` feature, `rupirate::mcp`
  module, registry row flipped Pending → Wired, CLI test updated).
- `cargo rupirate` dependency manager built behind the facade `cli`
  feature (Phase C, below).
- `graphql` and `admin` (Wave 5, PASS #33/#34 in
  `NEW-PACKAGES-LIST.md`) were **not built** — explicit user go only.
  Necessity counts stand: PASS 33, FAIL 15, BORDERLINE 18; Paddle is a
  driver inside `rupirate-cashier`, not a separate package.
- Naming audit clean: every local dir is `rupirate-<name>` (facade
  `rupirate`), dir name = Cargo package name for all 69, every facade
  feature/module is the package name with `-` → `_`, registry version =
  Cargo.toml version for every local crate, workspace members = dirs =
  registry local rows. Legacy hyphenated forwarding features
  (`cashier-paddle`, `settings-redis`, `tenancy-redis`) remain for
  compatibility with underscore aliases added.
- Docs URL audit: 36 wrong links fixed in 27 files (32
  `blob/main/rupirate-<name>/...` missing the `rupirate/` segment —
  including the known sluggable/csp cases and older activitylog,
  backup, crawler, db-dumper, feed, holidays, honeypot, medialibrary,
  opening-hours, period, settings, tenancy links — plus 4 relative
  `LICENSE` links in ffmpeg/push-notifications). Before: 113 correct
  absolute links, 33 wrong-pattern (one was the registry.rs format
  template, which is correct), 4 relative. After: 149 correct, 0
  wrong-pattern, 0 relative DOCUMENTATION/LICENSE links, 0 tripled
  segments, 0 links pointing at the wrong crate. Many crates state
  plain "MIT" with no LICENSE link; that is the accepted sibling style,
  not a broken link, and was left alone.
- Root README (`~/workspace/README.md`, outside this git repo — it
  rides the GitHub snapshot push) updated: 69 packages, prepared
  versions, CLI section, all 139 relative links verified to exist.

## Phase A — existing 37 packages + facade

Verdicts from the per-package reports in this directory (sweeps,
concept-class splits, hostile passes). Prepared bumps are in the bump
table below; 36 of 37 local existing crates have a prepared bump,
`rupirate-og-image` is unchanged at its live 0.2.1 (no Phase A change,
no publish needed), socialite unchanged at 0.2.2.

- **Concept-class splits / DX:** permission (Roles and friends),
  cashier (concept classes + Paddle provider behind one billing API,
  breaking 0.5.0), passport (hardening + lockout, 0.4.0), tenancy
  (concept classes, deprecated flat aliases kept, 0.6.0),
  activitylog/medialibrary (concept classes, flat methods deprecated),
  analytics/mailcoach-mailer/mailcoach-sdk/scramble/site-search
  (batch E), image/spatie-image (batch D), dompdf/excel/pdf/pdf-to-text/
  simple-excel/spreadsheet-ods (batch C), crawler/db-dumper/holidays/
  opening-hours/period (batch F1), response-cache/robots-txt/
  ssl-certificate/suspicious-login (batch F2, finisher-verified),
  backup/feed/honeypot/settings (finisher passes, 0.2.2 patches).
- **Report gaps (honest):** browsershot, image-optimizer, permission,
  sanctum and sitemap have dated 2026-12-15 CHANGELOG entries and real
  code changes in tree, but their completion reports were not updated
  for Phase A (they still describe earlier loops). Their Phase A
  verdict therefore rests on the changelog + the integration test
  batches below, not on a finisher report.
- **Vulnerability fixes (by upgrade, no advisory ignores):** calamine
  0.38 → 0.40 (RUSTSEC-2026-0628, excel + simple-excel), printpdf
  0.8 → 0.13 moving lopdf 0.35 → 0.47 (RUSTSEC-2026-0187, dompdf),
  dev-dependency zip 2 → 9 (six advisories, excel), rsa → 0.10
  (RUSTSEC-2023-0071, passport). Per `deny.toml`: `cargo audit` green
  (0 vulnerabilities, 15 allowed warnings); `cargo deny check` still
  fails on unmaintained chrono/chrono-tz (RUSTSEC-2026-0543/0555) —
  no fixed upgrade exists, migration of the 7 direct chrono consumers
  is the deferred decision (Needs from user). The deny failure is the
  signal and was deliberately not silenced.
- **Live proofs (2026-12-15 record, `~/workspace/.liveproof/`):**
  cashier webhook dedup on live Redis PASS; permission shared cache on
  live Redis PASS; tenancy Postgres + Redis PASS after the TenantStore
  placeholder fix; passport atomic claims on PostgreSQL 16.16 PASS
  (13 tests; full suite still SQLite, MySQL untested).
  **Permission on live Postgres FAILED** in that record: migration
  `2026_12_05_000001_add_model_uuid` errors (`column "model_id" is in
  a primary key`). The migration file was modified later that day, but
  no later live-Postgres pass is recorded in tree, so this is
  **unresolved/unverified** — do not claim permission Postgres-clean.
  Passport OIDC conformance was not run and is not claimed (no
  Java/Docker/MongoDB on this VM); mTLS and SAML2 remain blocked.

## Phase B — 31 new packages (all 0.1.0, not published)

Test counts are the builders' reported counts; integration workspace
re-runs are in Verification. Impersonate and phone have **no completion
report** in tree — their counts below come only from the integration
re-run.

| Package | Reported tests | Notes |
|---|---|---|
| captcha | 15 (8 package + 7 redteam) | reCAPTCHA/Turnstile/hCaptcha |
| codes | 21 | QR + 1D barcodes, signed image URLs |
| comments | 18 | threaded, moderation, reactions |
| csp | 26 (11 + 15) | nonces, report-only, violation reporting |
| ffmpeg | 22 | real FFmpeg/FFprobe binaries |
| fortify | 24 | headless auth, TOTP 2FA |
| geoip | 14 (8 + 6) | MaxMind/IP-API/IPinfo/ipapi.co drivers |
| health | 31 | checks, history, alerting |
| horizon | 19 | queue metrics/dashboard, honest subset |
| impersonate | no report; 11 in integration re-run | verified in integration batch only |
| localization | 16 | catalogs, pluralization, negotiation |
| mailbox | 19 (8 + 11) | inbound webhooks, 5 providers |
| markdown | 33 (6 + 16 + 11) | safe HTML, anchors, .md view engine |
| mcp | 25 (11 + 14) | stdio + Streamable HTTP, fail-closed auth |
| model-states | 21 (2 + 11 + 8) | CAS transitions, guards, hooks |
| money | 18 (12 + 6) | minor units, checked arithmetic |
| nestedset | 23 (4 + 10 + 9) | dense renumbering, repair |
| newsletter | 19 (10 + 9) | Mailchimp/MailerLite/Brevo/Mailcoach |
| passkeys | 19 (7 + 12) | WebAuthn, narrow verifier (see Needs) |
| phone | no report; 26 in integration re-run | verified in integration batch only |
| pulse | 27 | slow routes/queries/jobs dashboard |
| push-notifications | 21 | FCM/APNs/Web Push drivers |
| query-builder | 33 | allow-listed filter/sort/include/fields |
| sluggable | 26 (12 + 14) | unique slugs on save |
| smtp | 36 | STARTTLS/implicit TLS, AUTH mechanisms |
| socialite-providers | 29 (all-features) | Discord/GitLab/LinkedIn/Spotify/Twitch/Bitbucket/Facebook |
| sortable | 31 (2 + 17 + 12) | order column, moves, reorder |
| tags | 15 (4 + 6 + 5) | typed ordered tags |
| translatable | 22 (4 + 8 + 10) | per-locale JSON attributes |
| webhook-client | 18 (4 + 14) | signature verify, replay, dedup |
| webhook-server | 14 (4 + 10) | signed sends, retries, SSRF policy |

Model-states/nestedset verification (their finisher handoff was lost):
both reports present and detailed; both crates are workspace members,
facade-wired (`model_states`, `nestedset`), and their suites were
re-run in the workspace in this pass — model-states 21 passed,
nestedset 23 passed, matching their reports exactly. Verdict: both
stand as reported (SQLite-only proofs, own audit, never in a real app).

## Phase C — facade + `cargo rupirate` CLI

- Facade 0.4.0 prepared: 69 modules (this pass added mcp to Phase C's
  68), `default = []`, no `all` feature, docs.rs all-features metadata,
  registry (`src/registry.rs`, 69 rows) as single source of truth with
  a drift test over Cargo.toml, lib.rs and DOCUMENTATION.md.
- CLI: `cargo install rupirate --features cli` installs
  `cargo-rupirate`; commands list/add/remove/update/outdated/info/
  search/doctor/init (aliases install/uninstall), `--dry-run`,
  `--offline`, `--json`, `--manifest-path`, exit codes 0/1/2.
  Manifest edits via toml_edit preserve comments/formatting, atomic
  write, malformed TOML refused untouched.
- Caveats from the CLI report stand: live crates.io lookup not proven
  on this VM (egress blocked; parse + fallback tested with a fake
  lookup), facade publish dry-run cannot pass until the new crates are
  on crates.io, CLI never run against a real user project.

## Verification (this integration pass)

All runs in the shared workspace, `-j 2`, offline, `CARGO_PROFILE_DEV_DEBUG=0`,
after deleting only regenerable artifacts (target incremental/package,
stale isolated target dirs in `.tmpdir`; ~8 GiB real disk freed,
53 → 61 GiB available; 59 GiB after the verification builds).

- **Owed suites:** model-states 21, nestedset 23, markdown 33,
  translatable 22, tags 15 — all passed. Markdown initially failed 1
  redteam test: the assertion helper flagged `onclick` inside a
  correctly `&quot;`-escaped title attribute (inert, not a handler).
  Helper fixed to strip quoted attribute values before the handler
  scan (scheme check kept on the raw tag); suite then green. This was
  the exact rerun the markdown report said was owed.
- **Owed clippy:** `cargo clippy --all-targets -D warnings` for
  markdown, translatable, tags — initially 3 + 5 + 0 findings, all
  trivial (double `must_use`, redundant closure, needless lifetimes,
  manual assign, unneeded `Ok(?)`); fixed, rerun clean, suites
  re-run green after the fixes. `cargo fmt --check` clean for
  markdown, translatable, tags, model-states, nestedset, mcp, facade.
- **All 31 new packages re-run in the workspace** (most had only
  isolated-copy verification): captcha 15, codes 21, comments 18,
  csp 26, ffmpeg 22, fortify 24, geoip 14, health 31, horizon 19,
  impersonate 11, localization 16, mailbox 19, markdown 33, mcp 25,
  model-states 21, money 18, nestedset 23, newsletter 19, passkeys 19,
  phone 26, pulse 27, push-notifications 21, query-builder 33,
  sluggable 26, smtp 36, socialite-providers 29 (all-features),
  sortable 31, tags 15, translatable 22, webhook-client 18,
  webhook-server 14. **0 failures; every count matches its report**
  where a report exists.
- **Existing report-gap crates re-run:** browsershot 52,
  image-optimizer 36, og-image 43, sitemap 67, sanctum 61,
  permission 98 — all passed. (Permission's live-Postgres migration
  failure above is not covered by this SQLite suite.)
- **Facade:** `cargo check -p rupirate --features cli,mcp` clean;
  `cargo test -p rupirate --features cli` 28 passed (3 unit, 20 CLI
  integration incl. the updated mcp-installable test, 5 registry
  drift); `cargo check -p rupirate` (no features) clean;
  **`cargo check -p rupirate --all-features` clean** — all 69 package
  features plus cli and forwarding features compile together (the
  docs.rs shape the CLI report could not run); clippy
  `--all-targets --features cli,mcp -D warnings` clean.
- **Not run in this pass (not claimed):** full workspace test suite
  for the other 31 existing crates (their Phase A reports stand),
  publish dry-runs, cargo audit/deny re-runs, any live-provider proof.


## Version / bump inventory

Live versions are from the pre-program root README table (facade
0.3.1 era, in tree) — not re-checked against crates.io in this pass,
because direct egress is blocked and no publish was authorized.
Prepared versions are read from each Cargo.toml. Breaking is per the
top CHANGELOG entry; note every 0.x minor bump is semver-breaking for
caret requirements regardless.

| Crate | Live (crates.io, per pre-program root README) | Prepared | Breaking? |
|---|---|---|---|
| rupirate-activitylog | 0.2.1 | 0.3.0 | yes (changelog) |
| rupirate-analytics | 0.2.1 | 0.3.0 | yes (changelog) |
| rupirate-backup | 0.2.1 | 0.2.2 | no (additive/patch per changelog) |
| rupirate-browsershot | 0.1.5 | 0.1.6 | no (additive/patch per changelog) |
| rupirate-captcha | — (new) | 0.1.0 | new crate |
| rupirate-cashier | 0.4.1 | 0.5.0 | yes (changelog) |
| rupirate-codes | — (new) | 0.1.0 | new crate |
| rupirate-comments | — (new) | 0.1.0 | new crate |
| rupirate-crawler | 0.1.5 | 0.2.0 | yes (changelog) |
| rupirate-csp | — (new) | 0.1.0 | new crate |
| rupirate-db-dumper | 0.1.5 | 0.2.0 | yes (changelog) |
| rupirate-dompdf | 0.2.1 | 0.2.2 | no (additive/patch per changelog) |
| rupirate-excel | 0.2.1 | 0.3.0 | yes (changelog) |
| rupirate-feed | 0.2.1 | 0.2.2 | no (additive/patch per changelog) |
| rupirate-ffmpeg | — (new) | 0.1.0 | new crate |
| rupirate-fortify | — (new) | 0.1.0 | new crate |
| rupirate-geoip | — (new) | 0.1.0 | new crate |
| rupirate-health | — (new) | 0.1.0 | new crate |
| rupirate-holidays | 0.1.5 | 0.2.0 | yes (changelog) |
| rupirate-honeypot | 0.2.1 | 0.2.2 | no (additive/patch per changelog) |
| rupirate-horizon | — (new) | 0.1.0 | new crate |
| rupirate-image | 0.2.1 | 0.3.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-image-optimizer | 0.1.5 | 0.1.6 | no (additive/patch per changelog) |
| rupirate-impersonate | — (new) | 0.1.0 | new crate |
| rupirate-localization | — (new) | 0.1.0 | new crate |
| rupirate-mailbox | — (new) | 0.1.0 | new crate |
| rupirate-mailcoach-mailer | 0.2.1 | 0.3.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-mailcoach-sdk | 0.2.1 | 0.3.0 | yes (changelog) |
| rupirate-markdown | — (new) | 0.1.0 | new crate |
| rupirate-mcp | — (new) | 0.1.0 | new crate |
| rupirate-medialibrary | 0.3.1 | 0.4.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-model-states | — (new) | 0.1.0 | new crate |
| rupirate-money | — (new) | 0.1.0 | new crate |
| rupirate-nestedset | — (new) | 0.1.0 | new crate |
| rupirate-newsletter | — (new) | 0.1.0 | new crate |
| rupirate-og-image | 0.2.1 | 0.2.1 | no bump (unchanged) |
| rupirate-opening-hours | 0.1.5 | 0.2.0 | yes (changelog) |
| rupirate-passkeys | — (new) | 0.1.0 | new crate |
| rupirate-passport | 0.3.1 | 0.4.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-pdf | 0.2.1 | 0.2.2 | no (additive/patch per changelog) |
| rupirate-pdf-to-text | 0.1.5 | 0.1.6 | no (additive/patch per changelog) |
| rupirate-period | 0.1.5 | 0.2.0 | yes (changelog) |
| rupirate-permission | 0.4.1 | 0.5.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-phone | — (new) | 0.1.0 | new crate |
| rupirate-pulse | — (new) | 0.1.0 | new crate |
| rupirate-push-notifications | — (new) | 0.1.0 | new crate |
| rupirate-query-builder | — (new) | 0.1.0 | new crate |
| rupirate-response-cache | 0.2.1 | 0.3.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-robots-txt | 0.1.5 | 0.2.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-sanctum | 0.4.1 | 0.5.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-scramble | 0.2.1 | 0.3.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-settings | 0.2.1 | 0.2.2 | no (additive/patch per changelog) |
| rupirate-simple-excel | 0.1.5 | 0.2.0 | yes (changelog) |
| rupirate-site-search | 0.2.1 | 0.3.0 | yes (changelog) |
| rupirate-sitemap | 0.2.1 | 0.2.2 | no (additive/patch per changelog) |
| rupirate-sluggable | — (new) | 0.1.0 | new crate |
| rupirate-smtp | — (new) | 0.1.0 | new crate |
| rupirate-socialite | 0.2.2 | 0.2.2 | no bump (unchanged) |
| rupirate-socialite-providers | — (new) | 0.1.0 | new crate |
| rupirate-sortable | — (new) | 0.1.0 | new crate |
| rupirate-spatie-image | 0.1.5 | 0.2.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-spreadsheet-ods | 0.1.6 | 0.2.0 | yes (changelog) |
| rupirate-ssl-certificate | 0.1.5 | 0.2.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-suspicious-login | 0.2.1 | 0.3.0 | no (additive/patch per changelog); 0.x minor bump |
| rupirate-tags | — (new) | 0.1.0 | new crate |
| rupirate-tenancy | 0.5.1 | 0.6.0 | yes (changelog) |
| rupirate-translatable | — (new) | 0.1.0 | new crate |
| rupirate-webhook-client | — (new) | 0.1.0 | new crate |
| rupirate-webhook-server | — (new) | 0.1.0 | new crate |
| rupirate (facade) | 0.3.1 | 0.4.0 | no (additive: 31 modules + cli) |

Publish count: **68 publishes** — 36 bumped existing + 31 new + facade.
No publish for og-image (unchanged 0.2.1) or socialite (0.2.2 frozen).

Publish-order dependencies (sibling path deps with version reqs):
`rupirate-db-dumper` 0.2.0 before `rupirate-backup` 0.2.2 (req 0.2);
`rupirate-crawler` 0.2.0 before `rupirate-site-search` 0.3.0 (req 0.2);
`rupirate-holidays` 0.2.0 before `rupirate-opening-hours` 0.2.0
(optional dep, req 0.2); `rupirate-browsershot` 0.1.6 line already
satisfies `rupirate-pdf` (req 0.1, live 0.1.5 also satisfies it, but
publish browsershot first anyway so pdf's docs match). Facade last:
every wired package must exist on crates.io at the pinned line before
`rupirate` 0.4.0 can publish or dry-run.

## Ship plan (needs user go; nothing here was executed)

1. **Pre-ship checks:** re-verify live versions on crates.io via the
   connector helper (the table above is from in-tree records);
   `cargo publish --dry-run` per crate in publish order (facade
   dry-run only becomes meaningful after its deps publish); decide the
   permission-Postgres migration question and the chrono question
   below, or ship with those caveats stated.
2. **Publish sequentially with spacing**, one crate at a time, verify
   each with the crates.io connector `check.py` before the next
   (new-crate rate limits make 31 first-time publishes the long pole;
   expect this to span more than one sitting). Order: sibling
   dependencies first (db-dumper, crawler, holidays, browsershot),
   then the remaining bumped existing crates, then the 31 new crates,
   then facade 0.4.0 last. Never publish a crate whose docs install
   snippet still names the old version — grep each README/DOCUMENTATION
   for version mentions in the same pass.
3. **GitHub push after publishing** (snapshot workflow, batches of
   roughly 1.2 MiB): root README + `rupirate/` tree, excluding
   Cargo.lock, target/, binary fixtures the snapshot cannot carry
   (known: excel/simple-excel spreadsheet fixtures, dompdf logo.png —
   11 files from the last push, still missing on GitHub), and all
   scratch/QA logs. Verify remote head against the sync record before
   and after each batch; never advance the sync record on an uncertain
   write.
4. **GitHub cleanup decision pending:** 17 removed packages' old copies
   are still on GitHub (snapshot pushes cannot delete). Deleting them
   needs a different method and the user's call. Same for the binary
   fixtures above.
5. After facade 0.4.0 is live: `cargo install rupirate --features cli`
   smoke test on a networked machine, including one live
   `cargo rupirate outdated` (first real crates.io lookup proof).

## Needs from user

- **Ship go/no-go** for the 68 publishes + GitHub push above, and the
  GitHub cleanup decision (17 removed packages, binary fixtures).
- **Wave 5 go/no-go:** graphql and admin (both L-sized; admin has
  existing competitors `halogen` / `laravel-rust-admin`).
- **Live credentials for live proofs** (none were available; all
  provider behavior is fake/fixture-proven only): Stripe and Paddle
  (cashier), GA4 service account (analytics), Mailcoach (mailer, sdk,
  newsletter driver), captcha provider keys (reCAPTCHA/Turnstile/
  hCaptcha), geoip provider accounts or a MaxMind license key, push
  (FCM service account, APNs key, Web Push), newsletter providers
  (Mailchimp/MailerLite/Brevo keys on throwaway lists), mailbox
  providers (Mailgun/Postmark/SendGrid/SES/Resend inbound setups).
- **Chrono migration decision:** migrate the 7 direct chrono consumers
  off unmaintained chrono/chrono-tz (deny stays red until then), or
  accept and silence deliberately. Passport's own call was: stay on
  Unix seconds, do not adopt chrono.
- **Money ISO table:** grow the currency table to full ISO 4217 before
  0.1.0, or ship the current subset.
- **Passkeys verifier choice:** confirm the narrow in-crate verifier
  (attestation `none`, ES256/Ed25519, ring) over SUSE-audited
  webauthn-rs (OpenSSL + ~100 crates), plus a real-device smoke test.
- **Permission Postgres:** fix/verify the `add_model_uuid` migration on
  live Postgres before claiming Postgres support.
- Design-default confirmations recorded in individual reports
  (fortify password minimum 12 and duplicate-registration refusal,
  geoip plain-HTTP free tier, health public statuses endpoint, horizon
  and pulse token-header dashboards, mcp fail-closed defaults, CLI
  binary naming and underscore features, legacy hyphenated forwarding
  feature deprecation timing).

## Caveats

- Every audit in this program is Panda's own, not independent. No
  package has run in a real application. Database proofs are
  SQLite-only except the live proofs named above; Redis is proven live
  only where named (cashier dedup, permission cache, tenancy).
- Test counts in Phase B are builders' reported counts except where
  the Verification section says a suite was re-run in this pass.
- Live crates.io versions in the bump table are in-tree records, not a
  fresh crates.io check.
- `Cargo.lock` was committed locally because it resolves the current
  69-member workspace and makes audit/deny/CLI builds reproducible;
  per the standing snapshot rule it is still excluded from any GitHub
  push.

## Commits

Local commits only, no push, no remote operations:

- `3a43430` Phase A: harden existing 37 packages (492 files)
- `4e630e2` Phase B: add 31 new packages at 0.1.0 (639 files)
- `792dd18` Phase C: facade 0.4.0 wiring all 69 packages + CLI,
  including the updated `Cargo.lock` (22 files)
- This report, `.gitignore` hardening (logs, mutants output, lock
  files, `.tmpdir-*/`, `.env*`, `*.sqlite*`) and the remaining
  program reports/design docs land in the integration commit that
  contains this file (its own SHA cannot be listed inside itself).

Left uncommitted deliberately: `qa-phase2-run.sh`,
`qa-phase2-run2.sh`, `qa-phase45-mutants-chain.sh` (QA scratch
scripts; their logs are gitignored). Root README
(`~/workspace/README.md`) is outside this git repo and rides the
GitHub snapshot push. No `.env`, keys, certificates (one public leaf
certificate test fixture in ssl-certificate, not a key), sqlite
files, target/ or `.liveproof` material was committed; private-key
strings in tree are test fixtures and doc placeholders.

