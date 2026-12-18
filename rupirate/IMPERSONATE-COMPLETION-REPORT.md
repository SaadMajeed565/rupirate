# rupirate-impersonate — Completion Report

Hostile pre-ship loop, 2026-12-17. New crate, version stays **0.1.0**
(semver track owns versions; no change needed). Nothing published,
nothing pushed, left uncommitted.

## Verdict

Production-ready to ship as a new 0.1.0, subject to the caveats below.
The package was already fail-closed in its main rules (no nesting, no
self-impersonation, impersonators protected by default, kill switch
that never traps a leave). The hostile pass found real holes around
the edges of that core — leaving, corrupt state, config keys, audit
failure, and expiry — all fixed with tests in this pass.

## Features vs upstream (lab404/laravel-impersonate)

| Upstream | Here |
|---|---|
| `canImpersonate` / `canBeImpersonated` hooks, default **true** (any user can impersonate anyone) | Same hooks, `CanImpersonate` default **false** (fail-closed), `CanBeImpersonated` default true |
| Take / leave / isImpersonating / getImpersonator / getImpersonated | `take`, `leave`, `leave_with`, `force_leave`, `is_impersonating`, `current`, `impersonator_id`, `impersonated_id` |
| Take/leave events with user models | `ImpersonationStarted` / `ImpersonationLeft` / `ImpersonationDenied` (refusals too, which upstream does not record) with text IDs, guard, reason |
| `impersonate.protect` middleware | `protect_from_impersonation`, fails closed without a session and on corrupt state |
| Built-in routes + controller, `take_redirect_to` / `leave_redirect_to`, routes accept GET by default | **Deliberately not built.** No routes registered; docs require POST + auth + CSRF in the app. Redirects are the handler's business |
| Multi-guard: impersonator guard into a different impersonated guard / model | **Not supported.** One user type per impersonation (framework session holds one logged-in user); guard name is recorded and enforced on leave, separate `Impersonation` + session key per guard. Documented limitation |
| Blade directives (`@canImpersonate` etc.) | Not built; no Blade in Laravel Rust. `is_impersonating` / `current` cover the banner check |
| Session key config | `IMPERSONATE_SESSION_KEY`, validated as a plain name |
| No expiry upstream (a fork adds TTL middleware) | `IMPERSONATE_TTL_MINUTES` (default 60) + `ExpireImpersonation` middleware, added in this pass |
| No kill switch, no impersonator-protection rule | `IMPERSONATE_ENABLED`, `IMPERSONATE_ALLOW_IMPERSONATORS` (default off) |

Design defaults that are mine, not the user's, and overridable:
TTL default 60 minutes; expiry invalidates the session and 403s the
request instead of returning to the impersonator; refusal statuses
401/403/409; plain-name validation for session key and guard;
string/integer IDs only.

## Findings and fixes, by severity

### High

1. **Leave did not check who the session currently was.** State
   saying "impersonator 1" plus any session holding it could leave
   into admin 1 — a guest with leftover state, or a session that had
   since logged in as a third user. Fixed: leave requires the
   session to still act as the recorded impersonated user
   (`ImpersonatedMismatch`), tested by logging in as user 3
   mid-impersonation.
2. **Guard/tenant boundary was a label only.** The recorded guard
   name was never checked, so state could be left through another
   guard/user type where IDs collide. Fixed: state records guard
   name and user type; leave refuses a mismatch (`GuardMismatch`),
   tested through a second-guard configuration. Tenant scoping
   itself stays in the app's hooks/target lookup; now documented.
3. **Corrupt state failed open.** A session value that did not parse
   counted as "not impersonating": sensitive routes opened, nesting
   was allowed, and neither leave nor force-leave could clear it.
   Fixed: any value under the session key counts as impersonating
   for nesting and route protection; leave refuses it
   (`InvalidState`); `force_leave` clears it. Tested end to end.
4. **No expiry.** `started_at` was recorded and never used; an
   impersonated session (which can leave back into the admin) lived
   as long as the session. Fixed: TTL config (default 60 min, max
   one week, 0 off), `is_expired`/`expire`, and the
   `ExpireImpersonation` middleware that invalidates the session,
   records `ImpersonationLeft{forced}`, and 403s. Future-dated or
   unparseable state counts as expired. Tested.

### Medium

5. **Audit events were silently dropped on listener failure**
   (`let _ = dispatch(...)`), so a take could run unaudited. Fixed:
   a failed `ImpersonationStarted` dispatch rolls the take back to
   the impersonator (or logs out) and returns the error; leave /
   force-leave / expire propagate dispatch errors after the safe
   state change; refused leaves now dispatch `ImpersonationDenied`
   like refused takes. Tested with a failing listener.
