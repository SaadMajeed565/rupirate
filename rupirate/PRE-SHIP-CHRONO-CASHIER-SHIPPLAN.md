# Pre-ship hardening: chrono ignores, cashier sandbox readiness, staged ship plan

Date: 2026-12-17. Checklist items 6, 7, 8. Nothing was published
to crates.io and nothing was pushed to GitHub. All changes are
left uncommitted in the working tree.

Changed files:

- `deny.toml` (item 6: two narrow advisory ignores + corrected
  stale comments)
- `rupirate-cashier/tests/sandbox.rs` (item 7: new ignored-by-default
  live sandbox harness; `tests/` is not in the crate's publish
  `include` list, so this does not ship)
- `rupirate-cashier/SANDBOX-TESTING.md` (item 7: exact env vars,
  where to get sandbox keys, capture flow, commands, cleanup; not
  in the publish `include` list, so this does not ship either)
- This report.

No cashier version change, no cashier core-logic change, no chrono
migration.

## Item 6: chrono / chrono-tz deny ignores

### Verified consumers (from manifests, not the program report)

`grep -rn --include=Cargo.toml chrono rupirate*/Cargo.toml` plus
`cargo tree -i chrono` / `cargo tree -i chrono-tz` on 2026-12-17:

| Crate | Direct dep | Prepared version |
|---|---|---|
| rupirate-analytics | `chrono = "0.4"` | 0.3.0 |
| rupirate-backup | `chrono = "0.4"` | 0.2.2 |
| rupirate-feed | `chrono = "0.4"` | 0.2.2 |
| rupirate-holidays | `chrono = { version = "0.4", features = ["serde"] }` | 0.2.0 |
| rupirate-opening-hours | `chrono = "0.4"`, `chrono-tz = "0.10"` | 0.2.0 |
| rupirate-period | `chrono = "0.4"` | 0.2.0 |

That is **6 direct chrono-consuming packages**, one of which
(opening-hours) is also the only direct chrono-tz consumer:
7 direct dependency edges, 6 packages. The program report's
"7 direct chrono consumers" overcounts packages by one. A 7th
workspace crate, rupirate-pdf-to-text 0.1.6, reaches chrono only
transitively via lopdf 0.42 (`cargo tree -i chrono` shows it);
it has no chrono entry in its manifest and needs no migration of
its own. Locked versions: chrono 0.4.45, chrono-tz 0.10.4.

Migration is breaking, which is why it is not a pre-ship patch:
rupirate-period's core type is an interval over
`chrono::DateTime<Utc>`, rupirate-holidays exposes `NaiveDate`,
and rupirate-opening-hours exposes `NaiveDate` / `NaiveTime` /
`chrono_tz::Tz` in its public API. analytics, backup, and feed
use chrono internally. A coordinated post-ship release (new
minor/major lines for at least period, holidays, opening-hours,
plus the facade pins) is the honest shape.

### What changed in deny.toml

Exactly two ignores were added under `[advisories]`, each with a
written reason and the same review date:

```toml
ignore = [
    { id = "RUSTSEC-2026-0543", reason = "chrono 0.4.45 unmaintained, no fixed upgrade; direct dep of analytics/backup/feed/holidays/opening-hours/period; migration is breaking (public chrono types) and deferred post-ship; review by 2027-03-17" },
    { id = "RUSTSEC-2026-0555", reason = "chrono-tz 0.10.4 unmaintained, no fixed upgrade; direct dep of opening-hours only; migrates with chrono; review by 2027-03-17" },
]
```

Review date **2027-03-17**, three months out. Justification: it
lands after the ship and a first patch cycle, so the migration
can be scheduled as its own breaking release with real user
signal, and it is soon enough that the ignores cannot quietly
become permanent. On or before that date the migration must be
scheduled or the ignores re-approved with a new date.

The header comments were corrected where they had gone stale:
the old "do not silence chrono / deny stays red" stance is marked
superseded for exactly these two advisories, the consumer count
is corrected to 6 packages + 1 chrono-tz edge, and the old
"`cargo audit` is green" claim is corrected (see below).

### Proof: cargo deny / cargo audit (2026-12-17)

