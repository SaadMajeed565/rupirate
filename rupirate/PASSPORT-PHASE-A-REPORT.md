# Passport Phase A hardening report (2026-12-15)

Crate: `rupirate-passport` 0.3.1 to **0.4.0** (prepared locally;
nothing published, nothing pushed, no commit). Minor bump because
the release adds a feature (client-auth lockout) and a new API
surface (concept classes) while keeping the old flat methods as
deprecated aliases; the `rsa` major upgrade and the new
`PassportConfig` fields are called out in the CHANGELOG.

## 1. rsa 0.9 to 0.10 — DONE

`rsa` 0.10.0 fetched and adopted (main and dev dependencies; the
`pem` feature no longer exists, encoding is default). API breaks
fixed: `RsaPrivateKey`/`RsaPublicKey` to `PrivateKey`/`PublicKey`,
`n().to_bytes_be()` to `n_bytes()`/`e_bytes()`, and key generation
now takes a `rand_core` 0.10 `TryCryptoRng`, supplied by
`getrandom`'s `SysRng` (new `sys_rng` feature on the existing
dependency; no new direct dependency). RUSTSEC-2023-0071 leaves
the graph with 0.9. Caveat: `rsa` 0.10 requires Rust 1.87+.

## 2. Client-auth lockout — DONE

Per-client failure counting in the new
`oauth_client_auth_lockouts` table (migration 000019), config
Section pattern: `PASSPORT_CLIENT_AUTH_MAX_FAILURES` (10),
`PASSPORT_CLIENT_AUTH_FAILURE_WINDOW_SECONDS` (900),
`PASSPORT_CLIENT_AUTH_LOCKOUT_SECONDS` (900); `0` disables.
Wrong/missing/over-long secrets and bad `client_secret_jwt` /
`private_key_jwt` / JAR signatures count; unknown and revoked
clients never count (no unbounded rows, no pre-locking an id).
Locked clients get the same `invalid_client` as a wrong secret
(no oracle), including with the correct secret. Success clears
the counter; the increment is one conditional `UPDATE` (portable
`CASE`, no vendor upsert), and the lock is set conditionally so
`client_auth_locked` is audited once. Operator override:
`passport.clients().unlock_auth(id)` (audited
`client_auth_unlocked`) and `auth_locked_until(id)`. Fail-closed:
if the lockout table cannot be read (migration not run), client
authentication errors instead of skipping the lockout; setting
max failures to `0` skips the read entirely. Known trade-off,
documented: anyone who knows a client id can lock that client
out on purpose (denial of service against one client).

Hostile tests added: lock after max failures with counter reset
on success, correct secret refused while locked (service and
HTTP 401), other client unaffected, unknown ids never locked,
audit events, operator unlock, lock expiry, window reset,
disabled lockout never locks, and `client_secret_jwt` failures
locking every method.

## 3. Chrono migration — DECISION: do not migrate

Evidence: passport has no `chrono` dependency and no date/time
types in its API or schema. Every timestamp is Unix seconds
(`i64`): `expires_at`, `occurred_at`, `locked_until`, JWT
`exp`/`iat` — which is exactly the OAuth/OIDC numeric-date
representation, so no conversion layer exists to remove. The
framework does not use chrono either: laravel-rust 0.3 uses
`jiff` behind `laravel::time`, and `laravel::now()` is the only
clock accessor re-exported. Chrono exists in the workspace lock
only through other packages (analytics, backup, feed, holidays,
opening-hours, period) and `lopdf`.

Options: (a) adopt chrono — a new dependency the framework does
not use, type churn through the schema and public API, no
capability gained for second-resolution expiry math; (b) adopt
`jiff`/`laravel::now()` — aligns with the framework and would
make test time-travel (`Application::travel`) move passport
expiry, but `laravel::now()` panics outside an application
context, and passport's `now_unix()` is called from paths that
must not panic (it currently fails closed to 0 on a pre-epoch
clock); the framework exposes no non-panicking clock accessor
(`system_now` exists in `laravel-rust-core` but is not
re-exported); (c) stay on Unix seconds — zero risk, matches the
wire format.

Recommendation: (c) now; revisit (b) if the framework exports a
non-panicking clock, at which point `now_unix()` is the single
seam to change. No code changed for this item.

## 4. OIDC conformance — BLOCKED, not run, not claimed

