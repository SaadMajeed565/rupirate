# Cashier audit — Step A (audit) + Step A2 (red-team)

- **Crate:** `~/workspace/rupirate/rupirate-cashier/` (`rupirate-cashier` 0.1.0, Stripe billing on `laravel-rust` 0.1.4)
- **Auditor:** Panda, re-read from scratch. The whole crate was read line by line — every `src/` file, the test file, README, CHANGELOG, and Cargo.toml (2,030 lines total: 1,486 `src/` + 347 tests + docs). Every finding below was verified against the code I read myself; the four headline findings were additionally proven by live throwaway tests (written, run, then deleted — see R-H1, R-M1, R-L1, A-M2).
- **Date:** 2026-12-04
- **Commit audited:** `d73a552` ("Drop the planned brand-rename warning, rupirate is final") — the last commit that touched this crate; the working tree is clean. No code was changed by this audit.
- **Verification runs (mine, not inherited):** `cargo test -p rupirate-cashier` — 8 lib unit tests + 9 integration tests pass, 0 failed; 2 doctests ignored. `cargo clippy -p rupirate-cashier --all-targets` — clean, no warnings. `cargo fmt -p rupirate-cashier --check` — clean. `cargo audit` could not run fresh (the registry is unreachable from this VM — see "Dependency audit"). No `unsafe` blocks, no `unwrap()`/`expect()` in production code (only in `#[cfg(test)]` modules).
- **Background read (context only):** `~/workspace/rupirate/SANCTUM-AUDIT.md` and `PASSPORT-AUDIT.md` (format and severity scale), `~/workspace/rupirate/design-cashier-idempotency.md` (the M8 design proposal — **stale in a material way, see below**), `~/workspace/rupirate/QA-REPORT.md` (M8, §2–§3) and `FIX-REPORT.md` (M8), `~/workspace/rupirate/HARDENING-LOG.md`.
- **Conventions:** every finding cites `file:line`. Anything not verified by reading code or running a test is marked **unverified**. Severity is impact × likelihood in this crate as written, not in a hypothetical hardened deployment.

## Summary — finding counts

| Section | Critical | High | Medium | Low | Total |
|---|---|---|---|---|---|
| Step A — audit (production readiness, quality, tests, docs) | 0 | 0 | 5 | 7 | 12 |
| Step A2 — red-team (attack traces) | 0 | 1 | 3 | 5 | 9 |
| **Total** | **0** | **1** | **8** | **12** | **21** |

Headline: the webhook signature verification is genuinely sound *when a secret is set* — HMAC-SHA256 over `{timestamp}.{payload}`, constant-time compare via `subtle`, 300 s tolerance, future timestamps rejected — and the Stripe client is a clean, well-shaped wrapper. But there is one High, and it is real and proven live: **with no webhook secret configured (the default — empty), the endpoint accepts forged webhooks**, because HMAC accepts an empty key and nothing checks for an empty secret; the README claims the opposite (a 500). The webhook dedup that QA's M8 asked for exists now, but it was added by the pulled Claude hardening (`e852abb`) as a **cache** dedup, not the durable DB store the design proposal specified — and on the framework's default `memory` cache driver it is per-process and lost on every restart, which is exactly the failure mode the design proposal rejected. The rest is a tail of Mediums (no idempotency keys on Stripe POSTs, unknown enum values 500ing webhooks, no `metadata` on models, test gaps, stale docs) and Lows. No new Critical was found.

**On the design proposal (`design-cashier-idempotency.md`):** it is stale in two material ways and must not be treated as the current state. (1) It says "there is no dedup by event id anywhere in the package" — that was true when QA ran, but `e852abb` (pulled 2026-12-03 ~07:30, after the fix program) added a cache-based dedup to `Cashier::handle_webhook` (`src/cashier.rs:195-238`). (2) Its DB event-store proposal was never implemented, and its 6 open questions were never answered by the user — yet a dedup was shipped anyway, via a different mechanism, with none of the proposal's config surface, retention, observability, or failure-mode design. The fix step must decide: keep the cache dedup and document its driver dependence, or implement the DB store as proposed. See open questions 1–2.

## Framework facts verified (read the framework source, not assumed)

