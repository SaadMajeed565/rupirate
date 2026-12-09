# Sanctum hardening — completion report (Step D)

Package #2 of the hardening program. Status: **DONE** — production-ready
by the program's definition (audit + fixes + red-team re-attack + docs),
pending the user's go for package #3 (cashier).

## What was wrong

Panda read the whole crate and wrote `SANCTUM-AUDIT.md`: **21 findings
— 0 Critical, 1 High, 5 Medium, 15 Low**. The High: the guard never
checked `tokenable_type`, so a token minted for one user model
authenticated as a different user model with the same id — proven
live with a throwaway test (a `User` token with `["*"]` logged in as
`Admin` id 1). The Mediums: no audit logging, tokens never expire by
default with no list-tokens API, the migration missing indexes on
`(tokenable_type, tokenable_id)` / `expires_at`, test gaps, and
`CheckAbilities::new([])` letting any authenticated token through
(vacuous truth, proven live).

## What was fixed (Step B)

All 21, in 7 commits (local HEAD `9e311a4`, not pushed):

| Commit | What |
|---|---|
| `51338a2` | Guard type check, fail-closed empty abilities, `current_token` expiry, corrupt-JSON warning, `#[serde(skip)]` on the stored hash |
| `0fdd318` | Audit logging (new `log` dep, already a workspace dep) |
| `4943b8c` | List/revoke APIs, input caps, overflow-safe expiry, `SANCTUM_REFRESH_LAST_USED_AT` |
| `875114b` | Index migration `2026_12_04_000001` |
| `5368e84` | All five doctests compile (`no_run`, was `ignore`) |
| `f717781` | Log tests made parallel-safe (peek, never drain) |
| `9e311a4` | README Security section, CHANGELOG, doc comments |

Headline defences, all tested:

- **The guard checks the token's user type.** `token.tokenable_type`
  must equal the guard's model type name before the token id is
  stashed and before the user id is parsed, so a cross-type token
  can neither authenticate as the wrong model nor 500 on a key-type
  mismatch. A `User` token with `["*"]` no longer logs in as `Admin`
  id 1. Strict, no opt-out.
- **An empty ability list denies.** `can_all(&[])` is false, so
  `CheckAbilities::new([])` and `CheckAbility` with an empty list
  both deny. The route that needs no ability check simply does not
  attach the middleware.
- **Audit logging.** Token creation, auth success (debug), auth
  failure (warn, with the token id and the reason: unknown id /
  wrong secret / expired), cross-type guard rejection (warn), and
  revocation and pruning (info), through the `log` facade. No line
  ever carries a token or secret value.
- **A leaked token can be found and revoked.** `list_tokens_for`
  (oldest first, hash only), `revoke_for_user` (scoped to the user),
  and `revoke_all_for_type` (by stored type name + id, the escape
  hatch for tokens orphaned by a model move or a deleted user). The
  never-expire default (`0`) stays, for upstream Laravel parity —
  see the design decisions.
- **Expiry arithmetic is checked.** `expiry_from_now` uses checked
  `i64::try_from`, `Span::try_minutes`, and `checked_add`. The
  first version of this fix missed that jiff's `.minutes()` panics
  outside ±10,518,456,960 — the red-team test with `i64::MAX`
  caught it. Absurd lifetimes fail with an error, never a panic.
- **Bearer input is capped.** Tokens over 256 characters are
  rejected before hashing or hitting the database.
- **`current_token()` re-checks expiry** on every call. Revocation
  needs no extra check: a revoked token's row is deleted, so the
  lookup returns `None`.

Supporting fixes: `create_token` validates inputs (name max 255,
at most 100 abilities, each max 255 and never empty, clear errors);
corrupt abilities JSON logs a warning and yields no abilities;
`SANCTUM_REFRESH_LAST_USED_AT` (default `true`) lets read-heavy
APIs and SQLite stop paying a database write per authentication;
indexes on `(tokenable_type, tokenable_id)` and `expires_at` in a
new forward-only migration; the stored hash is skipped by serde so
it cannot leak into a JSON response; all five doctests compile.

Two bugs found during Step B: jiff's `.minutes()` panic (above),
and the shared test-log buffer — two tests draining it in parallel
could steal each other's records, so the audit test failed once the
corrupt-abilities test also drained it (fixed: the buffer is never
drained; tests peek and filter for their own unique marker).

