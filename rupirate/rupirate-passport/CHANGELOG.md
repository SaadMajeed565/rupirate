# Changelog

## 0.6.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Framework API authentication (personal access tokens / SPA session) is separate from this OAuth2 server; choose one authority per route.

## 0.5.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- The optional Laravel Rust integration moved to Laravel Rust 0.5.

## 0.4.0 — 2026-12-15

Minor release: a new security feature, a new concept API, and a
dependency major upgrade. The flat `Passport` methods keep working
as deprecated aliases, so existing code compiles with warnings,
not errors.

### Added

- Client-authentication lockout. Failed client authentication
  (wrong, missing, or over-long secret, or a bad
  `client_secret_jwt` / `private_key_jwt` signature) is counted
  per client in the new `oauth_client_auth_lockouts` table. After
  `PASSPORT_CLIENT_AUTH_MAX_FAILURES` failures (default 10) inside
  `PASSPORT_CLIENT_AUTH_FAILURE_WINDOW_SECONDS` (default 900) the
  client is locked out for `PASSPORT_CLIENT_AUTH_LOCKOUT_SECONDS`
  (default 900), refused with the same `invalid_client` as a wrong
  secret. A success clears the counter; unknown and revoked
  clients are never counted. The lock and the operator unlock are
  audited (`client_auth_locked`, `client_auth_unlocked`), and
  `passport.clients().unlock_auth(id)` ends a lockout early. Set
  `PASSPORT_CLIENT_AUTH_MAX_FAILURES=0` to disable it. Run
  `migrate` after upgrading; until the table exists, client
  authentication fails closed instead of skipping the lockout.
- Concept API (`src/api.rs`): `passport.clients()`,
  `passport.tokens()`, `passport.grants()`, `passport.users()`,
  `passport.admin()`, `passport.audit()`, `passport.keys()`, and
  `passport.registration()` — one class per concept instead of
  every operation hanging off `Passport`. The flat methods are
  deprecated aliases and will be removed in a future release.

### Changed