- **The default cache driver is `memory` (in-process, per-server).** `~/workspace/laravel-rust/REFERENCE.md:2630`: "Default driver is **memory** (in-process, per-server); production apps typically use **Redis** or **database**." And `:973`: "The memory store is local to one process and resets on restart — local dev/tests only. Production: database or Redis so counters persist across deploys and are shared across servers." And `:2691`: "Each running process keeps a separate `memory` store, so `cache:clear` cannot clear the in-memory cache of a running web server — restart the server instead." Tests use the `memory` store by default (`:2703`).
- **`cache::add` is atomic on every driver — but "atomic" is not "durable".** The `Store::add` trait method is documented "Store a value only when the key has none, **atomically**" (`laravel-rust-cache-0.1.4/src/cache/store.rs:89`). Implementations: `MemoryStore::add` holds one `Mutex` across the check-and-insert (`memory.rs:94-104`) — atomic within one process, lost on restart; `DatabaseStore::add` deletes expired rows for the key then does a single `insert_or_ignore` on the key PK (`laravel-rust-0.1.4/src/cache/database.rs:189-201`) — atomic at the DB level and durable; `RedisStore::add` uses `SET ... NX` (`redis.rs:118-125`) — atomic and durable. So the comment in `src/cashier.rs:208` ("`cache::add` is atomic") is true on every driver; the dedup's durability is entirely a property of which driver the app configured, and the default is the one that is not durable.
- **`DiscardStore::add` returns `Ok(false)` always** (`laravel-rust-cache-0.1.4/src/cache/store.rs:365-367`). It stores nothing and reports "not stored". See R-M3.
- **The HTTP client does not retry by itself.** `laravel-rust-client-0.1.4/src/http/client.rs` documents `.retry(3, 100.milliseconds())` as an opt-in per-request option; the cashier client never calls it. So a failed Stripe call fails once — the double-charge vector in A-M3 needs an app-level retry or an ambiguous timeout, not a framework retry.
- **`request.content()` is the raw body.** Proven by the passing webhook test (`tests/package.rs:236-260`): a signature computed over the exact posted bytes verifies, so the handler receives the raw bytes, not a re-serialized body.
- **HMAC accepts an empty key.** `hmac` 0.13's `KeyInit::new_from_slice` pads any key (including empty) to the block size; it only errors on over-long keys. `verify_signature` (`src/webhook.rs:178-179`) therefore computes a valid HMAC with an empty secret instead of failing — proven live (R-H1), not just read.
- **`event::fake()` is per-application.** `laravel-rust-events-0.1.4/src/event/fake.rs`: "separate applications never share fake state." My first two-app proof attempt measured the fake, not the dedup; the corrected proof checks cache-key visibility instead (R-M1).
- **The testbed uses `CACHE_STORE=database`** (`~/workspace/rupirate-testbed/.env:33`), so QA's M8 repro (mock sender, two deliveries, two listener firings) was against the pre-dedup code; the dedup has never been exercised against the testbed's database cache.

## Dependency audit

- `cargo tree -p rupirate-cashier --depth 1`: direct deps are `laravel-rust` 0.1.4, `serde` 1.0.229, `serde_json` 1.0.154, `hmac` 0.13.0, `sha2` 0.11.3, `subtle` 2.6.1. No advisory hits any of them in the recorded workspace audit.
- **A fresh `cargo audit` could not run** — the registry is unreachable from this VM (every request times out: "request could not be completed in the allotted timeframe"; direct crates.io access is blocked by the egress proxy, same as the crates.io connector note). The recorded workspace state is 3 vulnerabilities (calamine 0.38 RUSTSEC-2026-0628, lopdf 0.35 RUSTSEC-2026-0187, rsa 0.9.10 RUSTSEC-2023-0071) plus unmaintained warnings — **none is in cashier's tree**. Re-run `cargo audit` from a networked machine before publishing; do not treat this paragraph as a fresh all-clear.

---

## Step A — Audit findings

### Medium

**A-M1 — No `metadata` on any model: listeners cannot correlate a webhook to a local user without an extra Stripe API call.**
`src/models.rs:31-45` (`Customer`), `:69-102` (`Subscription`), `:227-276` (`Invoice`) — none carries Stripe's `metadata` map. The standard listener pattern for a billing crate is reading `subscription.metadata.user_id` (or `customer.metadata`) to find the local user whose access to grant or revoke. Here the listener gets a `Subscription` with an id and a customer id, and must either call Stripe again (extra latency, extra failure mode, extra cost) or maintain its own `stripe_customer_id → user` mapping — which the `Billable` trait (`src/cashier.rs:241-256`) does not provide either (it only names the Stripe customer id and contact details; it has no `subscribed()`, `subscription()`, or `on_trial()` helpers, unlike upstream Cashier's Billable). Upstream Laravel Cashier exposes metadata on its models. Rated Medium (completeness): the core billing flows work, but the most common listener task needs a workaround.

**A-M2 — An unknown `SubscriptionStatus` (or any unknown value in a required field) fails the whole webhook parse, so the route 500s and Stripe retries it for ~3 days.**
`src/models.rs:48-66`: `SubscriptionStatus` is a closed 8-variant enum (`Incomplete`, `IncompleteExpired`, `Trialing`, `Active`, `PastDue`, `Canceled`, `Unpaid`, `Paused`) with no `#[serde(other)]` catch-all, and `Subscription.status` (`:76`) is required. `WebhookEvent::from_json` (`src/webhook.rs:107-108`) maps a `serde_json::from_value` failure into an error, which the route surfaces as a 500 — and Stripe retries a 500 with backoff for ~3 days, every attempt failing the same way. The `Unknown` event variant (`src/webhook.rs:61-65`) catches unknown *event types*, but not unknown values inside a known type. Same shape for other required fields: `SubscriptionItem.price` (`:123`), `Price.id` (`:136`), `PortalSession.url` (`:380`).
- *Proof:* a throwaway test (`tests/proof_tmp.rs`, deleted after running) called `WebhookEvent::from_json` with `"status": "paused_forever"` on a `customer.subscription.updated` event. Result: **`is_err=true`** — the whole event fails to parse. Proven live.
- *Impact:* a future Stripe status (or a renamed/reshaped field) turns one webhook type into a 3-day retry storm of 500s, and the listener never runs — so the access change the event describes never happens either. *Fix:* a catch-all variant (`#[serde(other)] Unknown` on the enum, or `#[serde(default)]` on the field with an `Unknown(String)` arm) plus a test with an unrecognized status.