The OpenID Foundation conformance suite cannot run on this VM:
no Java, no Docker/Compose, no MongoDB (the suite is a Java app
plus MongoDB, normally run from its Compose file), `/etc/hosts`
is not writable (the suite's default base URL needs a hosts
entry), and its OP test plans are interactive (browser
authentication against a running provider, two registered
clients). Passport is a library, so a run also needs a deployed
testbed app with a login user and seeded clients; the hosted
suite instead needs a publicly reachable OP. Network access to
gitlab.com works, so the blocker is runtime and setup, not
licensing (the suite is free; certification is the paid step).
What would unblock it: a machine or CI job with Docker Compose,
a testbed deployment of passport with a test user, and a Basic
OP plan run. Until then, README and DOCUMENTATION keep saying
conformance is not claimed.

## 5. mTLS + SAML2 — still blocked, evidence refreshed

Re-verified against installed laravel-rust 0.3.0 source
2026-12-15. mTLS: handlers can read only
`ConnectInfo<SocketAddr>`; searching every 0.3.0 crate for
`peer_cert`/`client_cert`/`certificate`/`tls_client` finds only
the Reverb server's own certificate, the database config's
outbound `ssl_client_cert`, and the HTTP client's transport
config. No peer-certificate identity exists to build RFC 8705
on. SAML2: the framework ships nothing SAML/XMLDSig-shaped.
Pure-Rust XMLDSig/C14N crates now exist (`xml-sec`,
`bergshamra`), but they are new and unaudited; adopting one into
the signature-verification path is a dependency/trust decision
for the user, with an evaluation against real IdP assertions
(signature wrapping included) before any grant is built.
`src/mtls.rs`, `src/saml.rs`, README, and DOCUMENTATION wording
refreshed with this evidence. Nothing faked, nothing advertised.

## 6. DX/API audit — god-class split into concept classes

Before: `Passport` carried roughly 110 public methods across
clients, tokens, grants, users/consent, admin, audit, signing
keys, and registration in one 5,900-line service type.

After: `src/api.rs` adds one class per concept, reached from
`Passport`: `clients()` (`Clients`), `tokens()` (`Tokens`),
`grants()` (`Grants`), `users()` (`Users`), `admin()` (`Admin`),
`audit()` (`Audit`), `keys()` (`SigningKeys`), and
`registration()` (`Registration`). Names drop the redundant
prefix inside the concept (`clients().create()`,
`tokens().revoke()`, `users().revoke_all_tokens()`,
`keys().add()`). `Passport` keeps configuration, hooks, and
scope/metadata questions. The 81 flat methods are deprecated
aliases pointing at the concept call, so existing code compiles
with warnings; removal is a future release. The crate's own
integration tests (110 call sites), README quick start, and
DOCUMENTATION examples now use the concept API. New lockout
operations exist only on `Clients` (`unlock_auth`,
`auth_locked_until`).

Breaking changes in 0.4.0: `PassportConfig` exhaustive literals
must add the three lockout fields; `rsa` 0.10 needs Rust 1.87+;
deprecation warnings on the flat methods. The facade's
`rupirate-passport` version requirement was raised to `0.4` in
`rupirate/Cargo.toml` (one line; the facade version itself is
the coordinator's call, and the README/DOCUMENTATION facade
install snippet still says `0.3` until that is decided).

## Verification

Full passport test suite green after these changes
(2026-12-15): lib 16, package 150 (145 before, +5 new), unit 2,
verify-only feature 5, doctests 6 passed and 3 ignored. Total
179 passed, 0 failed. `cargo check --all-targets` clean after
one dead-code warning was annotated.

PostgreSQL proof (2026-12-15): PostgreSQL 16.16 on
127.0.0.1:15432, `PASSPORT_TEST_DATABASE_URL=... cargo test
--test package -- refresh concurrent reuse`: 13 passed, 0
failed, including concurrent double exchange, concurrent double
refresh, and both grace-0 reuse tests (`create_strict()` now
honors the same env hook as `create()`, so reuse is covered,
not just rotation). Atomic token claims are proven on
PostgreSQL. Boundary: only those 13 tests ran on PostgreSQL;
the full suite runs on SQLite and MySQL is untested. Note the
test user needs CREATEDB, because the framework test harness
creates per-worker databases.

Caveats that remain: never run in a real app, audit is the
author's own, lockout denial-of-service trade-off documented
above, conformance not run, mTLS/SAML2 blocked as above.
