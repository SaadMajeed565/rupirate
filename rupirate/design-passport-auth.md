# Design proposal: Passport auth gaps (M14)

**Status:** IMPLEMENTED — the design below was built with the proposed defaults; see `PASSPORT-COMPLETION-REPORT.md` for the report. The 6 open questions in §10 were resolved with the recommended defaults: Q1 explicit revocation does not cascade, Q2 10 s grace, Q3 a failed exchange does not burn the code, Q4 server-level `off` only (no per-client creation opt-out), Q5 account checks are the app's job, Q6 family revocation defaults to on. Verified in code 2026-12-10 (`family_id`/`replaced_by`, `pkce_mode`, `refresh_reuse_grace_seconds`, `revoke_family`, CAS claims, `Authenticate` middleware on authorize routes). This file is kept as the design record; the code is the source of truth.
**QA finding:** M14, `QA-REPORT.md` §2 — "Passport refresh-token reuse / rotation race / PKCE-optional — CONFIRMED, NOT FIXED (design decisions needed)", plus the documented session-fingerprint gap.
**Packages:** `rupirate-passport` (`src/passport.rs`, `src/http.rs`, `src/models.rs`, `src/config.rs`, `src/provider.rs`, `database/migrations/`).

## 1. The problem, as confirmed by QA

Four gaps, all in the token lifecycle. The pieces that are *not* broken:
client-secret and PKCE comparisons are constant-time (fixed as M3), auth
codes are single-use, refresh tokens rotate, and only token hashes are
stored. The gaps are structural — missing state, missing atomicity, missing
enforcement, missing re-validation:

1. **Refresh-token reuse does not revoke the token family.** There is no
   family id stored anywhere. `refresh()` (`src/passport.rs`) revokes the
   one presented refresh token and its access token, then issues a fresh
   pair. If an attacker steals a refresh token and rotates it first, the
   attacker's new pair stays live forever; the legitimate user's next
   refresh fails with "already used" and nothing revokes the attacker's
   tokens. The compromise is undetectable and unrecoverable except by
   revoking tokens one by one.
2. **Rotation is check-then-update, not atomic.** Both `exchange_code()`
   and `refresh()` do: read the row → check `revoked`/`expires_at` →
   `UPDATE ... SET revoked=true` as a *separate* statement → continue.
   Two concurrent exchanges of the same code (or refresh token) can both
   read `revoked=false` before either update lands, and both succeed —
   two live token pairs from one grant. The same shape exists in
   `issue_token()`: the access-token insert and the refresh-token insert
   are two separate statements with no transaction, so a crash between
   them leaves an access token with no refresh token.
3. **Public clients may omit PKCE entirely.** `create_auth_code()` stores
   whatever challenge it is given, including none; `exchange_code()` only
   checks a verifier *if* a challenge was stored. A public client (no
   secret) that starts an authorization request without `code_challenge`
   gets a code that anyone who intercepts it can exchange — the
   authorization-code interception attack PKCE exists to prevent (RFC
   7636). Confidential clients are less exposed (the secret authenticates
   the exchange), but the same omission is currently allowed for them.
4. **The authorize screen does not re-validate the session fingerprint.**
   `current_user_id()` (`src/http.rs`) reads `_auth.web` (`{ id,
   fingerprint }`) straight out of the session and trusts `id`. The
   `fingerprint` field is present in the stored value and never compared
   against anything. A session invalidated after login — e.g. by a
   password change, which the framework implements by changing the stored
   password hash so the fingerprint stops matching — can still authorize
   a client until the session itself expires. The README documents this
   and suggests running the `Authenticate` middleware on the authorize
   routes "if that matters to you."

## 2. Core design choice (one sentence per gap)

- **(a) Token families:** add a `family_id` to refresh *and* access tokens;
  a family is born at the authorization-code exchange and survives every
  rotation; **reuse of an already-rotated refresh token revokes the whole
  family** — the standard OAuth 2.0 Security BCP (RFC 6819 §5.2.2.3 /
  draft-ietf-oauth-security-topics) response to token theft.