**A-M3 — No idempotency keys on mutating Stripe API calls: an ambiguous failure can double-charge.**
`src/stripe.rs:79-90` (`post`): every POST sends the secret key and the pinned API version, but no `Idempotency-Key` header — on any call (`create_customer`, `create_subscription`, `cancel_subscription`, `swap_subscription_price`, `set_subscription_quantity`, `create_checkout_session`, `create_portal_session`). If a `create_subscription` request reaches Stripe and creates the subscription, but the response is lost (timeout, connection reset), the app sees an error; a retry — the natural, reasonable response — creates a second subscription and bills twice. There is no way for a caller to supply a key, and the crate generates none. Upstream Stripe best practice is an idempotency key per mutating call; upstream Laravel Cashier (PHP) also does not set them by default, so this is parity with upstream — but parity with the classic double-charge vector. Rated Medium (needs an ambiguous failure plus a retry; the failure mode is a real double charge, not a crash).

**A-M4 — Test gaps: the trial path, quantity path, error paths, and the High finding are all untested.**
`tests/package.rs:1-347` has 9 integration tests and `src/` adds 8 unit tests (3 models, 5 webhook). Untested (verified by grepping the test files for the names — none appear):
- `subscribe_with_trial` (`src/cashier.rs:96-108`) — the `trial_period_days` form field is never sent in a test.
- `set_quantity` (`src/cashier.rs:158-166`) — never called; the `items[0][quantity]` form shape is unasserted.
- `StripeClient::update_customer` and `get_invoice` (`src/stripe.rs:124-141`, `:303-305`) — never called (and `Cashier` does not wrap them, see A-L3).
- `Cashier::customer` / `Cashier::subscription` getters — never called.
- Webhook 400 paths: missing body and missing `Stripe-Signature` header (`src/http.rs:23-31`) — never exercised over HTTP.
- Webhook `Unknown` event type over HTTP (only unit-level `from_json`, `src/webhook.rs:291-299`).
- The R-H1 hole: no test posts a webhook with an empty secret (the proof test is the shape — resurrect it as a regression test for the fix).
- Concurrency: no test delivers the same event twice concurrently (the "atomic" claim in `src/cashier.rs:208` is untested).
- Listener-failure path: no test makes dispatch fail and asserts the dedup key is forgotten and the retry re-fires.
- `ended()` with a Canceled subscription past its period end, `on_grace_period()` with a Canceled status, `total_major()` on a zero-decimal currency — none asserted.
- Both doctests are `ignore`d (`src/provider.rs:12`, `src/webhook.rs:15`) — if an example rotted, nothing would catch it.
Rated Medium rather than High because the core paths — customer/subscription/checkout/portal/invoices, error surfacing, webhook verify/dispatch/reject/replay — *are* tested at the HTTP level; the gaps are around the edges and the one High.

**A-M5 — Docs are stale and one claim is false: README still says "Not on crates.io yet" with the `/rupirate/` path, the CHANGELOG stops at 0.1.0, and the webhook section's "missing secret is a 500" is wrong.**
- `README.md:11-18`: "Not on crates.io yet" plus the path `../rupirate/rupirate-cashier` — the `/rupirate/` segment the user already corrected for passport and sanctum ("why using /rupirate/?"). The same staleness as passport/sanctum pre-fix.
- `README.md:127`: "A bad signature or stale timestamp is a `400`; a missing webhook secret is a `500`, because the endpoint can't verify anything without one." The second half is false — proven live (R-H1): a missing (empty) secret accepts forged webhooks with a 200.
- `README.md` never mentions the webhook dedup at all: no idempotency section, no cache-driver dependence, no 7-day TTL, no `cache:clear` caveat. An operator reading the README has no way to know the dedup exists or what it depends on.
- `CHANGELOG.md:1-21` has only the 0.1.0 entry (2026-12-02). Since then `e852abb` changed `cashier.rs` (the whole dedup block), `d4de488` replaced the constant-time compare with `subtle`, and `d73a552`/`b28471a` touched the docs — none of it recorded.
Rated Medium because the false 500 claim is a security-relevant misstatement, not just staleness.

### Low

**A-L1 — `on_grace_period()` does not check status: a Canceled subscription with `ended_at: None` reports both `cancelled()` and `on_grace_period()`.**
`src/models.rs:174-176`: `on_grace_period` is `cancel_at_period_end && ended_at.is_none()`, with no status check. A subscription object in an inconsistent state — status `Canceled` but `ended_at` missing (possible: `ended_at` has `#[serde(default)]`, so a webhook object that omits it parses as `None`) — is simultaneously "cancelled" and "on grace period". An app gating access on `on_grace_period()` would keep granting access to a cancelled subscription. Narrow (Stripe sets `ended_at` on cancel), Low. *Fix:* require `active()` (or `status == Active | Trialing`) in `on_grace_period()`.

