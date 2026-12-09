# Passport hardening — completion report (Step D)

Package #1 of the hardening program. Status: **DONE** — production-ready
by the program's definition (audit + fixes + red-team re-attack + docs),
pending the user's go for package #2 (sanctum).

## What was wrong

Panda re-read the whole crate (2,484 lines) and wrote
`PASSPORT-AUDIT.md`: **39 findings — 1 Critical, 6 High, 14 Medium,
18 Low**. The Critical: refresh-token reuse did not revoke the token
family, so a stolen rotated token stayed usable. The Highs: non-atomic
rotation, PKCE optional for public clients, the session fingerprint
never re-validated, revocation authenticating nobody, and `plain`
PKCE accepted.

## What was fixed (Step B)

All 39, in 6 commits (local HEAD `59c22cd`, not pushed):

| Commit | What |
|---|---|
| `5d7b7db` | 4 migrations: family tracking, `pkce_required`, indexes + FKs |
| `15551e7` | The hardening itself (config, models, service, HTTP, provider, commands, 2 new deps) |
| `513efeb` | Red-team test suite |
| `c782b01` | Security/ops docs, un-ignored doctests, the audit report |
| `d705596` | Multi-generation family test |
| `59c22cd` | Formatting |

Headline defences, all tested:

- **Reuse revokes the family.** Every refresh token belongs to a
  family. Presenting an already-rotated token revokes the whole
  family after a 10-second grace window (for a client that retried
  and missed the new pair). The grace window rotates from the
  successor token — it cannot return the already-issued pair, because
  only its hash is stored. Explicit revocation (logout) does not
  cascade; only reuse does.
- **Atomic exchange and rotation.** A conditional-update claim plus
  pair issuance in one transaction, so two concurrent exchanges of
  one code cannot both succeed, and a failure cannot leave a code
  claimed with no pair issued. A failed exchange no longer burns the
  code — validation runs before the claim.
- **PKCE mandatory S256 for public clients.** Missing challenge,
  `plain`, or an unknown method is refused at authorize and at
  exchange. Server-wide `pkce_mode` (`public` / `all` / `off`) is
  the only switch; there is no per-client opt-out.
- **Authorize is authenticated and session-bound.** The routes run
  behind the framework's `Authenticate` middleware, and the POST
  reads the request from the session stash — tampering with the
  hidden form fields cannot change the client, redirect URI, scopes,
  or challenge.
- **Revocation authenticates the client** and enforces ownership
  (401 without credentials; another client's token answers 200 and
  revokes nothing). Revoking a refresh token also revokes its access
  token. A cross-client refresh cannot burn the victim's token.

Supporting fixes: `Cache-Control: no-store` on token responses,
storage errors as a fixed `server_error`, `TokenPair` redacting
`Debug`, audit logging, input validation and length caps, lifetime
overflow guards, `getrandom` instead of the panicking `str::random`,
personal-access ownership check, `revoke_client` cascading, token
routes throttled (60/min), secrets hidden by default, purge keeping
the reuse tripwire.

## Design decisions (user can override)

Documented in the README's Security section:

1. Explicit revocation does **not** cascade to the family (only
   rotation reuse does).
2. Grace window default **10s**.
3. Failed exchange does **not** burn the code.
4. No per-client `--no-pkce` (server `pkce_mode=off` only).
5. No account deletion/suspension check in passport (the app's
   middleware owns that).
6. `refresh_reuse_revokes_family` default **true**.

## Verification (Step C)

- **43 tests, all green:** 27 integration (including the red-team
  suite: family revocation single- and multi-generation,
  grace-window rotation, concurrent double exchange, failed exchange
  not burning the code, PKCE rejection, revocation auth/ownership,
  cross-client refresh, tampered authorize form, purge tripwire
  survival), 10 unit, 6 doctests (now `no_run`, all compile).
- **Clippy clean, `cargo fmt` clean.**
- **`cargo audit`:** the two new dependencies (`getrandom` 0.4,
  `log` 0.4) introduce no vulnerabilities. The 11 workspace
  vulnerabilities are pre-existing (calamine, lopdf, chrono, fxhash,
  rand 0.7.3, …) and none are passport's.
- **Two real bugs found and fixed during Step B:** the auth-code
  claim referenced a nonexistent `revoked_at` column, and the FK
  cascade from access tokens to refresh tokens deleted the reuse
  tripwire when the access token was purged (fixed by guarding
  access-token deletion while a live refresh token references it).

## What is still open (not passport's)

- The brand name (blocks the rename; passport's docs still say
  `rupirate-passport` and link the rupirate repo).
- `cargo audit`'s 11 pre-existing workspace vulnerabilities.
- Postgres/MySQL are down — the concurrent-exchange proof is the CAS
  logic on SQLite, not true parallelism. The README says to re-run
  the flows against Postgres before relying on them under concurrent
  load.
- Pushing: the 6 commits are local only. Pushes need the user's
  say-so (the repo's snapshot workflow).

## Next

Package #2 is **sanctum**, on the user's go. The loop repeats:
Step A audit + A2 red-team → stop for approval → Step B fix →
Step C re-attack → Step D report.