Environment for every cargo command:
`export PATH="$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH"`,
`export TMPDIR=/home/hatch/workspace/.tmpdir`.
cargo-deny 0.22.2 and cargo-audit 0.23.0 were already installed;
no install was needed.

Before the ignores, `cargo deny check advisories` exited 1 with
three errors: RUSTSEC-2026-0543 (chrono unmaintained),
RUSTSEC-2026-0555 (chrono-tz unmaintained), and
**RUSTSEC-2025-0132 (maxminddb vulnerability, below)**.

After the ignores, full `cargo deny check` exited 1 with:

```text
advisories FAILED, bans ok, licenses ok, sources ok
```

- The two chrono/chrono-tz errors are gone. No other advisory
  was ignored.
- Exactly one error remains:
  `error[vulnerability]: Reader::open_mmap unsoundly marks unsafe
  memmap operation as safe` — RUSTSEC-2025-0132, maxminddb
  0.24.0, pulled in only by rupirate-geoip (`maxminddb = "^0.24"`;
  fixed in maxminddb >= 0.27). This is a real vulnerability
  advisory that appeared after the program report's audit, it is
  deliberately **not** ignored, and it keeps advisories red on
  its own until geoip's dependency is upgraded. That upgrade is
  outside items 6-8; the ship plan below gates geoip's publish
  on it.
- 51 warnings, none of them errors: 47 duplicate-version
  warnings (bans is warn-by-design) and 4 yanked-crate warnings
  (`owned_ttf_parser`, `serde`, `serde_core`, `serde_derive`).

`cargo audit` exited 1: **1 vulnerability found** (the same
RUSTSEC-2025-0132 / maxminddb 0.24.0) and **15 allowed warnings**,
including chrono RUSTSEC-2026-0543 and chrono-tz RUSTSEC-2026-0555
as unmaintained warnings (cargo audit does not read deny.toml;
its warnings are allowed by default). It scanned 794 crate
dependencies. Caveat: the yanked-check part of that run failed
with registry timeouts (724 "couldn't check if the package is
yanked" errors; direct crates.io egress from this VM is
unreliable), so the vulnerability/warning verdict above is from
the advisory database, and the yanked state is unverified by
audit. `cargo deny check` did report the 4 yanked crates above.

Verdict: chrono is handled exactly as scoped (two narrow,
dated ignores; no migration). Deny/audit are **not green**, for
one named reason outside this item: maxminddb in geoip.

## Item 7: cashier Stripe + Paddle sandbox readiness

### Harness

`rupirate-cashier/tests/sandbox.rs`: six `#[ignore]`d integration
tests, env-driven, no keys needed to compile or to run the
default suite. A missing required variable fails loudly naming
the variable (no silent skip, so green always means the provider
answered), live keys are refused by prefix (`sk_test_`/`rk_test_`
and `pdl_sdbx_apikey_` only), and Paddle is forced to the sandbox
API. Full operator documentation is in
`rupirate-cashier/SANDBOX-TESTING.md`.

| Test | Covers |
|---|---|
| `stripe_sandbox_customer_checkout_subscription_cancel` | Customer create/read, subscription Checkout session (one-time too if optional price set), trial subscription create, immediate cancel, invoice list |
| `stripe_sandbox_portal` | Billing-portal session (needs test-mode portal configured in dashboard) |
| `stripe_sandbox_webhook_captured_event` | Real captured Stripe event: verify, parse, dispatch once via `POST /stripe/webhook`, dedup on retry, tampered copy rejected |
| `paddle_sandbox_customer_checkout_transaction` | Customer create/read, checkout transaction, invoice/transaction list, `subscriptions().create` refusal on Paddle |
| `paddle_sandbox_subscription_pause_resume_cancel` | Pause, resume, cancel-at-period-end, resume, cancel-now on an existing throwaway sandbox subscription |
| `paddle_sandbox_webhook_captured_event` | Real captured Paddle event: verify, parse, dispatch once via `POST /paddle/webhook`, dedup on retry, tampered copy rejected |

Honest limits, stated in the harness and docs:

- **No refund coverage, because there is no refund API.** grep
  over `rupirate-cashier/src` confirms no refund method exists
  on either provider in 0.5.0. The docs give the dashboard
  refund + webhook-capture path instead (`charge.refunded` /
  `adjustment.created` arrive as `Unknown` and verify through
  the captured-event tests). Adding a refund API is a feature
  decision, not harness work.
- Paddle subscription creation cannot be exercised through the
  API (merchant-of-record: subscriptions start at Checkout), so
  the lifecycle test takes an existing sandbox subscription id
  created by paying a sandbox checkout with a test card.
- Webhook proof uses a captured real delivery (raw body +
  signature header saved to files), because this crate has no
  running server for the provider to post to. Capture flow for
  both providers (capture inbox + dashboard endpoint/destination,
  or Paddle's simulator) is documented step by step, including
  the warning that the Stripe CLI `stripe listen` secret differs
  from a dashboard endpoint secret and must not be mixed.
  Captured files are stale against the live timestamp tolerance,
  so `CASHIER_SANDBOX_WEBHOOK_TOLERANCE_SECS` widens it for the
  capture; that proves signature + parsing against a real event,
  while freshness stays unit-tested and enforced live.
- Nothing was run against a real sandbox in this pass: no keys
  exist on this VM, and no result is claimed. Compile/default-
  suite proof is below.

### Exact user ask (sandbox keys and ids)

From throwaway sandbox accounts only; export in the shell for
the run, never commit:

Stripe (dashboard in sandbox/test mode):

1. `STRIPE_SECRET` — test secret key `sk_test_...`
   (Developers, API keys).
2. `CASHIER_SANDBOX_STRIPE_PRICE_ID` — recurring test price
   `price_...` (Product catalog; create a product + recurring
   price). Optional: `CASHIER_SANDBOX_STRIPE_PAYMENT_PRICE_ID`,
   a one-time price.
3. `STRIPE_WEBHOOK_SECRET` — `whsec_...` of a test-mode webhook
   endpoint pointed at a capture inbox, plus the captured raw
   body and `Stripe-Signature` header saved to the files named
   by `CASHIER_SANDBOX_STRIPE_WEBHOOK_PAYLOAD_FILE` /
   `CASHIER_SANDBOX_STRIPE_WEBHOOK_SIGNATURE_FILE`.
4. Test-mode customer portal saved/activated (Settings, Billing,
   Customer portal) for the portal test.

Paddle (separate sandbox account, `sandbox-vendors.paddle.com`):

1. `PADDLE_API_KEY` — sandbox API key `pdl_sdbx_apikey_...`
   (Developer tools, Authentication, API keys; write access to
   customers, transactions, subscriptions).
2. `CASHIER_SANDBOX_PADDLE_PRICE_ID` — recurring sandbox price
   `pri_...` (Catalog). A default payment link in checkout
   settings if checkout URLs are wanted.
3. `PADDLE_WEBHOOK_SECRET` — `pdl_ntfset_...` of a notification
   destination pointed at a capture inbox, plus the captured raw
   body and `Paddle-Signature` header in
   `CASHIER_SANDBOX_PADDLE_WEBHOOK_PAYLOAD_FILE` /
   `CASHIER_SANDBOX_PADDLE_WEBHOOK_SIGNATURE_FILE`.
4. `CASHIER_SANDBOX_PADDLE_SUBSCRIPTION_ID` — an active
   throwaway sandbox subscription `sub_...`, created by paying a
   sandbox checkout with test card `4242 4242 4242 4242`; the
   lifecycle test cancels it.

Run commands, expected outcomes, and cleanup are in
`rupirate-cashier/SANDBOX-TESTING.md`. Short form, one test at a
time from `~/workspace/rupirate`:

```bash
cargo test -p rupirate-cashier --test sandbox \
  stripe_sandbox_customer_checkout_subscription_cancel \
  -- --ignored --nocapture --test-threads=1
cargo test -p rupirate-cashier --features paddle --test sandbox \
  paddle_sandbox_customer_checkout_transaction \
  -- --ignored --nocapture --test-threads=1
```

### Compile / default-suite proof

- `cargo test -p rupirate-cashier --features paddle --test sandbox`
  (2026-12-17, no keys in environment): compiled clean, then
  `running 6 tests`, all six listed as `ignored` with their
  credential requirements, `test result: ok. 0 passed; 0 failed;
  6 ignored`. The default suite therefore needs no keys and makes
  no sandbox calls.
- Stripe-only / Paddle-only checks and clippy on the harness
  were attempted but not completed in this pass: the workspace
  build/package locks were saturated by sibling pre-ship jobs
  (the both-features compile above itself waited on the build
  lock). The feature-gated code was reviewed by hand for
  cfg-only imports; re-run
  `cargo clippy -p rupirate-cashier --features paddle --all-targets`
  and the two single-feature checks in Stage 0.
- The existing fake-based cashier suites were not re-run in this
  pass: no core logic, version, or shipped file changed (the two
  new files are outside the publish `include` list), and the
  workspace build lock was saturated by sibling pre-ship work.
  They remain part of the Stage 0 / full-workspace test gate.

## Item 8: staged ship plan

68 publishes total: 36 bumped existing crates, 31 new crates at
0.1.0, facade `rupirate` 0.4.0 last. No publish for
rupirate-og-image (unchanged 0.2.1) or rupirate-socialite
(0.2.2, frozen, crates.io only). This replaces the program
report's single sequential list with stages that respect
crates.io throttling and give stop points between groups.

### Rate limits (verified)

From the crates.io rate-limits documentation
(https://crates.io/docs/rate-limits, fetched 2026-12-17; page
crawled 2026-12-16): leaky-bucket limits per user account —
**brand-new crates: burst of 5, then 1 every 10 minutes; new
versions of existing crates: burst of 30, then 1 per minute.**
The rate-limit error names the time the next publish is allowed;
exceptions are granted only in exceptional circumstances.

Arithmetic for this ship:

- Existing versions: 36 bumps + facade = 37 publishes against a
  burst of 30 then 1/minute. Throttling adds at most about
  7 minutes if published back to back, and nothing if the
  per-crate verify pace averages over a minute, which it will.
- New names: 31 against a burst of 5 then 1 per 10 minutes.
  The remaining 26 each need a token earned at 1 per 10 minutes,
  so the span from the first new-crate publish to the last is
  **at least 260 minutes (4 hours 20 minutes)** no matter how
  the groups are split across sittings. Splitting changes when
  you work, not the floor.

### Sibling order constraints (verified from manifests)

Only four non-facade sibling edges exist in the tree
(`grep rupirate-.*path` over all manifests, 2026-12-17):

- `rupirate-db-dumper` 0.2.0 before `rupirate-backup` 0.2.2
  (backup requires db-dumper 0.2; the live 0.1.5 does not satisfy)
- `rupirate-crawler` 0.2.0 before `rupirate-site-search` 0.3.0
  (requires crawler 0.2)
- `rupirate-holidays` 0.2.0 before `rupirate-opening-hours`
  0.2.0 (optional + dev dep, requires holidays 0.2)
- `rupirate-browsershot` 0.1.6 before `rupirate-pdf` 0.2.2
  (requires browsershot 0.1, already satisfied by live 0.1.5,
  but publish browsershot first so pdf's docs match)
- Facade `rupirate` 0.4.0 after every wired package exists on
  crates.io at its pinned line (68 optional deps + socialite
  0.2.2). Its publish dry-run is only meaningful after that.

No new crate depends on another new crate, so new-crate groups
can be reordered or a single crate deferred to the end of the
new stages without breaking anything except the facade.

### Stages

All versions below are the prepared versions from the program
report's bump inventory; Stage 0 re-verifies them against live
crates.io before anything publishes. Publish one crate at a
time through the crates.io connector helper
(`publish.py <crate> <version>`), verify with `check.py`
(`default_version` and `num_versions`) before the next, per the
standing workflow. Time figures are **estimates**, labelled as
such; the throttle floors are arithmetic, not estimates.

| Stage | Crates (in publish order) | Count | Gate / notes | Time (estimate) |
|---|---|---|---|---|
| 0. Preflight, no publishes | — | 0 | Checklist below; all gates green or explicitly waived by the user | 1-2 h |
| E1. Existing, sibling pairs | db-dumper 0.2.0, backup 0.2.2, crawler 0.2.0, site-search 0.3.0, holidays 0.2.0, opening-hours 0.2.0, browsershot 0.1.6, pdf 0.2.2 | 8 | Each dependent only after its sibling verifies live | 25-50 min |
| E2. Existing A-P | activitylog 0.3.0, analytics 0.3.0, dompdf 0.2.2, excel 0.3.0, feed 0.2.2, honeypot 0.2.2, image 0.3.0, image-optimizer 0.1.6, mailcoach-mailer 0.3.0, mailcoach-sdk 0.3.0, medialibrary 0.4.0, passport 0.4.0, pdf-to-text 0.1.6, period 0.2.0 | 14 | — | 45-85 min |
| E3. Existing P-T + cashier last | permission 0.5.0, response-cache 0.3.0, robots-txt 0.2.0, sanctum 0.5.0, scramble 0.3.0, settings 0.2.2, simple-excel 0.2.0, sitemap 0.2.2, spatie-image 0.2.0, spreadsheet-ods 0.2.0, ssl-certificate 0.2.0, suspicious-login 0.3.0, tenancy 0.6.0, cashier 0.5.0 | 14 | Cashier last in the stage: publish only after the item-7 sandbox proof passes or the user explicitly waives it. Permission: Postgres migration question decided (fix/verify or ship with caveat stated) | 45-85 min |
| N1. New, burst group | captcha, codes, comments, csp, ffmpeg (all 0.1.0) | 5 | Uses the new-name burst of 5. Confirm all 31 names are unclaimed in Stage 0 before spending the burst | 15-30 min |
| N2. New | fortify, geoip, health, horizon, impersonate, localization | 6 | **geoip gated:** do not publish until maxminddb is upgraded past RUSTSEC-2025-0132 (fixed >= 0.27) and deny/audit re-run clean of it, or the user explicitly waives shipping a known-vulnerable dep. Defer geoip to the end of N5 if the fix is not ready; nothing depends on it | about 60 min throttle floor for the group |
| N3. New | mailbox, markdown, mcp, model-states, money, nestedset | 6 | — | about 60 min throttle floor |
| N4. New | newsletter, passkeys, phone, pulse, push-notifications, query-builder, sluggable | 7 | Passkeys verifier choice confirmed or waived (program report) | about 70 min throttle floor |
| N5. New | smtp, socialite-providers, sortable, tags, translatable, webhook-client, webhook-server | 7 | Plus geoip here if deferred from N2 | about 70 min throttle floor |
| F. Facade | rupirate 0.4.0 | 1 | Only after all 68 wired packages verify live at pinned lines; facade dry-run first, now meaningful | 15-30 min incl. smoke |
| G. GitHub push | Root README + `rupirate/` tree snapshot, batches of roughly 1.2 MiB | — | After publishing (below) | 30-60 min |
| S. Smoke | `cargo install rupirate --features cli`, one live `cargo rupirate outdated`, consumer resolve checks | — | On a networked machine | 15-30 min |

Total publish span, estimate: existing stages about 2-3.5 hours
of paced work; new stages at least 4 hours 20 minutes of
throttle span (estimate 4.5-6 hours wall clock in one sitting,
or split across sittings at group boundaries); facade, push,
and smoke about 1-2 hours. Realistically two sittings: E1-E3 in
one, N1-N5 + F + G + S in a second long one, or N-groups spread
over two days. These are estimates; the only hard numbers are
the throttle floors.

### Stage 0 preflight checklist

1. Re-verify every live version on crates.io via the connector
   helper; the bump table is from in-tree records. Confirm all
   31 new names are unclaimed (a taken name stops that crate;
   renaming is a user decision).
2. `cargo publish --dry-run` per crate in publish order for all
   67 non-facade crates (facade dry-run waits until after N5).
3. Grep each README/DOCUMENTATION for version mentions; the
   install snippet must name the prepared version before publish
   (the permission 0.2.2 stale-snippet lesson).
4. Re-run `cargo deny check` and `cargo audit`. Expected state
   today: advisories red on maxminddb only (item 6). Geoip gate
   above; any *new* advisory since this report stops the ship
   until triaged.
5. Decide or explicitly waive, in one user message, the open
   gates: cashier sandbox proof (item 7 ask), permission
   Postgres migration, passkeys verifier, money ISO table
   subset, GitHub cleanup (17 removed packages + binary
   fixtures snapshot pushes cannot delete/carry).
6. Confirm the publish ledger: a file recording crate, version,
   publish time, and `check.py` verification per crate, updated
   as each publish lands, so a stopped stage resumes exactly
   where it left off and never re-publishes a landed version.

### Per-stage verification

After every single publish, before the next: `check.py` shows
the new `default_version` and incremented `num_versions`.
After every stage: spot-check the crates.io page/README of the
stage's crates (install snippet version, docs link), confirm
docs.rs built (or note a docs.rs failure for a follow-up patch;
it does not block the next stage unless the crate itself is
broken), and update the ledger. After E1 specifically: a
throwaway consumer crate resolving backup, site-search,
opening-hours (with holidays feature), and pdf from crates.io
proves the sibling lines resolve. After F: consumer checks with
several facade features, including `cashier` and
`cashier-paddle`, plus the CLI smoke in stage S.

### Stop conditions (hard stops, no sleep-retry)

- **Any 429 from crates.io: hard stop for that publish class.**
  Record the retry time from the error message in the ledger,
  end the sitting for that stage, and resume only in a later
  sitting at or after that time. Never sleep-and-retry in a
  loop, never retry through another endpoint or tool, and never
  treat a 429 as a reason to reorder into the other class
  without noting it (existing-version and new-name buckets are
  separate, so finishing an existing stage while new names cool
  down is allowed only if it was already the plan).
- Any publish error whose outcome is ambiguous: stop, run
  `check.py` first. If the version landed, ledger it and move
  on; only re-publish a version confirmed absent. A version can
  never be overwritten or reused.
- Verification mismatch (`default_version` not the prepared
  version, README snippet stale, sibling consumer resolve
  fails): stop the stage, fix forward with a new patch version
  only on the user's go. Never yank without the user's explicit
  decision.
- A new-name claim conflict, a dry-run failure, a new advisory,
  or a gate (geoip/cashier/permission) still undecided when its
  crate comes up: defer that crate to the end of its class if
  nothing depends on it, otherwise stop the stage.
- GitHub push: verify remote head against the sync record
  before and after each batch; never advance the sync record on
  an uncertain write.

### GitHub push (after publish)

Stage G runs only after the facade verifies live, per the
program report: snapshot-push root README + `rupirate/` tree in
batches of roughly 1.2 MiB, excluding Cargo.lock, target/,
binary fixtures the snapshot cannot carry (known: excel /
simple-excel spreadsheet fixtures, dompdf logo.png), and all
scratch/QA logs and reports not meant for the repo. Verify the
remote head against the sync record before and after each
batch.

Known cost of push-after-publish: crates.io READMEs link to
GitHub DOCUMENTATION.md files, and for the 31 new crates those
links 404 from their publish moment until stage G lands. That
window is hours, not minutes, because of the new-name throttle.
If the user prefers no dead-link window, the alternative is one
intermediate push after E3 (existing crates' docs go live; new
crates still wait) — a user decision, not assumed here. The
17 removed packages still on GitHub and the missing binary
fixtures remain a separate cleanup decision; snapshot pushes
cannot delete.

## Open decisions for the user (consolidated)

1. Ship go/no-go for the staged plan above (68 publishes +
   GitHub push), and the dead-link window vs intermediate push.
2. Cashier sandbox keys/ids (item 7 ask) or an explicit waiver
   to ship cashier 0.5.0 fake-proven.
3. Geoip maxminddb upgrade before N2 (recommended) or waiver.
4. Permission Postgres, passkeys verifier, money ISO subset,
   GitHub cleanup — as recorded in the program report.
5. Chrono migration scheduling by the 2027-03-17 review date
   (item 6); no decision needed before ship.