**A-L2 — `Invoice::total_major()` is float money, and the doc only warns about zero-decimal currencies.**
`src/models.rs:305-307`: `self.total as f64 / 100.0`. Minor-unit storage is correctly `i64` everywhere else; this convenience converts to `f64`, where `19.99` is not exactly representable and arithmetic on it accumulates float error. The doc warns "zero-decimal currencies need the raw `total`" but not that the result must never feed arithmetic. Low (a display helper; the raw `total` is right there).

**A-L3 — `Cashier` does not wrap `update_customer` or `get_invoice`, and Checkout is subscription-mode only.**
`src/stripe.rs:124-141` (`update_customer`) and `:303-305` (`get_invoice`) exist on the client, but `src/cashier.rs` exposes neither — an app must drop to `cashier.client()` for them. `create_checkout_session` (`src/stripe.rs:246-274`) hardcodes `"mode": "subscription"`; there is no payment-mode Checkout, no promotion-code/coupon parameter, and no `success_url`/`cancel_url` validation. Upstream Cashier has all of these. Low (API completeness; the client escape hatch exists).

**A-L4 — `swap_price` / `set_quantity` only touch the first item and hardcode proration.**
`src/stripe.rs:200-243`: both take `subscription.items.data.first()` and send `items[0][id]` / `items[0][price|quantity]` with `proration_behavior=create_prorations`. A multi-item subscription's other items are untouched, the caller cannot choose which item to swap, and there is no `none` / `always_invoice` proration option. The doc ("replace its first item's price") is accurate; the missing choice is the gap. Low.

**A-L5 — `handle_webhook` parses the payload twice, and `WebhookEvent` drops the envelope id.**
`src/cashier.rs:195-213`: `verify_and_parse` parses the payload, then `serde_json::from_slice(payload)` parses it again just to read `id`. And `WebhookEvent::from_json` (`src/webhook.rs:96-103`) reads only `type` and `data.object` — the envelope `id` is discarded, so listeners receive no Stripe event id to log, correlate, or dedup on themselves. The design proposal flagged this too ("The handler must extract `payload["id"]` … Whether that becomes a `WebhookEvent::id()` accessor or stays handler-local is an implementation detail"). Low (inefficiency + DX).

**A-L6 — No audit logging anywhere in the crate.**
Grep for `log::`, `tracing::`, `println!`, `eprintln!`, `dbg!` across `src/` returns nothing. Webhook receipt, verification failures, duplicate drops, dispatch failures, subscription creates/cancels/swaps — all invisible. A forged-webhook attempt (with a real secret set), a replay storm, or a double-charge is undetectable from the crate's side. Same class as sanctum A-M1 and passport A-M3; rated Low here rather than Medium because the app's listeners and Stripe's own dashboard are the natural audit trail for billing, and the crate's surface is narrower than passport's. Still, a verification-failure log line (never a secret or payload) would close the detection gap.