- **(b) Atomic rotation:** make the "revoke the old grant" step a
  **conditional update whose affected-row count is the decision**
  (`UPDATE ... SET revoked=true WHERE id=? AND revoked=false`, succeed
  only if exactly 1 row changes), and wrap each multi-row exchange in
  `db::transaction` — CAS as the primary mechanism (it works on every
  driver with the query builder as it exists today), the transaction as
  the consistency wrapper.
- **(c) PKCE:** **mandatory S256 for public clients, configurable for
  confidential ones** — enforced at the *authorize* step (fail fast,
  where the client can fix it), not only at the token step.
- **(d) Session fingerprint:** **attach the framework's `Authenticate`
  middleware to the authorize routes in the provider**, so the
  framework's own session validation (which *does* verify the
  fingerprint) runs before passport's handlers ever read the session —
  rather than passport re-implementing fingerprint comparison against a
  user model it does not own.

The unifying principle: **use the database's own atomicity and the
framework's own auth where they already exist, instead of adding
application-level locking or a second copy of session validation.**
Each part below names the security property it guarantees, because that is
what the user is being asked to approve.

## 3. (a) Token families

### 3.1 Schema

Two new columns, plus an index. New forward-only migrations in the
existing style (`2026_12_02_00000N_create_oauth_*_table.rs` precedent;
new files dated for the change, e.g.
`2026_12_03_000005_add_family_id_to_oauth_tokens.rs`):

```rust
// oauth_refresh_tokens: add
table.string("family_id");            // opaque family identifier, NOT a secret
table.string("replaced_by").nullable(); // id (hash) of the refresh token
                                        // that replaced this one, when rotated
table.big_integer("revoked_at").nullable(); // Unix seconds, when revoked

// oauth_access_tokens: add
table.string("family_id");            // the family the token belongs to

// index (both tables): on family_id, for revoke-family + audit queries
```

Why `family_id` on *both* tables: revoking a family must kill the live
access tokens too, and the access-token table is the only place that knows
which access tokens are live. Joining through `oauth_refresh_tokens` via
`access_token_id` would work for the *current* pair only, not for older
pairs whose refresh tokens were already rotated (their rows point at
revoked access tokens). Putting `family_id` on the access token makes
"revoke everything in this family" one conditional update per table.

Why `replaced_by`: it is what makes the reuse grace window (§3.3) and
useful forensics possible — a revoked refresh token points at its
successor, so the server can tell "this token was legitimately rotated
into token X" from "this token was never rotated" (explicit revocation /
logout). It also lets an operator trace a theft: follow `replaced_by`
from the stolen token to the attacker's live pair.

Why `revoked_at`: reuse detection needs to distinguish "revoked 2 seconds
ago by rotation" from "revoked 3 weeks ago by logout". It also drives the
purge change in §3.4. Cheap, and the alternative (inferring from
`updated_at`) is fragile — `timestamps()` exist on these tables, but
`updated_at` changes on any update.

**`family_id` format:** an opaque random string from the same generator
already used for tokens (`laravel::str::random(40)`), stored in plaintext.
It is an identifier, not a credential: knowing a family id lets you name
a family, not use its tokens (tokens are still looked up by their own
hash, and revocation requires no secret because it is a server-side
operation). Do not hash it — it is used as a lookup key in `WHERE`
clauses, and hashing would add nothing.

### 3.2 Lifecycle

- **Birth:** `exchange_code()` creates a new family when it issues the
  first pair. `issue_token()` gains a `family_id` parameter (new families
  generate one; rotations pass the existing one).
- **Rotation:** `refresh()` issues the new pair with the *same*
  `family_id`, sets the old refresh token's `replaced_by` to the new
  refresh token's id, and revokes the old access token — as today, but
  inside the transaction/CAS of §4.
- **Client-credentials and personal-access tokens:** no refresh token, no
  rotation, no theft-by-replay chain. They get a `family_id` anyway (each
  its own single-token family) so that "revoke family" and audit queries
  work uniformly, and so a future refresh-capable grant does not need a
  second migration. Cost: one column write per issuance. Worth it for
  uniformity.