## Design decisions (user can override)

Documented in the README's Security section:

1. Guard type check is **strict by default, no opt-out** (Q1).
   Cross-type auth was a bug, not a feature.
2. Empty ability list **fails closed** — deny (Q2).
3. Never-expire default **stays `0`** (upstream Laravel parity),
   plus docs guidance and the list API (Q3).
4. Audit logging via the **`log` facade**; retention is the app's
   logger (Q4).
5. `current_token()` **re-checks expiry** on every call (Q5).
6. Index additions ship as a **new migration, no down migration**
   — the framework is forward-only (Q6).
7. Orphaned tokens: **the application's job** (`revoke_all_for`
   before deleting a user) plus the `revoke_all_for_type` escape
   hatch (Q7).

## Verification (Step C)

- **31 tests, all green** (was 12 passed + 5 doctests ignored):
  3 lib unit + 9 integration + 14 red-team + 5 doctests (now
  `no_run`, 0 ignored). The red-team suite proves the High, the
  empty-abilities Medium, the expiry re-check, the audit logging,
  the input caps, the overflow guard, the bearer cap, the
  list/revoke APIs, the index migration, and the deleted-user
  fail-closed case.
- **5 tests fail on the pre-fix code** (verified by checking out the
  audited commit `e852abb` and re-running): cross-type auth (R-H1),
  empty ability list (R-M1), `current_token` expiry (R-L1), audit
  logging (A-M1), input validation (A-L1). 3 pass on old code with
  the same return value — the fix is logging or cost, verified by
  inspection (corrupt abilities A-L3, deleted user, overlong bearer
  R-L6). The index test fails without the migration file and passes
  with it (verified by moving the file away and back). The new-API
  tests cannot compile against old code — the API does not exist
  there, which is itself the verification.
- **The red-team suite was run 3 times in a row** after the
  parallel-safety fix — 14 passed each time, no flakiness.
- **Clippy clean (0 warnings), `cargo fmt` clean.**
- **`cargo audit`:** the one new dependency (`log` 0.4) introduces
  no vulnerabilities. The 3 workspace vulnerabilities are
  pre-existing (calamine RUSTSEC-2026-0628, lopdf
  RUSTSEC-2026-0187, rsa RUSTSEC-2023-0071) and none are sanctum's.

## Deliberately left alone

- **R-L2 slow/peppered hash — not changed.** The secret is a
  40-character CSPRNG value (~238 bits), so offline brute force is
  infeasible. Changing the stored format would be a breaking schema
  change with no security gain at this entropy. Documented in the
  README.
- **R-L3 token binding (DPoP/mTLS) — accepted design.** A stolen
  bearer token is fully usable, as in standard bearer auth. No
  binding is built; the README says to treat tokens like passwords,
  set an expiry, watch the auth-failure logs, and revoke on
  suspicion.
- **R-L4 rate limiting — cannot be done in-crate.** Sanctum has no
  routes of its own, so it cannot throttle. The README points at
  the framework's throttle middleware and the new auth-failure
  logs.
- **R-L5 timing oracle on token-id existence — no proportionate
  fix.** Knowing an id exists is useless without its 238-bit
  secret. Documented in the README's Limitations.
- **R-L10 `Debug` half — cannot be overridden.** The `#[model]`
  macro derives `Debug` unconditionally. Only the Serialize half
  was fixed (`#[serde(skip)]` on the hash); the README warns never
  to `{:?}` a token into a log line.

## What is still open (not sanctum's)

- The brand name is **final** — rupirate, no rename (user decision
  2026-12-04 12:14; the rename warning was removed from all docs
  in commit `d73a552`, and the repo is now `SaadMajeed565/rupirate`).
  Sanctum is still not published on crates.io.
- `cargo audit`'s 3 pre-existing workspace vulnerabilities.
- Postgres is gone from the VM — the index and guard proofs run on
  SQLite only. The concurrent-behaviour proofs here are not
  parallelism-sensitive (no CAS logic in this crate), so SQLite is
  adequate.
- Pushing: the 7 commits are local only. Pushes need the user's
  say-so (the repo's snapshot workflow). The workspace `Cargo.lock`
  was deliberately not committed as part of sanctum work.

## Next

Package #3 is **cashier**, on the user's go. The loop repeats:
Step A audit + A2 red-team → stop for approval → Step B fix →
Step C re-attack → Step D report.