**A-L7 — No input validation on quantities: a negative quantity is sent to Stripe.**
`src/cashier.rs:83-94` (`subscribe`), `:160-166` (`set_quantity`), and `src/stripe.rs:150-166` (`create_subscription`): `quantity: i64` with no check. A negative quantity goes to Stripe, which rejects it — fail-closed at Stripe, but the error is Stripe's, not the crate's, and a `quantity: 0` (cancel-by-quantity in Stripe's semantics) is sent without comment. Low.

### Step A — verified good (not findings)

- Signature verification is sound with a real secret: HMAC-SHA256 over `"{timestamp}.{payload}"`, constant-time compare via `subtle` 2.6.1, 300 s tolerance rejecting stale *and* future timestamps, multiple `v1` signatures tried (key rotation), malformed hex skipped, missing timestamp / missing signature → 400. Unit tests assert the happy path, wrong secret, stale timestamp, and malformed header (`src/webhook.rs:240-310`).
- The dedup claim happens **after** signature verification (`src/cashier.rs:195-218`): an unverified id can never poison the dedup store. Correct order.
- On listener failure the dedup key is forgotten and the error returned (`src/cashier.rs:224-233`), so Stripe retries and the retry re-fires — the fail-open direction is the safe one for a failed listener.
- TTL 7 days (`src/cashier.rs:216`) covers Stripe's ~3-day retry window.
- `cache::add` is atomic on every driver (verified in framework source — see "Framework facts verified"), so two concurrent deliveries of the same event cannot both win *within one store*.
- `StripeClient` Debug redacts the secret key (hand-written `Debug`, `src/stripe.rs:25-31`; regression test `tests/package.rs:340-347` with a canary secret).
- `cashier:info` never prints secrets — booleans only (`src/commands.rs:6-24`).
- `require_key` fails with a clear message when no Stripe secret is set (`src/stripe.rs:60-66`) — for API calls. (The webhook path has no equivalent check: see R-H1.)
- `Unknown` event variant catches unrecognized event types, so no webhook type is dropped silently (`src/webhook.rs:61-65`, `src/webhook.rs:139-143`).
- `string_or_id` / `optional_string_or_id` handle Stripe's expanded objects (`src/models.rs:13-28`, `:280-300`).
- Money is `i64` minor units everywhere it is stored; the API version is pinned (`2025-08-27.basil`, `src/stripe.rs:15`); Stripe errors surface their message and type (`src/stripe.rs:312-336`).
- `cancel_subscription` / `resume_subscription` use the correct Stripe calls (DELETE for immediate cancel, `cancel_at_period_end` true/false otherwise, `src/stripe.rs:168-196`).
- The webhook route is registered without a middleware group — no CSRF or session involved (`src/provider.rs:28-30`, `src/http.rs:1-10`), which is correct for a webhook.
- No `unsafe` blocks. No `unwrap()`/`expect()` in production code. No `TODO`/`FIXME`/`todo!`/`unimplemented!` in `src/` or `tests/`. Clippy clean; fmt clean; tests green (see header).

---

## Step A2 — Red-team pass

### Threat model

**Assets:** the Stripe secret key (`sk_live_...` — full API access, can charge/refund/cancel); the webhook endpoint secret (`whsec_...` — forges webhooks); subscription/customer state as the app understands it (access granted/revoked on webhook events); money (double charges, granted-without-payment).

**Entry points:** `POST /stripe/webhook` (network, unauthenticated — anyone can POST); `Cashier`/`StripeClient` methods (trusted app code, outbound to `https://api.stripe.com/v1` with the secret key); env vars `STRIPE_SECRET` / `STRIPE_WEBHOOK_SECRET` / `CASHIER_*` (host); the default cache store (where dedup state lives).

**Trust boundaries:** (1) network attacker ↔ webhook endpoint (no auth needed to *attempt*; the signature is the only gate); (2) Stripe ↔ the app (the webhook secret is the trust root — if it is empty, the boundary is gone, see R-H1); (3) the app's cache store ↔ dedup correctness (the dedup is only as durable as the store, see R-M1/R-M3); (4) app code ↔ Stripe ids (unvalidated interpolation, see R-L4).

**Likeliest attack paths, ranked:**
1. Webhook secret unset (the default) → forge any webhook → grant access without payment or revoke a paying customer's access (R-H1).
2. Dedup lost on restart / not shared across processes → Stripe retry re-fires a listener's side effect (grant/credit/email twice) (R-M1).
3. Crash between dedup claim and dispatch on a durable driver → the event is silently lost, Stripe believes it delivered (R-M2).
4. `CACHE_STORE=discard` → every webhook silently dropped with a 200 (R-M3).
5. Ambiguous Stripe failure + app retry → duplicate subscription, double charge (A-M3).

### High

**R-H1 — With no webhook secret configured (the default), the endpoint accepts forged webhooks. The README's "missing secret is a 500" claim is false.**
- *Where:* `src/webhook.rs:177-179` (`Hmac::<Sha256>::new_from_slice(secret.as_bytes())` — HMAC accepts an empty key, so an empty secret computes a valid HMAC instead of erroring); `src/cashier.rs:195-204` (`handle_webhook` never checks `self.config.webhook_secret.is_empty()`); `src/http.rs:19-33` (the route never checks either). `src/config.rs:13-14` defaults `STRIPE_WEBHOOK_SECRET` to `""`. The README (`README.md:127`) claims "a missing webhook secret is a `500`, because the endpoint can't verify anything without one" — there is no such check anywhere in the crate.
- *Attack (proven live, not just code-read):* (1) The app installs the provider and never sets `STRIPE_WEBHOOK_SECRET` (or sets it to empty) — the default state. (2) The attacker computes `HMAC-SHA256("", "{now}.{payload}")` for any payload — e.g. `{"type":"customer.subscription.deleted", ...}` for a victim's subscription, or `{"type":"invoice.paid", ...}` for their own. (3) The attacker POSTs it to `/stripe/webhook` with a `Stripe-Signature` header. The HMAC matches (both sides used the empty key), the timestamp is fresh, the event parses and dispatches. The app's listener revokes the victim's access, or grants the attacker's.
- *Proof:* a throwaway test file (`tests/proof_tmp.rs`, deleted after running) built an app with `STRIPE_WEBHOOK_SECRET=""`, signed a payload with an empty key, and (a) called `verify_signature` with `""` — **`is_ok() == true`** — and (b) POSTed it to `/stripe/webhook` — **200, and the `WebhookReceived` event dispatched (count 1)**. Both assertions passed; the file was deleted and the tree is clean.
- *Impact:* full webhook forgery on any misconfigured deployment — grant access without payment, revoke a paying customer's access, or fire any listener side effect. *Severity:* High (not Critical: it requires the secret to be unset; with a real secret set, verification is sound and the attack fails). *Confidence:* proven (live test at unit + HTTP level, plus code-reading).
- *Fix:* fail closed in `handle_webhook` (and/or the route): return a 500 when `webhook_secret` is empty, before verifying — which is exactly what the README already claims. Add a regression test: empty-secret app + forged webhook → 500 and zero dispatches (the proof test above is the shape). Also fix the README to describe the real behaviour.
- *Secondary effect, same root cause:* `Cashier::from_config` happily builds a service with an empty webhook secret and no warning; `cashier:info` prints "Webhook secret set: false" but nothing refuses to serve webhooks in that state.

### Medium

**R-M1 — The webhook dedup lives in the default cache store; on the default `memory` driver it is per-process and lost on every restart.**
- *Where:* `src/cashier.rs:206-220` (`cache::add(key, true, ttl)` on the *default* store, key `cashier:webhook:{event_id}`, TTL 7 days). The framework's default cache driver is `memory` (verified in framework source + REFERENCE.md:2630/973): per-process, resets on restart, never shared across servers.
- *Attack / failure (proven live):* (1) Stripe delivers `evt_1` to server process A; A's memory cache records it; the listener runs once. (2) The app restarts (deploy) — the memory cache is gone. (3) Stripe retries `evt_1` (it retries for ~3 days); the new process has no record of it and dispatches it again — the listener's side effect (grant access, credit, email) fires twice. Same for two processes behind a load balancer or a web server + a second worker: each has its own memory store, so each dispatches the same event once.
- *Proof:* a throwaway test (`tests/proof_tmp.rs`, deleted after running) delivered one event to app1, then checked cache visibility from a second application: **key visible in app1: `true`, in app2: `false`**. The dedup does not cross an application (process) boundary on the default driver. (An earlier attempt measured the event fake instead of the cache and was discarded — `event::fake()` is per-application by design, so it could not observe app2's dispatch; the cache-visibility probe is the correct one.)
- *Impact:* the M8 double-fire the design proposal was written to fix is still present on a default-configured app — the exact failure mode the proposal rejected for the in-memory alternative ("Lost on restart; useless against Stripe's multi-day retries"). The dedup works only when the app has configured a durable shared cache (`database` or `redis`), which the crate never mentions, checks, or documents. *Severity:* Medium (the single-process, no-restart case works; multi-process/restart cases re-fire). *Fix:* either implement the DB event store from `design-cashier-idempotency.md` (durable by construction), or keep the cache dedup and fail loudly / document loudly that it requires a durable shared cache store — plus a config switch. Needs the user's word (open questions 1–2).

**R-M2 — No `processing` state: a crash between the dedup claim and dispatch loses the event on durable drivers.**
- *Where:* `src/cashier.rs:206-238`: `cache::add` (claim) → `laravel::event::dispatch` → on `Err`, `cache::forget` and return the error. There is no `processing` state and no lease — unlike the design proposal's §3.2–§3.4, which exists precisely to handle this window.
- *Failure:* on the `database`/`redis` drivers, if the process dies (panic, SIGKILL, OOM, deploy) after `cache::add` succeeds but before dispatch completes, the key persists for 7 days. Stripe's retry then finds the key, `cache::add` returns `false`, and the handler returns 200 **without dispatching**. The listener never runs, and Stripe believes delivery succeeded — the event is silently lost. A lost `invoice.paid` means access never granted; a lost `customer.subscription.deleted` means access never revoked. (On the `memory` driver the failure mode flips: a crash clears the key, so the retry re-fires — safe direction, but that is the same volatility as R-M1.) *Severity:* Medium (narrow window — the crash must land between two adjacent awaits — but the consequence is a silently lost billing event, and the design proposal already specified the fix: a `processing` row with a 5-minute lease). *Confidence:* code-reading (a process-crash repro was not run — killing a process mid-request was not proportionate for a Medium whose mechanism is evident from the code).
- *Fix:* the design proposal's claim/lease/mark sequence, or at minimum a `processing` marker with a short TTL that a retry can reclaim.

**R-M3 — The `discard` cache driver silently drops every webhook with a 200.**
- *Where:* `src/cashier.rs:217-220` treats `cache::add → false` as "already seen, return 200 without dispatching". `DiscardStore::add` returns `Ok(false)` **always** (verified in framework source, `store.rs:365-367`) — it stores nothing. So an app whose default cache store is `discard` (a real built-in driver, used when caching is disabled) gets `200 "Received"` for every id-bearing webhook while **no listener ever runs**. The `add` return value conflates "duplicate" with "this store doesn't store". (Webhooks *without* an envelope id skip the dedup and do dispatch — see R-L1 — so the failure is also inconsistent: id-bearing events dropped, id-less events delivered.)
- *Impact:* silent, total webhook loss for affected apps, with a 200 that tells Stripe delivery succeeded. *Severity:* Medium (requires the discard driver as default; the failure is silent and total). *Fix:* distinguish "duplicate" from "store unavailable / non-storing" — e.g. check `cache::has` after a `false`, or refuse to serve webhooks when the default store is `discard`, or move dedup out of the cache entirely (the DB store).

### Low

**R-L1 — A webhook without an envelope `id` bypasses dedup entirely.**
- *Where:* `src/cashier.rs:211-215`: `key` is `None` when `payload["id"]` is missing or empty, so no `cache::add` runs and the event dispatches on every delivery.
- *Proof:* a throwaway test (`tests/proof_tmp.rs`, deleted after running) POSTed the same verified webhook without an `id` field twice — **dispatched count: 2**. Proven live.
- *Impact:* the dedup's contract ("the same verified event must not be dispatched twice", `src/cashier.rs:207-208`) has a hole. In practice Stripe events always carry ids and only Stripe holds the signing secret, so a no-id verified event is essentially unreachable — Low. *Fix:* reject a verified payload with no id (400) instead of dispatching it unconditionally.

**R-L2 — `cache:clear` / `cache::flush()` wipes all webhook dedup state.**
- *Where:* dedup keys live in the default cache store (`src/cashier.rs:206-220`), which operators routinely flush — `laravel cache:clear` is a standard deploy step, and flushing a database store "empties the entire cache table" (REFERENCE.md:2691). After a flush, any Stripe retry inside the 7-day window re-fires. The design proposal's DB store would not have this problem (its purge is retention-scoped, not a flush). No warning in the README. Low (operational; the flush is an operator action, not an attacker action).

**R-L3 — No rate limiting on the webhook endpoint.**
- *Where:* `src/http.rs:19-33` and `src/provider.rs:28-30` — the route has no throttle middleware, and the handler does an HMAC per request before any other work. An attacker can flood `POST /stripe/webhook` with garbage; each attempt costs one HMAC (cheap) plus a 400, and valid-signature floods are impossible without the secret, so this is a CPU/robustness issue, not a forgery issue. The framework has a `Throttle` middleware (REFERENCE.md:972) the provider could attach. Low. *Fix:* attach the framework throttle to the webhook route, or document that the app should.

**R-L4 — Stripe ids are interpolated raw into URLs and query strings, with no encoding or validation.**
- *Where:* `src/stripe.rs:116` (`/customers/{customer_id}`), `:160`, `:172`, `:177`, `:189`, `:209`, `:235`, `:304` (same pattern for subscriptions/invoices), and `:297` (`/invoices?customer={customer_id}&limit={limit}` — unencoded in a query string). A customer/subscription id containing `/`, `?`, `&`, or `#` breaks out of its path segment or injects query parameters. The host is fixed to `api.stripe.com`, so the blast radius is "call a different Stripe endpoint than intended, authenticated with the secret key" — not SSRF to an arbitrary host. Ids normally come from Stripe via app code, so this needs app misuse (passing user input as an id). Low. *Fix:* percent-encode path segments and query values, or validate ids against Stripe's `[a-zA-Z0-9_]+` shape.

**R-L5 — The signed payload uses lossy UTF-8 and a re-formatted timestamp.**
- *Where:* `src/webhook.rs:177`: `format!("{timestamp}.{}", String::from_utf8_lossy(payload))` — the timestamp is the *parsed* `i64`, re-formatted, not the raw header string; and the payload is lossy-converted from bytes. A header like `t=0123` would be re-signed as `123.` and fail, and a payload with invalid UTF-8 would be re-signed over different bytes and fail. Stripe never sends leading-zero timestamps or non-UTF-8 JSON, so this is theoretical — and it fails closed (a 400), never open. Low (pedantic correctness note; the strict fix is to sign the raw header timestamp string and the raw payload bytes).

### Step A2 — checked and not vulnerable (no finding)

- **SQL injection:** the crate has no database at all — no migrations, no tables, no raw SQL, no query builder use. Nothing to inject into.
- **Timing oracles on the signature itself:** fixed by construction — `subtle::ct_eq` over the 32-byte expected HMAC vs the presented bytes (`src/webhook.rs:201-203`); length mismatch returns `false` (lengths are not secret — the expected value is fixed-length).
- **Replay within the tolerance window:** a captured valid webhook *can* be replayed inside the 300 s window — that is inherent to Stripe's scheme (the timestamp is the only freshness signal) and is exactly what the dedup exists to absorb; outside the window the timestamp check rejects it.
- **Secret leakage through `Debug` / logs:** `StripeClient` hand-writes a redacting `Debug` (test with a canary secret passes); `cashier:info` prints booleans only; the crate logs nothing at all (see A-L6 — the absence is a detection gap, not a leak).
- **Open redirects / SSRF / path traversal:** no redirects; the Stripe host is hardcoded (`https://api.stripe.com/v1`, `src/stripe.rs:57-59`); ids are interpolated into the path (R-L4) but cannot change the host.
- **Stored XSS / CSRF:** no HTML rendering; the webhook route has no session or cookies, so there is no CSRF surface. If the app uses the framework's session guard for browser sessions, CSRF is the framework's job.
- **Cross-request state leak:** the dedup state lives in the cache (shared by design), not in request context; there is no per-request secret state to leak.
- **Token/secret in the dedup key:** the key is `cashier:webhook:{event_id}` — an event id, not a secret. The stored value is `true`. Nothing secret is cached.
- **Integer overflow in money math:** amounts are `i64` minor units; no arithmetic is performed on them in the crate except `total as f64 / 100.0` (A-L2). No overflow path was found.
- **Fuzzing:** the crate has no hand-written parsers beyond `hex_decode` and the `Stripe-Signature` split — both are total functions with explicit error paths, and both are unit-tested (`src/webhook.rs:240-310`).

---

## Proposed features (ranked by value vs effort)

Proposals only — none implemented.

| # | Feature | Value | Effort | Notes |
|---|---|---|---|---|
| 1 | Fail closed on an empty webhook secret (R-H1) | Highest — closes the High | Trivial (one check + test) | The proof test is the regression test; the README already claims this behaviour. |
| 2 | Durable webhook dedup (DB event store per `design-cashier-idempotency.md`, or a documented cache-store requirement) | High — closes R-M1/R-M2/R-M3 | Medium–High (new table + store trait + command) | Needs the user's answers to the design proposal's 6 questions first. |
| 3 | Idempotency keys on mutating Stripe POSTs (A-M3) | High — removes the double-charge vector | Low–Medium (key generation or a caller-supplied key) | Needs open question 3. |
| 4 | Catch-all for unknown enum values (A-M2) | Medium — stops the 500/retry storm | Trivial (`#[serde(other)]` + test) | The proof test is the regression test. |
| 5 | `metadata` on Customer/Subscription/Invoice (A-M1) | Medium — the standard listener correlation | Low (one field each + tests) | Needs open question 4. |
| 6 | Audit logging for webhooks (A-L6) | Medium — makes forgery/replay detectable | Low–Medium (log facade choice is the question) | Must never log secrets or full payloads. |
| 7 | `WebhookEvent::id()` accessor (A-L5) | Low–Medium — listeners can log/correlate | Trivial | The design proposal already asks for it. |
| 8 | Throttle on the webhook route (R-L3) | Low | Trivial | Framework `Throttle` middleware. |
| 9 | Percent-encode Stripe ids in URLs (R-L4) | Low | Low | Or validate ids against Stripe's shape. |
| 10 | Wrap `update_customer`/`get_invoice`, payment-mode Checkout (A-L3) | Low — API completeness | Low | Client escape hatch exists today. |

---

## Open questions

1. **Empty webhook secret (R-H1):** fail closed with a 500 when `STRIPE_WEBHOOK_SECRET` is empty (the behaviour the README already claims), or keep accepting? The fix is one check — but it changes behaviour for any app currently running without a secret, so it needs the user's word.
2. **Webhook dedup: DB store or cache? (R-M1/R-M2/R-M3):** implement the durable DB event store from `design-cashier-idempotency.md` (which answers its own 6 questions — default on/off, DB dependency acceptable, table name, payload storage, retention, duplicate observability — all still open), or keep the cache dedup and document loudly that it requires a durable shared cache store (`database`/`redis`, never `memory`/`discard`)? The two cannot both be the default.
3. **Idempotency keys on Stripe POSTs (A-M3):** generate a fresh key per call (a UUID per `create_subscription` etc.), accept a caller-supplied key, or leave it (upstream parity)? A generated key only helps if the *same* call is retried with the *same* key, so the API shape matters.
4. **`metadata` on models (A-M1):** add `metadata` to Customer/Subscription/Invoice (as `HashMap<String, String>`, `serde_json::Value`, or a flattened map)? And should `Billable` gain `subscribed()`/`subscription()` helpers like upstream Cashier?
5. **Unknown enum values (A-M2):** add a catch-all variant (e.g. `SubscriptionStatus::Unknown`) so a new Stripe status parses instead of 500ing, or keep failing closed and let Stripe retry? The catch-all changes `active()`/status-helper semantics for unknown values.
6. **Audit logging (A-L6):** which log facade, and what is logged for webhook receipt / verification failure / duplicate drop / dispatch failure? (Must exclude secrets and full payloads by construction.)
7. **Testbed verification:** the QA M8 repro (mock sender, two deliveries) was against the pre-dedup code and the testbed uses `CACHE_STORE=database`. Should Step C re-run that repro against the current code to confirm the dedup works end to end on the database driver, including the restart case?

---

## Blocked / not run

- **No Tier 3 sandbox tests were run.** Four live proofs *were* run as a temporary test file (`tests/proof_tmp.rs`): the empty-secret forgery (R-H1, unit + HTTP), the unknown-status parse failure (A-M2), the no-id dedup bypass (R-L1), and the per-application dedup visibility (R-M1). All four passed, proving the findings; the file was deleted afterwards and the working tree is clean. A process-crash repro for the claim/dispatch window (R-M2) was not run — the mechanism is evident from the code, and killing a process mid-request was not proportionate for a Medium.
- **Three items marked unverified:** whether the framework HTTP client has a default timeout (not found in the client source read — the client exposes opt-in `.timeout()`/`.retry()`; the default was not established); whether `request.header()` is case-insensitive (the test proves the exact-case path only); and the `failover` cache driver's `add` behaviour (delegates to its primary; not read in detail).
- **A fresh `cargo audit` could not run** (registry unreachable from this VM); the dependency verdict rests on the recorded workspace audit plus the `cargo tree` output.
- **Real Stripe calls are unproven** (QA §3, still true): `StripeClient` hardcodes `https://api.stripe.com/v1` with no base-URL override, so the API surface cannot be exercised against any Stripe-compatible endpoint, mock or real. Nothing else blocked the audit: all crate files, the design proposal, QA/FIX reports, and the framework sources for `cache::add` (all drivers), `event::fake()`, the HTTP client, and `hmac` key handling were read; the full test suite (17 tests) plus clippy and fmt were run green (see header).