- **Backfill (existing rows):** the migration backfills deterministically
  instead of inventing families. For `oauth_refresh_tokens`, set
  `family_id = access_token_id` — each refresh token is paired with
  exactly one access token, so this seeds one family per existing pair,
  which is the correct semantics (pairs issued before families existed
  never rotated, so each is its own family). For
  `oauth_access_tokens`, set `family_id = id` (each token is its own
  family seed). Then make the columns non-nullable. No per-row random
  generation is needed in the migration, and no existing token is
  invalidated by the upgrade.

### 3.3 Reuse detection — the core rule

In `refresh()`, after the atomic claim (§4) fails because the token is
already `revoked`:

```
presented refresh token is revoked:
  - it has a `replaced_by` successor (it was rotated):
        => REUSE. Revoke the entire family (all access + refresh rows
           with this family_id), return invalid_grant.
           Log a security event (family id, client id, timestamp).
  - it has NO successor (it was explicitly revoked — logout, revoke
    endpoint, admin action):
        => return invalid_grant, do NOT revoke the family.
           (The family may legitimately still be alive: revoking one
           refresh token must not nuke a user's other sessions... see
           open question Q1, because this distinction is a judgement call.)
```

The `replaced_by` distinction is what keeps "user logged out on one
device" from becoming "user logged out everywhere". Without it, any reuse
of any revoked token would nuke the family, and a logout-then-replay
would be indistinguishable from theft. With it, only *rotation* reuse —
the exact signature of a stolen token being exercised after the victim
already rotated it — triggers family revocation.

**Grace window (legitimate retries).** Strict reuse-revokes-family breaks
a legitimate client that retries a refresh after a network timeout: the
client never received the first response, retries with the old token, and
gets its whole family revoked. The standard answer is a short grace
window:

- If the presented token was rotated within the last **N seconds**
  (config `refresh_reuse_grace_seconds`, default **10**), return the
  *already-issued* pair (look it up via `replaced_by`) instead of
  revoking anything. The refresh becomes idempotent inside the window.
- Reuse after the window → family revocation, as above.

The grace window is the one place this design knowingly *weakens* the
strict rule, and it does so in a bounded, visible way: an attacker who
steals a token has at most N seconds after the victim's rotation to use
it without triggering revocation — and using it inside the window only
returns the victim's own new pair to the attacker, which the attacker
could equally have obtained by... nothing else; be honest here: inside
the window the attacker *does* get a live pair. The mitigation is that
N is small (10 s), the window only applies to the *immediately previous*
token (not any old token), and the reuse is still logged. If the user
prefers zero window, set the default to 0 (strict mode) — open question
Q2.

**Security properties guaranteed by (a):**

- *Theft detection:* a stolen refresh token exercised after the victim
  rotates it is detected on first reuse, not silently tolerated.
- *Theft containment:* detection revokes every live token in the family
  — the attacker's rotated pair included — so the compromise ends at the
  first reuse instead of persisting for the refresh token's full lifetime
  (14 days by default).
- *No false positives from logout:* explicit revocation does not cascade
  (by the `replaced_by` rule), and in-window retries do not cascade (by
  the grace rule).

### 3.4 Interaction with `purge_expired` — a trap

Today `purge_expired()` deletes *all* revoked refresh-token rows. That
would delete the reuse tripwire: once the revoked row is gone, a stolen
token's reuse looks like "unknown token" and no family revocation
happens. The purge must change:

- Delete revoked refresh rows **only when their `expires_at` has passed**
  (a revoked token can only be reused while it is unexpired anyway — its
  expiry is the natural end of the detection window).
- Never delete a revoked row that still has a live family behind it
  (i.e. keep it while any row in its family is unexpired).
- Access-token purge is unchanged (access tokens are not reuse tripwires).

Net effect: revoked refresh rows live at most until their own expiry
(14 days by default), which is also the maximum detection window. This
is a retention cost worth naming: the table keeps dead rows longer than
today. The purge command's output should report the count.

## 4. (b) Atomic rotation

### 4.1 What the framework gives us

From the framework reference (`REFERENCE.md`, §Transactions):

- `db::transaction(async |tx| { ... })` — commits on `Ok`, rolls back on
  error; nested calls create savepoints.
- `db::transaction_with_attempts(n, ...)` — retries deadlocks / lock-wait
  timeouts (MySQL/SQLite); the closure must be side-effect-free on retry.
- `db::after_commit` — work that runs only after commit (events
  dispatched inside a transaction already wait for commit).

