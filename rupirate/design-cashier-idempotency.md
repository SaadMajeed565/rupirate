# Design proposal: Cashier webhook idempotency (M8)

**Status:** Proposal only — no code changed. Written for a user decision before implementation.
**QA finding:** M8, `QA-REPORT.md` §2 — "Cashier webhook replay / no idempotency — CONFIRMED LIVE, NOT FIXED (design decision needed)."
**Packages:** `rupirate-cashier` (`src/webhook.rs`, `src/cashier.rs`, `src/http.rs`, `src/config.rs`, `src/provider.rs`).

## 1. The problem, as confirmed by QA

Sending the same Stripe event id `evt_test123` twice via the mock sender
(`rupirate-testbed/services/mock-stripe-webhook.py`, signed with the fake
secret `whsec_testbed123`) produced **two `200 Received` responses and two
listener firings** ("invoice paid" logged twice). There is no dedup by event
id anywhere in the package.

What is *not* broken: signature verification is sound — constant-time
comparison, 300 s tolerance, future timestamps rejected
(`src/webhook.rs::verify_signature`). This proposal does not touch it.

Current receive path (`src/cashier.rs::handle_webhook`, called by
`src/http.rs::stripe_webhook` for `POST /stripe/webhook`):

1. `verify_and_parse(payload, signature, secret, tolerance)` — verify, then parse.
2. `laravel::event::dispatch(WebhookReceived { event })` — listener runs.
3. Return `200 "Received"`.

There is no step that records *which* event ids have been seen. Stripe
retries any non-2xx delivery with exponential back-off for up to ~3 days,
and legitimately re-sends events; a slow listener, a deploy mid-delivery, or
a Stripe retry therefore double-fires every listener side effect (granting
access twice, emailing twice, crediting twice — whatever the app's listener
does).

A second, structural fact drives this design: **cashier currently has no
database at all.** It ships no migrations, no `database` feature in
`Cargo.toml`, and keeps no local tables — "Stripe is the source of truth"
(`src/lib.rs`). A durable event store is therefore a *new* dependency
surface for this crate, not an incremental table. That is the main thing
this proposal asks the user to approve.

## 2. Core design choice

**A durable, database-backed processed-event store, claimed atomically by
inserting the Stripe event id as the primary key *before* dispatching, with
a pluggable store trait so apps that cannot add a table can substitute a
different backend (and tests can use an in-memory one).**

Concretely, the receive path becomes:

```
verify signature  →  extract envelope id  →  claim id in store
    →  duplicate? return 200, dispatch nothing
    →  parse + dispatch WebhookReceived
    →  mark processed (or failed, on listener error)
```

Three properties this choice buys, and one it deliberately does *not* buy:

- **Durable across restarts and deploys.** An in-memory `HashSet` of seen
  ids would fix the QA repro and nothing else: the first restart after a
  Stripe retry re-fires everything. Dedup state must live in the same
  database as the app's billing data.
- **Atomic claim, no check-then-insert race.** The claim is a single
  `INSERT` whose primary-key uniqueness *is* the dedup decision. Two
  concurrent deliveries of the same id cannot both win: one insert
  succeeds, the other violates the key. A "check if seen, then insert"
  sequence has a race window between the check and the insert and is
  rejected.
- **Verification before recording.** The claim happens only *after*
  signature verification. Recording unverified ids would let anyone who
  can POST to the endpoint poison the store with fake ids and block the
  real event when Stripe later delivers it — a trivial DoS.
- **What it does not buy: exactly-once listener side effects.** The store
  dedups *transport-level* replays (Stripe sending the same event twice).
  It cannot make a listener's own business effect atomic with the marking
  step, because listeners run outside any transaction the webhook handler
  controls (see §5). Listeners must still be idempotent for their own
  effects (e.g. keyed on `invoice.id` / `subscription.id`). This proposal
  shrinks the duplicate window from "every Stripe retry" to "only a crash
  in the seconds between dispatch and marking" — it does not close it to
  zero, and the README must say so.

### Why not the alternatives

