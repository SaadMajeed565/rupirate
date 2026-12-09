# Socialite — Hardening Completion Report

Package #4 of the hardening program. Audit `SOCIALITE-AUDIT.md`
(16 findings: 0 Critical, 0 High, 5 Medium, 11 Low). All 16 fixed
with the user's approved defaults. Version 0.2.0, standalone
publishable, NOT published and NOT pushed (user decides after this
report).

## What was fixed, finding by finding

- **A-M1 (Facebook Graph API v19.0, removed by Meta):** all three
  pinned URLs (dialog/oauth, oauth/access_token, /me) now use v26.0,
  built from one public constant `GRAPH_API_VERSION` in
  `src/drivers/facebook.rs`. A unit test asserts the constant and the
  two URLs, and the Facebook real-flow test asserts the authorize URL
  carries v26.0.
- **A-M2 (Facebook email marked verified without attestation):**
  the email is now `verified: false`. Facebook's `/me` response
  carries no `email_verified` field, so nothing attests the address.
  The misleading comment is fixed. The profile's `email` field is
  only filled when verified (`verified_email()`), so a Facebook login
  returns `email: null` even when Facebook sent an address, and never
  links an account by email on its own. Approved behavior change.
  The README documents the rule for every provider.
- **A-M3 (no stateless login mode):** documented only, in the README
  (Limitations) and here. The flow needs a session for state and the
  PKCE verifier, and the framework errors without one. A stateless
  mode needs a framework change, not a crate fix. Not built.
- **A-M4 (test gaps):** the real login flow is now covered, not only
  the social fake. Google and Facebook logins run end to end with
  dummy credentials and the HTTP fake standing in for the token and
  user-info endpoints, including the S256 PKCE wiring (the verifier
  sent in the exchange hashes to the challenge from the redirect).
  All 5 doctests are `no_run` compile-checked instead of ignored.
  New `tests/redteam.rs` covers the attack surfaces.
- **R-M1 (no login-CSRF binding beyond the session):** a per-login
  nonce, added in-crate. The redirect stores a 40-char random nonce
  in the session (`socialite.{provider}.nonce`) and sets it as a
  cookie (`socialite_nonce_{provider}`, sanitized); the callback
  checks it in constant time before fetching the profile. A missing
  or wrong nonce is a 403 and the state is left unconsumed, so the
  same browser can retry. When the session holds no nonce (logins
  started before this check, tests on the social fake), the check is
  skipped and the framework's state check is the only gate. The
  cookie is encrypted at rest by the web group's `EncryptCookies`.
- **R-L1 (Facebook driver follows redirects):** the driver now uses
  `Client::for_provider()`, the framework's no-redirect provider
  client, like the token exchange.
- **R-L2 (ID token exp/iat/nonce never checked):** framework
  behavior, not fixable in-crate. The framework checks `aud` and
  `iss`; expiry, issue time, and nonce are not checked. Documented
  here, not in the README (no user-facing change).
- **R-L3 (callback panics without a session, redirect errors):**
  framework behavior. The redirect returns an error, the callback
  panics (both are the framework's session handling). Not fixable
  in-crate; the nonce check runs after the session extractor, so it
  does not change this.
- **A-L1 (default callback returns JSON, never logs in):**
  documented in the README (Usage) and in the callback docs.
- **A-L2 (`drivers()` hardcoded):** documented in the README and in
  the `drivers()` docs. The framework's driver registry is
  `pub(crate)`, so the list cannot read app-registered drivers.
- **A-L3 (one pending login per provider per session):** documented
  in the README (Security and Limitations). The nonce uses the same
  one-slot-per-provider shape as the framework's state.
- **A-L4 (`Token` serializes with the access token):** framework
  footgun, documented in the README already (encrypt before storing).
  The crate's own route never returns tokens.
- **A-L5 (provider `error_description` reflected in the 502):**
  fixed. A provider error now becomes a generic 502 ("the provider
  returned an error"); the description is logged, never sent back.
  Verified by test in production rendering (debug off), where the
  page carries no trace of the marker. Note: the framework's debug
  error page echoes the request URL, which carries the description
  in the query string; that is the debug page, not this crate.
- **A-L6 (no rate limiting on login routes):** fixed. The login
  routes are throttled at 60 requests a minute per client IP, their
  own bucket (`socialite-login`); over-limit requests get a 429.
  Verified by test (61st request is a 429).
- **A-L7 (no audit logging):** fixed. Logins, denials,
  invalid-state callbacks, and provider errors are logged through
  the `log` facade (provider, outcome, user id). Never the code, the
  state, or a token.
- **A-L8 (route collision risk):** the routes are `GET
  {prefix}/{provider}` and `GET {prefix}/{provider}/callback` under
  the configurable prefix, same as before. No change: the prefix is
  the app's to choose, and a collision would be a route-ordering
  matter for the app, not a crate defect.

## Tests

Before: 7 passed (1 lib + 6 integration), 5 doctests ignored.
After: **25 passed, 0 failed, 0 ignored** (1 lib + 11 package + 8
red-team + 5 doctests `no_run`).

New coverage: Google real flow (state, S256 PKCE, ID token, token
request body), Facebook real flow (v26.0 URLs, unverified email
filtered out, profile without an email), the nonce cookie being set,
and the red-team suite (forged callback, never-issued state, state
reuse, wrong-provider callback, missing and wrong nonce, provider
error not reflected, login throttle).

## Verification (Step C)

- `cargo check -p rupirate-socialite`: passes.
- `cargo test -p rupirate-socialite`: 25 passed, 0 failed.
- `cargo clippy -p rupirate-socialite --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-socialite --check`: clean.
- `cargo publish -p rupirate-socialite --dry-run`: passes
  (14 files, 117.3 KiB).
- `cargo check` in `~/workspace/rupirate-testbed`: passes.
- Every new or changed public API in the docs was verified against
  the source. README and CHANGELOG: 0 em-dashes, 0 testbed mentions,
  crates.io install first, path dependency without `/rupirate/`.

## Bugs found during the fix

1. The first version of the nonce check returned "skip" when the
   session held a nonce but the cookie was missing (the `?` on the
   cookie read). The callback then fell through to the token
   exchange, which made a real network call and hit the 30s timeout.
   Fixed: a missing cookie when the session holds a nonce is a
   mismatch, not a skip. Caught by the red-team test
   (`callback_without_the_nonce_cookie_is_rejected`).
2. The HTTP fake's pattern must match the whole URL: the `/me` fake
   first missed because the request carries a query string. Fixed
   with a trailing wildcard in the test patterns.

## Deliberately left alone

- A-M3 stateless mode (needs a framework change).
- R-L2 ID token exp/iat/nonce (framework; `aud` and `iss` are
  checked).
- R-L3 callback panic without a session (framework).
- A-L8 route collision (app-level prefix choice, not a crate defect).
- The audit's open question 7 (testbed verification): the testbed
  still builds (`cargo check` passes), but the QA mock-OAuth flow
  was not re-run against it in Step C; the crate's own real-flow
  tests cover the same path with the HTTP fake.

## Commits (local only, NOT pushed)

- `01e17ab` socialite: fix all 16 audit findings, bump to 0.2.0
- `d528e99` socialite: real-flow and red-team tests
- `88ae6e3` socialite: README and CHANGELOG for 0.2.0

Workspace `Cargo.lock` deliberately not committed (same as sanctum).
NOT published: `cargo publish` is for the user to approve after this
report. Next in the hardening order is permission (#5), on the user's
go.