And from passport's own code, an established fact: the query builder's
`update()` returns the **affected-row count** (`revoke_token` already
branches on `revoked == 0`). That is the primitive the CAS is built on —
no new framework API is needed.

### 4.2 The mechanism: CAS first, transaction second

**Step 1 — the atomic claim (the race fix).** Replace the read-then-update
with a single conditional update, and let the affected-row count decide:

```text
-- auth code exchange:
UPDATE oauth_auth_codes
   SET revoked = true
 WHERE id = ? AND revoked = false AND expires_at > now
-- affected == 1  -> this exchange owns the code; continue
-- affected == 0  -> code already used / expired / unknown; invalid_grant

-- refresh rotation:
UPDATE oauth_refresh_tokens
   SET revoked = true
 WHERE id = ? AND revoked = false AND (expires_at IS NULL OR expires_at > now)
-- affected == 1  -> this refresh owns the token; continue
-- affected == 0  -> already used / expired; go to the reuse-detection
--                    path of §3.3 (read the row to see why)
```

Two concurrent exchanges cannot both get `affected == 1`: the database
serialises the two updates on the same row, and the loser's predicate
(`revoked = false`) no longer matches. This works identically on SQLite,
Postgres, and MySQL, because it relies only on row-level write
serialisation, which every driver provides. It also fixes the race
*without* requiring `SELECT ... FOR UPDATE`, which the query builder
does not currently expose (verification item V2 — if it does exist, it is
a belt-and-braces addition inside the transaction, not the primary
mechanism).

**Step 2 — the transaction (the consistency fix).** Each exchange runs
inside `db::transaction`:

- `exchange_code()`: claim code (CAS) → read code row → validate
  client/redirect/PKCE → `issue_token()` (access + refresh inserts) →
  commit. Any failure rolls everything back, including the claim — a
  failed exchange must not burn a code that was never used. (Note the
  deliberate change from today: today the code is revoked *before*
  validation, so a failed exchange burns the code. Under the transaction,
  a validation failure rolls the claim back and the code stays usable.
  That is correct — the code was never successfully exchanged — but it
  changes the "revoke whether the exchange succeeds or not" behaviour
  the README currently promises. The README must be updated, and the
  user should confirm: see Q3. The replay protection is preserved by
  the CAS, not by the burn-on-failure.)
- `refresh()`: claim refresh token (CAS) → read access token → validate
  client → revoke old access token → `issue_token()` with the same
  `family_id` → set `replaced_by` on the old refresh row → commit.
- `issue_token()` itself: the access-token insert and the refresh-token
  insert happen in the *caller's* transaction (or a transaction of their
  own when called standalone, e.g. client-credentials/personal tokens),
  so a crash can no longer leave an access token with no refresh token.