| Alternative | Why not (as the default) |
|---|---|
| In-memory seen-set | Lost on restart; useless against Stripe's multi-day retries. Kept only as the test/dev store (see §6). |
| Ask Stripe whether the event was already handled (fetch `GET /v1/events/{id}`) | An extra API call per webhook, still racy, and tells you nothing about whether *this app* handled it. |
| Dedup inside each listener | Pushes a correctness burden onto every app; the package already owns the receive path, so it should own dedup. |
| Cache/Redis store as default | Adds a second infrastructure dependency and a second failure mode; the app already has a database (cashier's other data lives in Stripe, but the app has one). Offered as a *future* store implementation behind the trait, not the default. |

## 3. The event store

### 3.1 Table and schema

New migration, following the passport crates' schema-builder style
(`pub async fn migrate(tx: &mut AnyTransaction<'_>)`, forward-only):

```rust
// database/migrations/2026_12_03_000001_create_cashier_webhook_events_table.rs
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("cashier_webhook_events", |table| {
            // The Stripe event id, e.g. `evt_1ABC...`. The dedup key:
            // the primary key makes the claim insert atomic.
            table.string("id").primary();
            // Event type, e.g. `invoice.paid` — for listing/debugging.
            table.string("event_type");
            // The id of the object the event carries (`in_...`, `sub_...`),
            // when the payload has one — for correlating with billing rows.
            table.string("object_id").nullable();
            // `processing` | `processed` | `failed`.
            table.string("status");
            // Unix seconds, when the event was first received.
            table.big_integer("received_at");
            // Unix seconds, when the listener finished (NULL until then).
            table.big_integer("processed_at").nullable();
            // Delivery attempts for this event id.
            table.big_integer("attempts").default(0);
            // Last listener/parse error, when status is `failed`.
            table.text("error").nullable();
            // The raw webhook payload, as received (JSON text).
            table.text("payload").nullable();
            table.timestamps();
        })
        .await
}
```

Notes on the columns:

- **`id` is the Stripe event id, not an auto-increment.** This is the whole
  mechanism: the database's uniqueness constraint is the lock.
- **`payload` is stored.** It is what lets an operator answer "what did
  Stripe actually send?" after a dispute, and what a future manual-replay
  command would re-dispatch. Cost: the payload contains customer PII
  (emails, names — cf. QA finding M12/L4 on PII in logs and backups).
  The table must be treated as sensitive as the rest of the database, and
  it is deleted by the retention purge (§3.3). If the user does not want
  payloads stored, this column is dropped and the `payload` config (§6)
  goes away — see open question Q4.
- **`object_id`** is extracted from `data.object.id` when present; it is
  informational only, never part of the dedup key. Two different events
  about the same invoice are *not* duplicates of each other.
- **No `livemode` column** in the first version: test-mode and live-mode
  event ids come from different Stripe accounts/endpoints in practice, and
  the webhook secret already separates them (a test secret cannot verify a
  live event). If one endpoint ever serves both modes, add it then.
- **Timestamps:** `received_at`/`processed_at` are Unix seconds, matching
  the rest of the workspace (passport stores `expires_at` the same way).

### 3.2 Dedup algorithm (receive path)

In `Cashier::handle_webhook`, after verification, before parsing:

```
1. event_id = payload["id"]                     // missing/empty id -> 400, never recorded
2. outcome = store.claim(event_id, event_type, object_id, payload)
   - INSERT (id, ..., status='processing', received_at=now, attempts=1)
   - on success        -> this delivery owns the event; continue to step 3
   - on unique-key conflict -> duplicate; go to step 2b
   - on any other error     -> store failure; see §5
   2b. row = store.find(event_id)
       - status == 'processed'                    -> return 200, dispatch nothing
       - status == 'failed'                       -> reclaim (status='processing',
                                                      attempts+=1) and continue to step 3
       - status == 'processing' AND fresh
             (received_at within the claim lease, §3.4)
                                                  -> return 200, dispatch nothing
                                                      (the first delivery is in flight)
       - status == 'processing' AND stale (older than lease)
                                                  -> reclaim and continue to step 3
                                                      (the first delivery crashed)
3. event = parse(payload); dispatch WebhookReceived
4. on dispatch Ok  -> store.mark_processed(event_id) ; return 200 "Received"
   on dispatch Err -> store.mark_failed(event_id, error); return 500
                                                      (so Stripe retries)
```

Why the "insert, then on error re-read the row" shape instead of matching
on the error type: the framework's query-builder error taxonomy for
unique-constraint violations across SQLite / Postgres / MySQL is not yet
established for this crate (verification item V3). Re-reading the row makes
the duplicate decision depend only on "does the row exist", which works on
every driver. The cost is one extra `SELECT` on the duplicate path only —
the common path is a single `INSERT`.

Why `failed` rows are re-processed on redelivery instead of being dropped:
a listener failure is usually transient (downstream DB hiccup, deploy).
Stripe will redeliver anyway; treating `failed` as "try again" aligns the
store with Stripe's retry loop instead of fighting it. A permanently
failing event is retried until Stripe gives up (~3 days) and then sits in
`failed` for inspection — it is never silently dropped.

Why a `processing` row is returned as 200 while fresh: the first delivery
is actively running the listener. Answering 200 tells Stripe "delivered";
the in-flight attempt will finish and mark the row. Answering 500 instead
would make Stripe redeliver *while the first attempt is still running*,
which is exactly the duplicate the store exists to prevent.

### 3.3 Retention / expiry

- Stripe redelivers for up to ~3 days, so retention must comfortably
  exceed that. **Default: 30 days** (`CASHIER_WEBHOOK_EVENT_RETENTION_DAYS`,
  default `30`).
- A `cashier:purge-webhooks` console command (mirroring
  `passport:purge`) deletes `processed` and `failed` rows older than the
  retention window. It never deletes `processing` rows — a stale
  `processing` row is evidence of a crashed delivery, not garbage; the
  lease mechanism (§3.4) handles those.
- Storage estimate: one row per webhook event. Even a busy billing
  account (thousands of events/day) is tens of thousands of rows a month
  plus payload text — negligible next to the app database, and bounded by
  the purge.
- Retention is a *policy*, not a correctness requirement after day 3: once
  Stripe stops retrying an event, its id can never legitimately arrive
  again (except a manual replay, which the operator does knowingly). The
  30-day default is for audit/debugging, not for correctness.

### 3.4 The claim lease (crashed deliveries)

A row can sit in `processing` forever if the process dies between the
claim insert and the mark step. The lease bounds that:

- **Lease: 5 minutes** (`CASHIER_WEBHOOK_CLAIM_LEASE_SECONDS`, default
  `300`). A `processing` row older than the lease is treated as abandoned
  and may be reclaimed by a redelivery.
- The lease must exceed any legitimate listener run. Listeners are
  expected to be fast (log, update a row, enqueue a job); 5 minutes is
  generous. If an app's listener legitimately runs longer than the lease,
  a Stripe redelivery inside that window would reclaim the event and
  double-fire — the same residual risk as §2, and another reason listeners
  should do slow work via queued jobs, not inline.
- Reclaiming is itself a conditional update
  (`SET status='processing', received_at=now, attempts+=1
    WHERE id=? AND status='processing' AND received_at <= now-lease`)
  so two concurrent reclaimers cannot both win.

## 4. Ordering, replay, and out-of-scope behaviour

- **Same event id, different payload.** Stripe event ids are unique per
  event; a second delivery with the same id and a different body should
  not happen. If it does, the id wins: the second delivery is a duplicate
  and is dropped, and a warning is logged (id, both `event_type` values).
  The store never compares payloads.
- **Replay semantics.** A redelivery of an already-`processed` event
  returns `200 "Received"` with the *same body* as the first delivery, and
  dispatches nothing. Stripe cannot distinguish a replay from a first
  delivery, which is the point: from Stripe's side the endpoint behaves
  identically, and from the app's side the listener ran exactly once.
- **Out-of-order delivery of *different* events is out of scope.** Stripe
  does not guarantee ordering across event types (e.g.
  `subscription.updated` can arrive before `subscription.created`).
  Dedup by id does not solve that, and this proposal does not try to —
  listeners that care about ordering must handle it (e.g. fetch current
  state from Stripe). Flagging it here so it is not mistaken for a
  promise.
- **Manual replay.** Out of scope for v1, but the stored payload makes it
  a small follow-up: a `cashier:webhook-replay <event-id>` command that
  re-dispatches a stored payload. Not designed here.

## 5. Failure modes

| Failure | Behaviour | Rationale |
|---|---|---|
| Store unavailable at claim time (DB down, table missing) | **Fail closed: return 500**, dispatch nothing. Stripe retries later. | Fail-open (process without dedup) would silently re-introduce double-firing exactly when the system is already degraded. A missing table produces a 500 whose message names the fix (`run migrate`) instead of a bare DB error. |
| Store unavailable at mark time (dispatch already ran) | Log an error; still return 200. | The listener already ran; returning 500 would make Stripe redeliver and the redelivery would re-fire the listener (the row was never marked). Returning 200 accepts the small risk that a *later* genuine Stripe retry is treated as new — bounded by the `processing` lease. |
| Listener (dispatch) fails | Mark `failed` with the error text, return 500. | Stripe retries; the retry reclaims the `failed` row (§3.2). |
| Payload has no `id`, or `id` is not a string | Return 400, record nothing. | An event without an id cannot be deduped and cannot be a real Stripe event; recording it would poison the store under a garbage key. |
| Payload unparseable *after* a successful claim | Mark `failed`, return 400. | The claim is already recorded, so redeliveries of the same id hit the `failed` path and fail the same way until Stripe gives up — no infinite fast loop, no silent drop. |
| Process crashes between claim and mark | Row stays `processing`; redelivery after the 5-minute lease reclaims it. | Bounded by the lease (§3.4). |
| Two deliveries race (same id, same millisecond) | One insert wins; the loser reads the row and follows the `processing` path (§3.2). | The primary key is the lock; no application-level locking is needed. |
| Clock skew | Only `received_at` ordering is affected (lease freshness). All timestamps are server-side `now`, never Stripe's. | No dependence on the Stripe timestamp for dedup. |

Residual risk, stated plainly: **at-least-once delivery to listeners,
not exactly-once.** A crash in the window between "listener finished" and
"row marked processed" means the next Stripe redelivery re-fires the
listener. The store removes the common case (every Stripe retry); it
cannot remove the crash window, because the listener's side effects and
the mark step are not in one transaction — listeners run via
`laravel::event::dispatch`, outside the handler's control, and may write
to other systems entirely. The README must tell app authors to keep
listeners idempotent (key side effects on `invoice.id` /
`subscription.id` / `customer.id`, or enqueue a job keyed the same way).

## 6. API change surface

### New config (`CashierConfig`, `src/config.rs`)

| Key | Env | Default | Meaning |
|---|---|---|---|
| `webhook_idempotency` | `CASHIER_WEBHOOK_IDEMPOTENCY` | `true` | Enable the event store. `false` restores today's behaviour (no dedup) for apps that cannot migrate yet. |
| `webhook_event_retention_days` | `CASHIER_WEBHOOK_EVENT_RETENTION_DAYS` | `30` | How long processed/failed rows are kept. |
| `webhook_claim_lease_seconds` | `CASHIER_WEBHOOK_CLAIM_LEASE_SECONDS` | `300` | How long a `processing` claim is honoured before it may be reclaimed. |
| `webhook_store_payload` | `CASHIER_WEBHOOK_STORE_PAYLOAD` | `true` | Store the raw payload in the event row (see Q4). |

### New types (proposed, `src/webhook.rs` / new `src/webhook_events.rs`)

- `WebhookEventStore` trait — the seam everything hangs off:
  `claim(event_id, event_type, object_id, payload) -> ClaimOutcome`,
  `find(event_id)`, `mark_processed(event_id)`,
  `mark_failed(event_id, error)`, `purge_older_than(days) -> u64`.
  `ClaimOutcome` is `Claimed | Duplicate(StoredWebhookEvent)`.
- `DbWebhookEventStore` — the default implementation, over
  `laravel::db`. Requires the crate to gain the `database` feature and
  ship the migration in §3.1 (registered from the provider, like
  passport's `app.migrations().add(...)`).
- `InMemoryWebhookEventStore` — a `RwLock<HashMap>` implementation for
  tests and for apps without a database. Documented as **not safe for
  production** (lost on restart, per-process only).
- `StoredWebhookEvent` — a read model of one row (id, type, object id,
  status, received/processed at, attempts, error). Returned by lookups;
  never carries the Stripe secret.
- `Cashier::with_event_store(store)` / `Cashier::from_config` wires the
  DB store by default; `Cashier::webhook_event(event_id)` lookup for
  operators/debugging.

### Changed behaviour

- `Cashier::handle_webhook` gains the claim/dispatch/mark sequence (§3.2).
  Its signature is unchanged; its *contract* changes (second delivery of
  an id is a no-op 200). `WebhookReceived` itself is unchanged — a
  duplicate never produces one, so no `replayed: bool` flag is needed on
  the event.
- `WebhookEvent::from_json` needs the envelope id: today it reads only
  `type` and `data.object` and drops `id`. The handler must extract
  `payload["id"]` (and `data.object.id`) before parsing. Whether that
  becomes a `WebhookEvent::id()` accessor or stays handler-local is an
  implementation detail; the id must not be lost.
- New command `cashier:purge-webhooks` — delete processed/failed rows
  older than retention; prints how many rows were removed (mirrors
  `passport:purge`). `cashier:info` gains one line: idempotency on/off
  and the store in use.
- Provider: registers the migration. **This is a breaking change in one
  narrow sense:** apps that upgrade with idempotency on (the default)
  must run `migrate` before the webhook endpoint works; until they do,
  every webhook returns 500 (fail closed, §5) instead of processing
  without dedup. The alternative — default off until migrated — is open
  question Q1.

### What does not change

- Signature verification, tolerance, `verify_signature` /
  `verify_and_parse` public API, the `POST /stripe/webhook` route, the
  `WebhookReceived` event shape, and every non-webhook `Cashier` method.
- No change to `StripeClient` (which hardcodes `api.stripe.com` — QA §3
  notes real Stripe calls are unproven; unrelated to this proposal).

## 7. Verification plan (existing test setup)

The existing mock-Stripe-sender setup is sufficient, with small additions:

**Testbed (live, `rupirate-testbed/`):**

1. Start the testbed with the migration applied. Run the mock sender
   twice, unchanged:
   `python3 services/mock-stripe-webhook.py invoice.paid` —
   the script already sends a fixed id `evt_test123` with the fake secret
   `whsec_testbed123`.
   Assert: first POST → `200 Received` and exactly one
   `stripe webhook: invoice paid` line in the server log
   (`src/listeners/mod.rs::log_stripe_webhook`); second POST → `200
   Received` and **no** second log line; one row in
   `cashier_webhook_events` with `status='processed'`.
2. Concurrency: fire the same event from two processes at once (e.g.
   `xargs -P2`); assert exactly one listener log line.
3. Store-down: drop/rename the table, POST once; assert 500 and no
   listener line; restore the table, POST again; assert 200 and one
   listener line (the Stripe-retry simulation).
4. Retention: insert a backdated `processed` row, run
   `cashier:purge-webhooks`, assert it is gone and a fresh row survives.
5. Regression: the pre-existing unit tests in `src/webhook.rs`
   (signature verify / stale timestamp / parse) must pass unchanged.

**Package tests (`rupirate-cashier/tests/package.rs`, sqlite via
`refresh_database` like the passport suite):**

- In-memory store: same payload twice → second `handle_webhook` returns
  Ok and the listener count stays 1.
- DB store: same as above against the real migration; a `failed` row is
  re-processed on redelivery; a stale `processing` row is reclaimed.
- A test that posts to `POST /stripe/webhook` twice over HTTP with the
  existing `sign()` helper (fake secret `whsec_test`).

**Verification items for the implementer (unknowns, not assumptions):**

- V1: `db::table(...).insert(...)` error shape on unique-key violation
  for SQLite/Postgres/MySQL — the design avoids depending on it (§3.2),
  but the implementer must confirm the insert actually errors (rather
  than silently succeeding) on conflict.
- V2: `update()` returning affected-row counts (used for reclaim) — the
  passport crate already relies on this (`revoke_token` checks
  `revoked == 0`), so it is established for the query builder.
- V3: whether the framework's `db::transaction` is needed anywhere in
  this design — proposed answer is no (claim is a single insert; dispatch
  must not be inside a transaction, see §5); confirm during
  implementation.

## 8. Open questions for the user

1. **Default on or off?** Idempotency defaults to `true` above, which
   means apps upgrading without running `migrate` get 500s on every
   webhook until they migrate (fail closed). Is that acceptable, or
   should the default be `false` (opt-in) until the migration story is
   proven, with a loud log warning when it is off?
2. **Is a database dependency acceptable for cashier at all?** Cashier
   today has no DB. The alternative is an in-memory-only store (no new
   dependency, but dedup dies on every restart — arguably worse than no
   dedup, because it looks safe and is not). If a DB is unacceptable,
   should cashier instead *require the app* to supply a store
   implementation (trait-only, no built-in DB store)?
3. **Table name:** `cashier_webhook_events` (package-namespaced, matches
   `oauth_*` precedent) or `stripe_webhook_events` (matches the
   provider)? The rename decision (brand pick) will touch this either way.
4. **Store the raw payload?** It enables debugging and a future manual
   replay, but it stores customer PII in a new table (same sensitivity
   class as the sessions-in-backups issue, M12). Keep it (default on),
   store it only when `webhook_store_payload` is true, or drop the column
   entirely?
5. **Retention default:** is 30 days right, or should it match Stripe's
   retry window more tightly (e.g. 7 days) to limit PII retention?
6. **Should a duplicate delivery be observable?** The proposal returns
   200 silently (plus a log line). Should it also dispatch a
   `WebhookDuplicate` framework event or expose a counter, so apps can
   alert on replay storms — or is a log line enough?