6. **Session key could overwrite framework state.**
   `IMPERSONATE_SESSION_KEY=_auth.web` overwrote the auth record,
   `_token` the CSRF token, dotted keys wrote nested paths; only
   emptiness was validated, and `Impersonation::new` skipped
   validation entirely. Fixed: plain-name validation for session
   key and guard name (guard names land in audit logs, so newline
   forgery is refused too), enforced in the provider and in `new`.
   Unit-tested.
7. **`force_leave` cleared state before logout.** A failed logout
   left a session acting as the target with no impersonation
   marker. Fixed: logout first, state cleared after; a failed
   logout leaves the marker in place.
8. **Non-scalar IDs compared equal as `null`.** An ID that did not
   serialize (or was null/a float/a map) was stored as JSON null,
   and leave matched any other null-ID user. Fixed: only non-empty
   string and integer IDs are recorded; anything else refuses the
   take (`InvalidState`).

### Low

9. **Refusals were HTTP 500.** Now 401 (guest), 409 (nesting /
   nothing to leave), 403 (everything else), via
   `ImpersonateError::status`. Tests updated.
10. **Take did not verify the state landed in the session**
    (`session.put` drops unserializable values silently). Now read
    back and rolled back on mismatch.
11. **Docs gaps that were security-relevant:** take/leave routes
    must be POST + CSRF, never GET (upstream's GET default is a
    CSRF); the impersonator's existing remember cookie is not
    cleared (framework cannot clear one without logout — do not use
    remember-me on impersonating accounts, and session expiry then
    silently re-signs-in the impersonator); session data carries
    across take/leave; the `cookie` session driver cannot revoke
    copied old cookies; `force_leave` rotates the target's remember
    token on all devices; concurrent-request session races;
    impersonated session is admin-equivalent because it can leave.
    All documented in README/DOCUMENTATION. Session ID and CSRF
    token rotation both ways, and dead-cookie replay, are now
    asserted in tests (verified against framework `Auth::login` /
    `Session::regenerate` source, not assumed).

Checked and already correct: privilege escalation into another
impersonator (default off, now also tested with the opt-in on),
nesting, self-impersonation, protected accounts, guest/plain-user
takes, kill switch (previously untested, now tested both ways),
gone-impersonator leave (previously untested), no remember cookie
set for the target, error messages leak no user identity, check
order gives a non-admin no oracle about the target beyond
self/already-running.

## Verification

- Baseline before this pass: 11 tests (3 package + 8 redteam).
- After: **23 tests** (9 package + 14 redteam), 0 failures.
  `cargo test -p rupirate-impersonate -j 2`.
- `cargo fmt -p rupirate-impersonate -- --check`: clean.
- `cargo clippy -p rupirate-impersonate --all-targets -- -D warnings`: clean, zero warnings.
- `cargo publish --dry-run --allow-dirty -p rupirate-impersonate`: passes, 16 files packaged and verified. `--allow-dirty` because this pass is left uncommitted on purpose. It warns that serde 1.0.229 in the workspace Cargo.lock is yanked; that is the workspace lockfile, not this crate's manifest, and consumers resolve fresh.
- Facade needs no change: it re-exports the crate as
  `rupirate::impersonate`, so `ExpireImpersonation` is reachable.

## Honest caveats

- This audit is my own, not independent. A hostile re-read by the
  same agent that fixed the findings is not a second pair of eyes.
- Never run in a real app. Tests boot the framework test harness
  with the memory session driver and SQLite; the database/Redis/
  cookie session drivers, a real remember-cookie flow, and a real
  admin UI are unproven. Real-app proof is a separate track.
- Expiry only enforces on routes `ExpireImpersonation` covers;
  an app that does not attach it gets reporting, not enforcement.
- The impersonator's pre-existing remember cookie cannot be
  cleared without a framework API for it; documented, not fixed.
- Concurrent requests on one session can still race (framework
  last-write-wins); the audit trail records both sides and
  `force_leave` is the recovery.
- Upstream comparison is from upstream docs/README, not from
  running the PHP package.

## Changed files (uncommitted)

- `rupirate-impersonate/src/impersonation.rs`
- `rupirate-impersonate/src/config.rs`
- `rupirate-impersonate/src/error.rs`
- `rupirate-impersonate/src/middleware.rs`
- `rupirate-impersonate/src/event.rs`
- `rupirate-impersonate/src/lib.rs`
- `rupirate-impersonate/tests/package.rs`
- `rupirate-impersonate/tests/redteam.rs`
- `rupirate-impersonate/README.md`
- `rupirate-impersonate/DOCUMENTATION.md`
- `rupirate-impersonate/CHANGELOG.md`
- `IMPERSONATE-COMPLETION-REPORT.md` (this report)