**Step 3 — lock-wait retries.** Wrap the transaction in
`db::transaction_with_attempts(3, ...)` for the Postgres/MySQL case,
where two concurrent rotations can deadlock or hit lock-wait timeouts
instead of cleanly serialising. The closure must contain no
non-repeatable side effects: token *strings* are generated inside the
closure, so a retried attempt generates fresh strings — that is safe
(the abandoned attempt's strings are never returned), but the
implementer must generate them inside the closure, not before it.
SQLite's single-writer model makes this mostly moot there, but the code
is driver-uniform.

**What is deliberately not proposed:** a distributed lock
(`cache::lock`) around the exchange. It would work, but it adds a
cache-store dependency to an auth-critical path, has failure modes of
its own (lock expiry mid-exchange, lock holder crash), and is strictly
weaker than the CAS, which the database already provides. If the CAS
proves unworkable on some driver, the lock is the fallback — not the
plan.

**Security properties guaranteed by (b):**

- *Single use, enforced by the database:* one authorization code yields
  at most one token pair; one refresh token yields at most one successor
  pair — even under concurrent double-exchange.
- *No partial pairs:* a token pair is all-or-nothing; a crash cannot
  leave an access token without its refresh token, or a revoked old
  token without a new pair.

### 4.3 What about `validate_token` / `revoke_token`?

`validate_token()` is a read plus expiry/revocation checks — no write,
no race. `revoke_token()` already uses the affected-row count
(`revoked == 0 → false`); it should additionally revoke by family when
asked (new `revoke_family()`, §6), but its existing single-pair path
needs no atomicity change.

## 5. (c) PKCE for public clients

### 5.1 The rule

| Client type | Authorize step | Token step |
|---|---|---|
| **Public** (no secret) | `code_challenge` **required**; `code_challenge_method` must be `S256` (absent defaults to `S256`, as today); `plain` rejected | Verifier required and checked, as today |
| **Confidential** (has secret) | PKCE optional by default; required when `pkce_mode = all` | Verifier checked whenever a challenge was stored, as today |

Enforcement point matters: rejecting at the **authorize step** (400
`invalid_request`, with `error_description` naming PKCE) instead of only
at the token step means a misconfigured client finds out immediately,
in the user's browser, instead of after the user has approved access and
the exchange fails. The token step keeps its check as the backstop —
never remove a check from the token endpoint because the authorize
endpoint also has one.

`plain` is rejected for public clients when PKCE is required, because
`plain` provides no protection against an attacker who can read the
authorize URL (e.g. from browser history, logs, or a malicious app
registering the same custom scheme) — the verifier *is* the challenge,
so interception of the code gives the attacker the verifier too. `S256`
is the only method that binds the code to a secret the interceptor never
sees. Confidential clients in lenient mode may still use `plain` for
back-compat; that is documented as deprecated.

### 5.2 Migration path for existing clients

This is a breaking change for any existing public client that omits
PKCE, so it needs a path, not just a flag day:

1. **Server default (config):** new `pkce_mode` (`PASSPORT_PKCE_MODE`,
   values `public` | `all` | `off`, default **`public`**). `off` restores
   today's behaviour for apps that need a transition window; it must be
   a conscious choice, and the README must say it leaves public clients
   exposed to code interception.
2. **Per-client override:** new nullable column `oauth_clients.pkce_required`
   (`NULL` = follow the server default; `true`/`false` = override).
   New public clients are created with `pkce_required = true`
   (explicit, not null) so their requirement survives a later server
   default change. Existing rows backfill to `NULL` (follow the server
   default) — so the upgrade flips existing public clients to
   PKCE-required at the same time as the server default does, unless
   the operator sets `pkce_mode = off` first.
3. **Recommended rollout for an app with existing public clients:**
   deploy with `pkce_mode = off` + a log warning on every PKCE-less
   authorize request naming the client; contact/upgrade those clients;
   then flip to `public`. The log line is the migration tool — without
   it, the operator cannot find the affected clients.
4. **Client creation API:** `create_public_client()` creates a
   PKCE-required client by default; add an explicit parameter or a
   separate method only if the user wants an escape hatch at creation
   time (see Q4). The `passport:client` command gains no new flag in v1
   — it creates confidential clients, which are unaffected by default.

### 5.3 Security property guaranteed by (c)

- *Code interception is useless without the verifier:* for public
  clients, a stolen authorization code cannot be exchanged by anyone
  except the party that holds the original `code_verifier`, which never
  travels in the authorize URL or the redirect. This is the whole of
  PKCE's guarantee, and it only holds if the challenge is mandatory —
  optional PKCE is no PKCE for the clients that need it most.

## 6. (d) Session-fingerprint re-validation on the authorize screen

### 6.1 Why passport cannot do this alone

The fingerprint is a signed function of the user's **current password
hash**, computed and verified by the framework's `SessionAuthentication`
guard. Passport is deliberately model-agnostic: it never names the app's
user model, never sees a password hash, and has no hasher. It therefore
cannot recompute the expected fingerprint itself. Any design in which
passport re-implements fingerprint comparison would need the app to hand
it the user model and hasher — a new coupling, a new API, and a second
implementation of a security check the framework already owns. Rejected.

### 6.2 The design: let the framework validate, before passport reads

**Attach the framework's `Authenticate` middleware to the authorize
routes in the provider** (`src/provider.rs`, where the routes are
registered today):

```text
GET  {prefix}/authorize  — web group + Authenticate middleware
POST {prefix}/authorize  — web group + Authenticate middleware
```

The `Authenticate` middleware (framework reference, §Auth) verifies the
session — including the fingerprint — on every request, redirects guests
to the login page, and returns 401 for JSON-expecting requests. With it
in place, by the time `authorize_get` / `authorize_post` run,
`current_user_id()` is reading a session the framework has *just*
validated, and the gap closes: a password change invalidates the session
at the next authorize request, exactly as it does at the next request to
any other protected route.

Consequences to accept:

- **POST loses its form on a fingerprint mismatch.** A user who changed
  their password in another tab and then submits the authorize form is
  redirected to login; after login they must start the authorization
  over (the client re-issues the authorize request). This is the same
  behaviour as any protected form in the framework, and it is the
  correct failure mode — silently re-authorizing on a dead session
  would be worse. (A future improvement could stash the pending
  authorize request in the session before redirecting; not designed
  here.)
- **Apps that register routes themselves are unaffected by the provider
  change.** When `routes = false`, the app owns the routes and must add
  the middleware itself. The README must carry this as a requirement,
  not a suggestion, and the provider change must be mirrored in the
  README's manual-registration example.
- **`current_user_id()` stays as the reader, not the validator.** Its
  doc comment must stop implying the session is trusted and instead say
  the caller (middleware) guarantees validity. The existing test helper
  (`login_session()` in `tests/package.rs`, which seeds `_auth.web`
  directly with a fake fingerprint) keeps working — but a *new* test
  must exercise the real path (see §7).

**Verification item V3:** confirm the routing API available inside a
provider's `register` supports attaching middleware to individual routes
registered there (the testbed app's own routes do this; whether a
provider can do the same needs one check during implementation). If it
cannot, the fallback is: the provider *documents* the middleware as
required and the authorize handlers call the framework's auth check via
the request (`request.authenticated()` / `Auth` extractor) — which still
uses the framework's validation rather than a passport re-implementation.
Either way, passport never computes a fingerprint.

### 6.3 What this does not cover

Fingerprint re-validation covers **password-change invalidation** only.
It does not cover "the user's account was deleted or suspended after
login" — that needs an app-level check (the framework's guard loads the
user; whether it rejects a suspended user is the app's policy, not
passport's). Noted so it is not mistaken for a promise. If the user
wants it, it belongs in the app's `Authenticate` middleware or a
`SessionValidator` hook — open question Q5.

### 6.4 Security property guaranteed by (d)

- *An invalidated session cannot authorize:* after a password change
  (or any other event that rotates the password hash), the old session
  fails the framework's fingerprint check at the authorize screen and
  the user is sent to log in again — the same guarantee every other
  authenticated route in the framework already has.

## 7. Schema / migration sketches (all of §3–§5)

One migration file per table change, following the existing naming
(`2026_12_02_000001_create_oauth_clients_table.rs` etc.), each a
`pub async fn migrate(tx: &mut AnyTransaction<'_>)` using the schema
builder. Sketch (column-level; the implementer writes the exact
builder calls):

```text
2026_12_03_000005_add_family_id_to_oauth_refresh_tokens
    oauth_refresh_tokens += family_id: string (backfill = access_token_id,
                                               then NOT NULL)
    oauth_refresh_tokens += replaced_by: string, nullable
    oauth_refresh_tokens += revoked_at: big_integer, nullable
    index on oauth_refresh_tokens (family_id)

2026_12_03_000006_add_family_id_to_oauth_access_tokens
    oauth_access_tokens += family_id: string (backfill = id, then NOT NULL)
    index on oauth_access_tokens (family_id)

2026_12_03_000007_add_pkce_required_to_oauth_clients
    oauth_clients += pkce_required: boolean, nullable
        (NULL = follow server default; new public clients get true)

No migration needed for (b): the CAS is a query change, not a schema change.
No migration needed for (d): middleware attachment is a route change.
```

Backfill note: the two `family_id` backfills must run as data updates
inside the same migration (after adding the column nullable, update,
then set NOT NULL) — the schema builder's `create()`-style API used by
the existing migrations only creates tables, so the implementer must
confirm the builder's alter-table / raw-update path for these
migrations (verification item V1). If the builder cannot express
"add column + backfill + set NOT NULL", the migration uses a raw SQL
statement through the transaction — acceptable, but it must be written
per-driver-safe (SQLite/Postgres/MySQL all support the three steps).

## 8. API change surface

### New config (`PassportConfig`, `src/config.rs`)

| Key | Env | Default | Meaning |
|---|---|---|---|
| `pkce_mode` | `PASSPORT_PKCE_MODE` | `"public"` | `public` = PKCE required for public clients; `all` = required for every client; `off` = today's behaviour (log a warning on PKCE-less authorize). |
| `refresh_reuse_grace_seconds` | `PASSPORT_REFRESH_REUSE_GRACE_SECONDS` | `10` | Seconds after a rotation during which presenting the old refresh token returns the already-issued pair instead of revoking the family. `0` = strict, no grace. |
| `refresh_reuse_revokes_family` | `PASSPORT_REFRESH_REUSE_REVOKES_FAMILY` | `true` | Kill-switch: `false` keeps today's behaviour (reuse is just `invalid_grant`) while families are still recorded, for a cautious rollout. |

### New / changed methods (`Passport`, `src/passport.rs`)

- `revoke_family(family_id) -> Result<u64>` — revoke every access and
  refresh token in the family; returns rows revoked. Used by reuse
  detection and offered to apps (e.g. "log out everywhere" for one
  OAuth client).
- `revoke_all_for_user(user_id)` — convenience over `revoke_family`
  across families (needed for "user deleted / compromised account"
  flows; today the app must enumerate tokens itself).
- `refresh()` — signature unchanged; behaviour changes per §3.3/§4
  (CAS claim, family-preserving rotation, reuse detection).
- `exchange_code()` — signature unchanged; behaviour changes per §4
  (CAS claim inside a transaction; a *failed* exchange no longer burns
  the code — see Q3).
- `issue_token()` — gains a `family_id` parameter (internal; the public
  methods keep their signatures).
- `create_public_client()` — new public clients are recorded
  PKCE-required (§5.2); signature unchanged in v1.
- `Client` gains `pkce_required: Option<bool>` (public field, mirroring
  `has_secret`/`is_confidential()`); `is_confidential()` unchanged.
- `purge_expired()` — revoked refresh rows are deleted only once expired
  (§3.4); its return count semantics unchanged.
- New error context: reuse detection returns `invalid_grant` to the
  caller (indistinguishable from any other invalid grant — the *fact*
  of a suspected theft must not leak to the caller), while the server
  logs a security event with family id, client id, and timestamp.

### Changed HTTP behaviour (`src/http.rs`)

- `authorize_get` / `authorize_post` run behind `Authenticate`
  middleware (§6.2). A fingerprint mismatch redirects to `login_url`
  (GET) — the same response a guest gets.
- `authorize_get` rejects a PKCE-required client with no
  `code_challenge` (400 `invalid_request`) and a `plain` challenge
  (400 `invalid_request`).
- The token endpoint's responses are unchanged in shape; `invalid_grant`
  now also covers family-revoked tokens (by design — one error code for
  all dead grants).

### What does not change

- Token format (opaque random strings, SHA-256 stored), lifetimes,
  scopes, client-credentials and personal-access grants, revocation
  (RFC 7009) and introspection (RFC 7662) response shapes, the
  `passport:client` / `passport:token` / `passport:purge` commands.
- No new grant types, no password grant (still deliberately excluded).

## 9. Verification plan (existing test setup)

The package suite (`rupirate-passport/tests/package.rs`) already has the
right harness: `refresh_database()`, the `authorization_code_pair`
helper (authorize → code → exchange with PKCE), the seeded login session
(`login_session()` with `_auth.web`), and the
`refresh_token_grant_rotates_tokens` test asserting the old token fails
with "the refresh token was already used". New tests to add:

- **(a) Reuse revokes the family.** Full code flow → refresh once (pair
  B) → present the *original* refresh token again → assert
  `invalid_grant`, then assert pair B's access token no longer
  validates (`validate_token` → `None`) *and* pair B's refresh token is
  rejected. Assert the security log/event fired.
- **(a) Grace window.** Same setup with a short grace; present the old
  token inside the window → assert the *same* pair B is returned, family
  intact; present it after the window (time travel / zero grace) →
  assert family revocation as above.
- **(a) Logout does not cascade.** Revoke a refresh token via the
  revoke endpoint, then present it again → `invalid_grant`, family
  intact (other pair still validates).
- **(b) Concurrent double exchange.** Two concurrent `refresh()` calls
  with the same token (e.g. `tokio::join!` over two requests through
  the test app) → exactly one succeeds; the other is `invalid_grant`;
  only one successor pair exists. Same for double `exchange_code()`.
  Note: SQLite serialises writers, so this test proves the CAS logic
  rather than true parallelism — say so in the test comment; a
  Postgres run (if the PG service is restored) is the real parallelism
  check.
- **(b) Failed exchange does not burn the code.** Exchange with a wrong
  `redirect_uri` → `invalid_grant` → exchange again correctly →
  succeeds. (This locks in the behaviour change in Q3.)
- **(c) Public client without PKCE.** Authorize request from a public
  client with no `code_challenge` → 400; with `plain` → 400; with
  `S256` → proceeds. Confidential client without PKCE under default
  config → proceeds (documents the default).
- **(d) Fingerprint.** Log in as the seeded user, change the password
  (`update_password` path or direct hash change), then `GET
  /oauth/authorize` with the old session → redirect to login, not the
  consent screen. (Needs the real guard path, not the seeded-session
  helper — the seeded helper bypasses the guard by construction.)
- **Regression:** all existing tests pass unchanged, including the
  PKCE S256 happy path and the purge command test (updated for the new
  purge rule: a revoked-but-unexpired refresh row survives `purge`).

**Verification items for the implementer (unknowns, not assumptions):**

- V1: the schema builder's alter-table path — can a migration add a
  column, backfill it, and add an index using only the builder, or is
  raw SQL needed? (Existing migrations only ever *create* tables.)
- V2: whether the query builder exposes row locking (`SELECT ... FOR
  UPDATE`) — nice-to-have inside the transaction, not required, since
  the CAS is the primary mechanism.
- V3: whether a provider can attach middleware to routes it registers —
  decides between the §6.2 primary design and its fallback.
- V4: `db::transaction_with_attempts` retry semantics with token
  strings generated inside the closure — confirm the closure is
  re-run cleanly and no half-generated pair leaks.

## 10. Open questions for the user

1. **Should explicit revocation cascade to the family?** The proposal
   says no: only *rotation* reuse revokes the family; a logged-out token
   replayed later is just `invalid_grant`. The stricter alternative
   (any reuse of any revoked refresh token revokes the family) is
   simpler and matches the OAuth BCP's letter more closely, but it
   turns "log out on one device, then a replayed token" into "log out
   everywhere". Which is wanted?
2. **Grace window default: 10 seconds, or strict (0)?** 10 s protects
   legitimate clients that retry after a timeout; 0 gives an attacker
   no window at all but will log out real users whose client retried a
   refresh. Is 10 s the right number, or should the default be strict
   with grace as an opt-in?
3. **Failed exchange no longer burns the code — acceptable?** Today a
   failed exchange revokes the code ("revoked whether the exchange
   succeeds or not"). Under transactions, a validation failure rolls
   the claim back and the code stays usable. Replay protection is
   preserved by the CAS, but the README's promise changes. Keep the
   burn-on-failure (by committing the claim even on validation failure)
   or accept the rollback?
4. **PKCE escape hatch at client creation?** New public clients are
   PKCE-required with no per-client opt-out at creation time in v1
   (opt-out exists only via the `pkce_mode = off` server flag and the
   `pkce_required` column). Should `create_public_client()` /
   `passport:client` gain an explicit `--no-pkce` style opt-out for
   legacy clients that cannot do PKCE — or is server-level `off` during
   migration enough?
5. **Account deletion/suspension check on authorize?** Fingerprint
   re-validation covers password changes only. Should the authorize
   screen also reject a user whose account no longer exists or is
   suspended — and if so, is that passport's job (a hook the app
   provides) or the app's `Authenticate` middleware?
6. **Kill-switch default for family revocation?**
   `refresh_reuse_revokes_family` defaults to `true` above. For the
   first release, should it default to `false` (record families and
   log reuse, but don't revoke yet) so the behaviour can be observed
   in production before it starts logging users out?