- `rsa` 0.9 to 0.10, which removes the RUSTSEC-2023-0071
  (Marvin timing) advisory from the dependency graph. Key
  generation now uses `getrandom`'s `SysRng`; generated keys,
  PEM formats (PKCS#8 and PKCS#1), JWKS output, and `kid` values
  are unchanged. `rsa` 0.10 needs Rust 1.87 or newer.
- `PassportConfig` gained the three lockout fields. Code that
  builds it with an exhaustive struct literal must add them (or
  use `..Default::default()`).

### Verified

- PostgreSQL 16 live run (2026-12-15): the 13 refresh,
  concurrent-exchange/refresh, and grace-0 reuse tests pass
  against a real PostgreSQL server, so the atomic token claims
  (rotation, one-winner concurrent exchange and refresh, family
  revocation on reuse) are proven on PostgreSQL as well as
  SQLite. The full suite still runs on SQLite; MySQL is untested.

### Still not claimed

- No OpenID conformance: the conformance suite has not been run
  against this package.
- No mTLS (RFC 8705): laravel-rust 0.3 still does not expose the
  TLS peer certificate to handlers. No SAML2 bearer grant
  (RFC 7522): no vetted XMLDSig dependency has been adopted yet.
  Both remain documented-blocked in `src/mtls.rs` and
  `src/saml.rs`, with the evidence refreshed against 0.3.

## 0.3.1 — 2026-12-09

Docs only, no code changed. The DOCUMENTATION.md and LICENSE links are now absolute GitHub URLs so they work from crates.io.

## 0.3.0 — 2026-12-09

Laravel Rust 0.3: sqlx removed, unified database API; `AnyTransaction` renamed to `Transaction`.

## 0.2.3 — 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::passport::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.2.3.

## 0.2.2 — 2026-12-08

Docs only, no code changed. DOCUMENTATION.md now shows the facade-first install
instructions (facade recommended, direct install kept as the alternative) with
the import-path note. The direct install snippets now say 0.2.2.

## 0.2.1 — 2026-12-08

Docs only, no code changed. README now shows the facade install
instructions (`cargo add rupirate --features passport`). The direct install
snippets now say 0.2.1.

## 0.2.0 — 2026-12-07

Laravel Rust 0.2 support: the framework pin moves from 0.1 to 0.2 and the
`laravel::db::migrations!` call moves to the module-level form the new
framework requires. No feature changes. Breaking because the framework
dependency crossed a minor.

## 0.1.6 — 2026-12-05

Docs only, no code changed. README rewritten short to the two-file spec
and DOCUMENTATION.md rewritten as a full Laravel-style guide, with file
references at the start of each section. The install snippets now say
0.1.6.

## 0.1.5 — 2026-12-05

- Docs only, no code changed. DOCUMENTATION.md polished: removed 8
  em-dashes, and the Security section no longer claims race tests pass
  on Postgres (Postgres is no longer on the test VM; the tests prove
  the logic on SQLite).

## 0.1.4 — 2026-12-04

- Docs only, no code changed. The README no longer carries the stale
  brand-rename warning. The brand is final as `rupirate`, so there is
  nothing to warn about.

## 0.1.3 — 2026-12-04

- The GitHub repo was renamed from `SaadMajeed565/Larust` to `SaadMajeed565/rupirate`. The `repository` field and every GitHub link in the README and the guide now point at the new name. No code changed.

## 0.1.2 — 2026-12-04

- Install docs: the README and the guide now show both install ways, each as its own code block — from crates.io (`rupirate-passport = "0.1.2"`) and from a local checkout (`rupirate-passport = { path = "../rupirate-passport" }`). No code changed.

## 0.1.1 — 2026-12-04

- README: the DOCUMENTATION.md links now point at the absolute GitHub URL, so they resolve on crates.io as well as on GitHub. The install note now says the crate is on crates.io.

## Unreleased — external-review fixes (2026-12-03)

Fixes from an external review of the passport crate: protocol
coverage was judged more than enough, production hardening and
developer experience were missing. Same rules as before:
backwards compatible (additive only, no public signature changes,
no new required config), opaque tokens still the default, every
new behaviour opt-in or additive. DOCUMENTATION.md was rewritten
from scratch in Laravel-simple style and was not touched by this
work; the new features are documented in README.md.

### Added

- **Signing key rotation.** The service holds a key store
  (`add_signing_key(pem) -> kid`, `retire_signing_key(kid)`,
  `current_signing_kid()`); new tokens are signed with the newest
  key and the JWKS publishes every active public key. New config
  `jwt_additional_public_keys_pem`
  (`PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM`, a JSON array of PEM
  strings or concatenated PEM blocks) publishes extra public keys
  for verification during a rotation. Migration-free (keys are
  in-memory service state). Note: keys added or retired this way
  live only in the running process — they are lost on restart and
  not shared across instances. A real rotation is a config change:
  set `PASSPORT_JWT_PRIVATE_KEY_PEM` to the new key and put the old
  key's public PEM in `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM`,
  then restart.
- **User validator hook.** `Passport::with_user_validator` /
  `set_user_validator`: an async `Fn(i64) -> bool` consulted
  before authorize issues a code, before a refresh mints a pair
  (`invalid_grant` for a rejected user), before token exchange,
  before device and CIBA approvals mint tokens, and at
  introspection (rejected user → `active: false`). Without a hook,
  nothing is checked. The `Authenticate` middleware alone does not
  cover refresh/exchange/introspection — this closes that gap.
- **`client_secret_jwt` fixed via encrypted secrets.** New config
  `secret_encryption_key` (`PASSPORT_SECRET_ENCRYPTION_KEY`, a
  32-byte base64 key): when set, new client secrets are stored
  AES-256-GCM-encrypted (fresh nonce per secret) instead of
  SHA-256-hashed, so the server can decrypt the secret and use the
  RAW secret as the HMAC key, as the standard requires. Without
  the key, `client_secret_jwt` is rejected with a clear error and
  is not advertised in discovery/metadata. Migration
  `2026_12_03_000016` adds `secret_encrypted` (and `skip_consent`,
  below) to `oauth_clients`; existing hashed secrets stay hashed
  and keep working for `client_secret_basic`/`client_secret_post`.
  Losing the encryption key means rotating every encrypted
  secret. The old "non-standard" caveat is removed.
- **First-party `skip_consent` flag.** A column on
  `oauth_clients` (migration 000016), a field on `ClientOptions`
  and `Client`, and `Passport::set_client_skip_consent(id, bool)`.
  When set, authorize skips the consent screen for that client
  (the user must still be authenticated). First-party apps only —
  a third-party client with this flag is a security hole.
- **User-facing token management (session auth, JSON API).**
  `GET /oauth/tokens`, `POST /oauth/tokens/{id}/revoke`,
  `GET /oauth/authorized-apps`,
  `POST /oauth/authorized-apps/{client_id}/revoke`, behind the
  framework's `Authenticate` middleware. Service methods
  `list_user_tokens`, `revoke_user_token`,
  `list_authorized_clients`, `revoke_authorized_app`. Revoking an
  authorized app kills its tokens and forgets its remembered
  consent. No `last_used` is reported — the server does not record
  token use.
- **`Passport::acting_as(user_id, scopes)` test helper.** Issues
  a real access token (personal-access lifetime, no refresh) for
  app tests, ready for an `Authorization: Bearer` header.
- **RFC 9207 `iss` in authorization responses.** Successful and
  error authorize redirects now carry `iss=<issuer>`. Discovery
  already advertised
  `authorization_response_iss_parameter_supported`; it is now
  actually true.
- **Wildcard and default scopes.** A scope ending in `.*`
  matches any scope in that namespace (`notes.*` satisfies
  `notes.read`, not `billing.read`); a bare `*` matches
  everything — in token checks and in scope validation. New
  config `default_scopes` (`PASSPORT_DEFAULT_SCOPES`): granted
  when a token request asks for no scope (client-credentials and
  device grants; not token exchange, where empty means "inherit
  the subject's scopes").
- **Verify-only feature for resource servers.** `cargo` feature
  `verify-only` exposes a `verify` module with no DB, no
  migrations, no server code, and no framework: `JwtVerifier`
  (JWKS from a URL or static JSON; verifies RS256 signature,
  `iss`, `aud`, `exp`) and `IntrospectionClient`. Server-only
  dependencies (`laravel-rust`, `aes-gcm`, `getrandom`, `hex`,
  `log`, `rsa`, `sha2`, `subtle`) are now optional behind the
  `server` feature, so a verify-only build does not pull them in.
  Caveat: JWKS verification is offline and does not check
  revocation — use introspection when revocation matters.
- **Redirect URIs optional for client-credentials-only clients.**
  `create_client` / `create_public_client` accept an empty
  redirect-URI list; authorize still requires a registered
  redirect URI and fails with a clear error when none is
  registered.

### Fixed

- **Client-assertion `iat` overflow.** `client_auth.rs` read the
  attacker-controlled `iat` before verifying the signature and
  computed `exp - iat` with plain subtraction: `iat = i64::MIN`
  overflowed (a panic in a debug build, a wrap in release). Now
  `checked_sub` (overflow is a rejection) with `saturating_sub` for
  the sibling check (commit a09be8b). Regression test
  `client_assertion_min_iat_is_rejected_not_a_panic`.
- **Doctest.** The `acting_as` doctest now imports
  `laravel::testing::MakesHttpRequests`, so the doc example
  compiles.

### Concurrency validation

- The refresh-token rotation race and the authorization-code
  exchange race were validated against PostgreSQL 16 as well as
  SQLite: exactly one exchange succeeds, exactly one refreshed
  pair stays live, under true parallelism.
- **OpenID Foundation conformance suite: not run here, documented.**
  The suite is a Java harness that needs a running OP with
  specific profiles; there is no runnable server to point it at in
  this environment. Conformance is NOT claimed.

## Unreleased — review fixes, round 2 (2026-12-03)

A second external review, focused on the details the first round
left open. Same rules: backwards compatible (additive only, no
public signature changes, no new required config); the UserInfo
and code-replay changes are security fixes and apply
unconditionally.

### Added

- **Resource-server introspection.** A per-client
  `resource_server` flag (migration 000017, `ClientOptions`
  field, `Passport::set_client_resource_server(id, bool)`). A
  client marked as a resource server may introspect tokens issued
  to other clients, so a separate resource server can validate
  tokens. Off by default: without the flag, a token only answers
  to the client it was issued to, exactly as before. Cross-client
  introspection is recorded in the audit trail
  (`cross_client_introspection`). Note: the server does not check
  the token's audience — the resource server must check the `aud`
  and `scope` in the response itself before accepting a token.
- **PKCS#1 private keys.** `jwt_private_key_pem` now accepts a
  PKCS#1 PEM (`openssl genrsa` output, `BEGIN RSA PRIVATE KEY`)
  as well as PKCS#8.

### Changed

- **Redirect URIs (RFC 8252).** Client redirect-URI validation
  is split: confidential clients accept only `https` (or `http`
  on loopback) URIs, while public (native-app) clients may also
  use a reverse-domain private-use scheme
  (`com.example.app:/callback`). Bare schemes (`myapp://`) are
  rejected, as are dangerous schemes (`javascript:`, `data:`,
  `file:`, `vbscript:`), fragments, whitespace, and plain `http`
  on non-loopback hosts. `http://[::1]` is accepted as a loopback
  address. At authorize time, a loopback redirect URI matches
  regardless of port (`http://127.0.0.1:8080/callback` matches a
  registered `http://127.0.0.1/callback`); the host must still
  match exactly (`localhost`, `127.0.0.1`, and `[::1]` are
  distinct).
- **The per-client registration routes are throttled.**
  `GET/PUT/DELETE /oauth/register/{client_id}` are throttled like
  `POST /oauth/register` when a rate limit is configured.
- **Signing-key rotation is in-memory only (documented).** The
  rustdoc on `add_signing_key` / `retire_signing_key` now states
  that keys added or retired this way live only in the running
  process: they are lost on restart and not shared across
  instances. A real rotation is a config change (see the rotation
  entry above).
- **Packaging.** The published crate ships an explicit file list
  (`include` in `Cargo.toml`): the source, the migrations, the
  views, the build script, and the docs. The review notes moved
  out of the crate to the workspace root.

### Fixed

- **UserInfo scope filtering (OIDC Core §5.4).** UserInfo now
  releases a claim only for a scope the token carries (`profile`
  for name-family claims, `email` for email claims, `address`,
  `phone`); a claim for an ungranted scope is dropped, and a claim
  with no standard mapping (a custom claim from the hook) is
  dropped too. `sub` is always present. This is a security fix:
  a token issued for one purpose could previously read claims
  for scopes it was never granted.
- **UserInfo requires the `openid` scope.** A token without it
  is refused with 403 `insufficient_scope`. A token with no user
  (for example a client-credentials token) is still refused with
  401.
- **UserInfo requires a DPoP proof for a DPoP-bound token.**
  A bound token presented as a plain bearer token is refused
  with 401 `invalid_dpop_proof`; with a valid proof for the same
  key it is accepted. The check shares the helper the DPoP
  middleware uses.
- **UserInfo runs the user validator.** A token for a user the
  app no longer recognises is refused with 401.
- **Authorization-code replay revokes the issued pair (RFC 6749
  §4.1.2).** The code row now records the token family it issued
  (migration 000018, nullable `family_id` on `oauth_auth_codes`,
  written in the same conditional update that claims the code).
  Presenting a code that already issued a pair — sequentially or
  concurrently — revokes the whole family and records
  `auth_code_replay_detected` in the audit trail, then returns
  `invalid_grant` as before. A replay from a different client
  than the one the code was issued to revokes the family too:
  a replay after a successful exchange is treated as a
  compromise, whoever presents it.
- **`require_passport_scope` rustdoc.** The example now matches
  on `token.user_id` instead of using `unwrap_or(0)`.

### Migrations

- `2026_12_03_000017` — `resource_server` on `oauth_clients`.
- `2026_12_03_000018` — `family_id` on `oauth_auth_codes`.

## Unreleased — rich features, part 2 (2026-12-03)

The second part of the missing-features build, on top of the
first part. Same rules: backwards compatible (additive only, no
public signature changes, no new required config), opaque tokens
still the default, every new behaviour opt-in or additive.

### Added

- **Authorization-server metadata (RFC 8414).** `GET
  /.well-known/oauth-authorization-server` (app root), advertising
  exactly what is implemented: endpoints, `response_types_supported:
  ["code"]`, grant types, auth methods, `code_challenge_methods_supported:
  ["S256"]`, DPoP signing algorithms.
- **Token exchange (RFC 8693).** `grant_type=urn:ietf:params:oauth:grant-type:token-exchange`
  on the token endpoint: scope subsetting, `unsupported_token_type`
  for anything but access tokens, the actor chain in the JWT `act`
  claim and in introspection, DPoP-bound subjects require a proof
  for the same key.
- **JWT client authentication (RFC 7523).** `private_key_jwt`
  (RS256/ES256 against the client's registered JWKS, set with
  `set_client_jwks`) and `client_secret_jwt` (HS256) on the token,
  revocation, introspection, PAR, and device-code endpoints.
  Assertion `jti`s are single-use. Caveat: `client_secret_jwt`
  signs with the hex SHA-256 of the secret, not the raw secret —
  the server stores only the hash (see the README).
- **DPoP completion.** ES256 (P-256) proofs, the `dpop_jkt`
  authorize parameter binding codes to a key, and `DPoP-Nonce`
  headers on `invalid_dpop_proof` answers and DPoP-middleware
  401s (single-use nonces, 300s).
- **JWT-secured authorization requests (RFC 9101).** `request=<JWT>`
  on authorize (RS256/ES256/HS256); `request_uri` only for PAR
  values this server issued — never client-hosted URLs.
- **Rich authorization requests (RFC 9396).** `authorization_details`
  on authorize, PAR, and token requests; stored on the code/token
  rows, returned in introspection and the token response. Shape
  validated, type semantics left to the app.
- **RP-initiated logout + front/back-channel logout (OIDC).** `GET
  /oauth/logout` (validates `id_token_hint`, revokes the user's
  tokens for the client, redirects to a registered post-logout URI
  or shows the logged-out page), signed back-channel `logout_token`
  delivery, front-channel iframes on the page. `end_session_endpoint`
  in discovery.
- **Dynamic client registration (RFC 7591/7592).** `POST
  /oauth/register` (public; `registration_requires_token` gates it
  with a bearer token from config) and `GET/PUT/DELETE
  /oauth/register/{client_id}` with a hashed registration access
  token.
- **Session management + step-up auth (OIDC).** `GET
  /oauth/check_session` (the `postMessage` iframe; the session-state
  formula omits the RP salt), `prompt`
  (`none`/`login`/`consent`/`select_account`), `max_age`, and
  `acr_values` with the `with_auth_context_claims` hook.
- **Pairwise subject identifiers (OIDC).** `subject_type`
  (`PASSPORT_SUBJECT_TYPE`, default `"public"`); sector from
  `sector_identifier_uri` or the first redirect URI's host.
- **Scope descriptions + per-scope consent + remember-consent.**
  `scope_descriptions` (`PASSPORT_SCOPE_DESCRIPTIONS`), checkboxes
  on the consent page, remembered consent in `oauth_consents`,
  `revoke_consent` + `POST /oauth/consent/revoke`.
- **Resource indicators (RFC 8707).** `resource` on authorize, PAR,
  and token requests, validated against `allowed_resources`
  (`PASSPORT_ALLOWED_RESOURCES`); `aud` in JWT access tokens and
  introspection, enforced at validation for opaque tokens. Empty
  config means any `resource` is rejected with `invalid_target`.
- **Persistent audit trail.** `oauth_audit_log`, written for every
  significant event; `list_audit_events(filter, limit)` and the
  `passport:audit` command.
- **Admin API + token usage analytics.** `GET /oauth/admin/clients`,
  `/tokens`, `/stats`, `/audit` — a JSON API gated by `admin_api`
  AND `admin_token`; disabled (404) otherwise.
- **JARM (JWT-secured authorization response mode).** `response_mode`
  `jwt` / `query.jwt` / `form_post.jwt` / `fragment.jwt` return a
  signed RS256 JWT carrying the code/state instead of query
  parameters. Full FAPI 2.0 compliance is NOT claimed.
- **CIBA (OIDC Client Initiated Backchannel Authentication).**
  `POST /oauth/bc-authorize` + the `urn:openid:params:grant-type:ciba`
  grant, with the app-provided `with_ciba_authenticator` hook
  (Approve/Deny/Pending; no hook means pending until expiry) and
  signed client notifications. The protocol plus the hook — the
  out-of-band user authentication belongs to the app.

### Documented blocks (attempted, not faked)

- **mTLS certificate-bound tokens (RFC 8705).** Blocked: laravel-rust
  0.1.4 exposes only the socket address to handlers — no TLS peer
  certificate, so neither `tls_client_auth` nor certificate-bound
  tokens can be implemented. A header-based substitute would be
  forgeable. Documented in `src/mtls.rs`; `tls_client_auth` is never
  advertised; the `tls_client_auth_subject_dn` column on
  `oauth_clients` is reserved.
- **SAML2 bearer grant (RFC 7522).** Blocked: no XML canonicalization
  (C14N) / XMLDSig crate is available in the registry this workspace
  builds from, and hand-rolled C14N risks accepting forgeries. An
  unverified assertion is worse than no grant. Documented in
  `src/saml.rs`; the grant URN is never advertised.

### Not implemented, by design

- **Implicit grant and password grant.** Deprecated; they stay out
  permanently (OAuth 2.1 removes both).

### Fixed

- `admin_stats` passed `u64::MAX` as a SQL LIMIT, which SQLite
  rejects — `list_audit_events` now treats `u64::MAX` as "no limit"
  and skips the clause.
- The authorize view's scope checkboxes used `name="scope"`, which
  the framework's form parser cannot read as a `Vec<String>` — a
  browser submitting the consent form got a validation redirect
  instead of a code. Renamed to `name="scope[]"`.

### Migrations

- `2026_12_03_000015` — `oauth_audit_log`, `oauth_consents`,
  `oauth_registration_tokens`, `oauth_client_assertion_jtis`,
  `oauth_dpop_nonces`, `oauth_ciba_requests`; new columns on
  `oauth_clients` (`jwks_uri`, `jwks`, `token_endpoint_auth_method`,
  `grant_types`, `response_types`, `sector_identifier_uri`,
  `frontchannel_logout_uri`, `backchannel_logout_uri`,
  `post_logout_redirect_uris`, `tls_client_auth_subject_dn`),
  `oauth_auth_codes` (`dpop_jkt`, `authorization_details`,
  `resource`, `acr`), `oauth_access_tokens`
  (`authorization_details`, `resource`, `act`, `acr`, `amr`).

## Unreleased — rich features (2026-12-03)

The secure core from the hardening pass, made genuinely rich
featured. Every feature below is opt-in or backwards compatible:
opaque tokens stay the default, OIDC only happens when the `openid`
scope is requested, and no existing public signature changed (new
methods were added alongside the old ones).

### Added

- **JWT infrastructure.** `jsonwebtoken` 9 + `rsa` 0.9, RS256
  signing, a `kid` that is the RFC 7638 thumbprint of the key, and a
  JWKS at `GET /.well-known/jwks.json` (app root). Key management:
  `jwt_private_key_pem` / `jwt_public_key_pem`
  (`PASSPORT_JWT_PRIVATE_KEY_PEM` / `PASSPORT_JWT_PUBLIC_KEY_PEM`);
  with no key configured an ephemeral RSA-2048 pair is generated
  lazily on first use and a warning is logged — it rotates on every
  restart, so production must set a key.
- **OpenID Connect.** The `openid` scope (always valid, a protocol
  scope rather than a resource permission) gets an RS256 `id_token`
  on code exchange and on refresh: `iss` (`issuer`, default
  `http://localhost:8000` — set it to the app base URL),
  `sub`/`aud`/`exp`/`iat`, `auth_time`, and `nonce` (stored on the
  auth-code and access-token rows). UserInfo at `GET/POST
  /oauth/userinfo` (at least `sub`; an app hook
  `Passport::with_userinfo_claims` adds profile claims — the
  framework's user exposes only an id, so the hook is the only way
  to return `name` or `email`) and a discovery document at
  `GET /.well-known/openid-configuration`.
- **JWT access tokens, opt-in.** `access_token_format`
  (`PASSPORT_ACCESS_TOKEN_FORMAT`, default `opaque`); with `"jwt"`,
  access tokens are RS256 JWTs (`iss`, `sub` or `null`,
  `client_id`, `scope`, `exp`, `iat`, `jti`). The row is still
  written (the `jti` is the id), so revocation works exactly as
  before, and validation accepts both shapes regardless of the
  setting — switching formats does not invalidate issued tokens.
  Refresh tokens stay opaque.
- **Client management and per-client config.**
  `list_clients(user_id)`, `update_client(id, name, redirect_uris)`,
  `rotate_client_secret(id)` (the plaintext is shown once, like at
  creation), and `create_client_with_options` /
  `create_public_client_with_options` taking a `ClientOptions`
  (optional `access_token_minutes`, `refresh_token_minutes`,
  `allowed_scopes`). Per-client lifetimes override the server-wide
  config; `allowed_scopes` narrows the global scope list.
- **Device authorization grant (RFC 8628).** `POST
  /oauth/device/code` (client authenticated) returns the device/user
  code pair with `verification_uri` and `verification_uri_complete`,
  `expires_in` and `interval`; `GET/POST /oauth/device` is the
  approval page; the token endpoint polls with
  `grant_type=urn:ietf:params:oauth:grant-type:device_code`
  (`authorization_pending` / `slow_down` / `expired_token` /
  `access_denied`). Only hashes of the codes are stored.
- **Pushed authorization requests (RFC 9126).** `POST /oauth/par`
  (client authenticated) validates and stores the authorize
  parameters and returns a single-use `request_uri`
  (`urn:ietf:params:oauth:request_uri:…`, 60s by default) that
  `GET /oauth/authorize` resolves into a normal authorize flow
  (PKCE and OIDC nonce included). Advertised in discovery as
  `pushed_authorization_request_endpoint`.
- **DPoP (RFC 9449).** The token endpoint accepts an optional `DPoP`
  proof; a valid proof binds the issued token to the proof's
  RFC 7638 thumbprint (`cnf.jkt` on the row, `token_type: DPoP`,
  `cnf` in introspection and in JWT access tokens). A bound token
  refreshes only with a proof for the same key. Resource access uses
  `require_passport_dpop` — a standalone middleware, attached
  instead of the bearer one, which requires the proof's `ath` to
  match the token and its key to match `cnf.jkt`. A bound token
  presented as `Bearer` is rejected.

### Changed

- The `AccessToken` result type gained a `dpop_jkt` field
  (`Option<String>`), and `TokenPair.token_type` is `"DPoP"` for a
  bound token (otherwise `"Bearer"` as before). Both are additive.
- `introspect` reports `token_type: DPoP` and `cnf: {jkt}` for a
  bound token. `purge_expired` also deletes expired device codes,
  PAR requests, and used DPoP proof ids.

### Known limits

- DPoP proofs are RS256 and ES256; the `dpop_jkt` authorize
  parameter (RFC 9449 §10) binds the authorization code to the
  client key; the server issues `DPoP-Nonce` values. `ath` is
  the hash of the access token, checked on resource access only —
  verified against RFC 9449 §4.2/§4.3, not the hash of the
  authorization code at the token endpoint. All documented in the
  README and in `src/dpop.rs`.
- A resource server that verifies a JWT access token's signature
  offline without checking revocation will accept a revoked token
  until it expires. Revocation lives in the database, not in the
  token.
- ID tokens minted on refresh take their `nonce`/`auth_time` from
  the access token being rotated; tokens issued before the OIDC
  migration have neither, so their refreshed ID tokens omit them.

### Migrations

- `2026_12_03_000009` — `nonce` and `auth_time` on
  `oauth_auth_codes` and `oauth_access_tokens` (OIDC).
- `2026_12_03_000010` — `access_token_minutes`,
  `refresh_token_minutes`, `allowed_scopes` on `oauth_clients`
  (per-client config).
- `2026_12_03_000011` — `oauth_device_codes` (device grant).
- `2026_12_03_000012` — `oauth_par_requests` (PAR).
- `2026_12_03_000013` — `dpop_jkt` on `oauth_access_tokens`.
- `2026_12_03_000014` — `oauth_dpop_jtis` (used DPoP proof ids).

## Unreleased — hardening (2026-12-03)

A full read of the crate plus a hostile audit pass found 39
issues; all are fixed here. Behaviour changes are breaking for
anyone who relied on the old, insecure behaviour — this is a
pre-release crate, so no version bump accompanies them.

### Security

- **Refresh-token reuse revokes the family (Critical).** Every
  refresh token now belongs to a family (`family_id`,
  `replaced_by`, `revoked_at` on `oauth_refresh_tokens`). Reusing an
  already-rotated refresh token revokes the whole family after a
  configurable grace window (default 10s, for a client that retried
  and missed the new pair). The grace window rotates from the
  successor token rather than returning the already-issued pair
  (only its hash is stored). Explicit revocation does not cascade
  to the family. `refresh_reuse_revokes_family` (default `true`)
  is the kill-switch.
- **Atomic rotation and exchange (High).** Code exchange and refresh
  rotation are now a conditional-update claim plus pair issuance in
  one transaction, so two concurrent exchanges of one code cannot
  both succeed and a failure cannot leave a code claimed with no
  pair issued. A failed exchange no longer burns the code —
  validation runs before the claim.
- **PKCE mandatory for public clients (High).** A public client must
  send an `S256` challenge at authorize; a missing challenge,
  `plain`, or an unknown method is refused. `plain` is rejected
  everywhere. `pkce_mode` (`public` / `all` / `off`) controls the
  requirement; a per-client `pkce_required` column (migration
  000007) overrides the server default.
- **Session re-validated on authorize (High).** The authorize routes
  run behind the framework's `Authenticate` middleware, so a
  session invalidated after login cannot authorize. Guests are sent
  to the login page (or get a 401 with no login page configured).
- **Revocation authenticates the client (High).** `POST
  /oauth/revoke` requires client credentials and a client may revoke
  only its own tokens (200 either way, no existence leak). Revoking
  a refresh token also revokes its access token.
- **Cross-client refresh cannot burn the victim's token.** The
  client check runs before the claim.
- **No token in `Debug` output.** `TokenPair` has a hand-written
  redacting `Debug` impl.
- **Audit logging.** Issuance, rotation, revocation, and reuse are
  logged through the `log` crate; token values are never logged.
- **Storage errors are not echoed.** A database failure answers
  `server_error` with a fixed description; the detail is logged
  server-side only.

### Changed

- **Authorize request bound to the session.** The GET stashes the
  request in the session; the POST reads it back and ignores the
  hidden form fields, so tampering cannot change the client,
  redirect URI, scopes, or PKCE challenge.
- **Input validation.** Redirect URIs must be `https` (or `http` on
  localhost), with no fragment and no duplicates; names, scopes,
  and credentials are length-capped before hashing; token lifetimes
  cannot overflow.
- **Rate limiting.** The token, revoke, and introspect routes are
  throttled (`token_rate_limit_per_minute`, default 60/min).
- **No-store on token responses.** Token and introspection responses
  carry `Cache-Control: no-store` and `Pragma: no-cache`.
- **Secrets hidden by default.** `passport:client` and
  `passport:token` print `hidden` unless passed `--show-secret` /
  `--show-token`.
- **Personal-access tokens are client-scoped.** A personal-access
  client cannot mint tokens for another user.
- **Revoking a client revokes its tokens.** `revoke_client` now
  cascades to the client's tokens and codes.
- **Purge keeps the reuse tripwire.** A revoked refresh token is
  deleted only once expired, and an access token is deleted only
  once no live refresh token references it (the refresh token reads
  its client, scopes, and user from that row on rotation).
- **Indexes and foreign keys** on the token tables (client, user,
  expiry, and the refresh-token link), so the lookups and purge no
  longer full-scan.
- **Random tokens via `getrandom` directly** (the framework's
  `str::random` panics on RNG failure); failures are now a
  `Storage` error instead of a panic.
- **Malformed credentials are a parse error.** A malformed Basic
  header or a non-numeric form `client_id` answers `invalid_request`
  with a parse message, not "client_id is required".
- **Doctests run.** The six ignored doctests are now `no_run`
  examples that compile.

### Migrations

- `2026_12_03_000005` — `family_id`, `replaced_by`, `revoked_at`
  on `oauth_refresh_tokens` (backfilled, then `family_id` NOT NULL).
- `2026_12_03_000006` — `family_id` on `oauth_access_tokens`
  (backfilled from the token id, then NOT NULL).
- `2026_12_03_000007` — `pkce_required` on `oauth_clients`.
- `2026_12_03_000008` — indexes and cascading foreign keys on the
  token tables.

## 0.1.0 — 2026-12-02

- OAuth2 authorization server: clients (confidential and public),
  authorization codes with PKCE (`S256` and `plain`), the
  client-credentials grant, the refresh-token grant with rotation,
  and personal access tokens.
- Token storage in `oauth_clients`, `oauth_access_tokens`,
  `oauth_refresh_tokens`, and `oauth_auth_codes`; only SHA-256 hashes
  of tokens, codes, and secrets are stored.
- HTTP routes under `/oauth` by default: `GET/POST /oauth/authorize`
  (consent screen with a MiniJinja view), `POST /oauth/token`,
  `POST /oauth/revoke` (RFC 7009), `POST /oauth/introspect`
  (RFC 7662).
- Middleware: `authenticate_with_passport` (bearer token → validated
  `AccessToken` in the request extensions) and
  `require_passport_scope(scope)` (scope check on the token).
- Commands: `passport:client`, `passport:token`, `passport:purge`.
- Scopes are allow-listed in config; unknown scopes are
  `invalid_scope`. No password grant, by design.
