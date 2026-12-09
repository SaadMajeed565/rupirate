# Review notes for DOCUMENTATION.md

These notes are for the maintainer, not the reader. They record what the
correction pass changed and why, what could not be verified against the code,
and the decisions only the user can make. Nothing here belongs in the public
docs.

## Second external review — round 2 (2026-12-03)

The user approved the design in `REVIEW-DESIGN.md` as written and asked for
Stages 2 (code), 3 (packaging), and 4 (docs). The design is the spec; the
recommendations used were: reject bare redirect schemes, flag-only for the
resource-server audience check (no server-side audience check), drop custom
UserInfo claims, docs-only for key rotation, and no client-auth lockout
(proposal only, below). All work is local; nothing was pushed.

### Changes made

- **Redirect URIs (RFC 8252).** `valid_client_redirect_uri(uri, is_public)`
  in `src/passport.rs`: reverse-domain private-use schemes for public
  clients only (scheme must start with a letter, contain only scheme
  characters, and contain a dot), bare schemes rejected, `http://[::1]`
  allowed, dangerous schemes (`javascript:`, `data:`, `file:`,
  `vbscript:`), fragments, whitespace, and plain `http` on non-loopback
  hosts rejected. `allows_redirect_uri` in `src/models.rs` matches a
  loopback redirect URI ignoring the port, but the host must match exactly
  (`localhost`, `127.0.0.1`, `[::1]` are distinct). Tests at creation and
  authorize time. The mobile example in DOCUMENTATION.md now uses
  `com.example.app:/callback` (a bare `myapp://callback` is rejected).
- **Introspection resource-server flag.** Migration 000017 adds
  `resource_server` (boolean, default false) to `oauth_clients`;
  `Client` / `ClientRow` / `ClientOptions` fields and
  `set_client_resource_server(id, bool)`. A resource-server client may
  introspect another client's token; otherwise a token only answers to
  its own client, as before. Cross-client introspection is recorded as
  the audit event `cross_client_introspection`. The server does NOT
  check the token's audience — the resource server must check `aud` and
  `scope` in the response itself. This is a deliberate limitation,
  documented in README.md and DOCUMENTATION.md.
- **UserInfo.** Now requires the `openid` scope (403
  `insufficient_scope`); a token with no user still gets 401 first, so
  a client-credentials token is refused with 401 as before. Hook claims
  are filtered by the OIDC scope mapping (`filter_userinfo_claims` in
  `src/passport.rs`, `sub` always kept, custom claims dropped). A
  DPoP-bound token requires a valid proof via the shared helper
  `validate_dpop_for_token` in `src/dpop.rs` (also used by
  `require_passport_dpop`, no duplicated logic); presented as a plain
  bearer token it gets 401 `invalid_dpop_proof`. The user validator
  hook runs too (401 for an invalid user). One integration test per
  change. The existing `oidc_userinfo_returns_sub_and_hook_claims`
  test was updated, not weakened: it now uses an app with the OIDC
  scopes configured (`create_with_oidc_scopes`) and a token carrying
  `openid profile email`, so its hook claims are released under the
  new rule. The scope in the authorize URL is percent-encoded
  (`openid%20profile%20email`); a literal space makes the test
  request URI invalid.
- **Code replay.** Migration 000018 adds a nullable `family_id` to
  `oauth_auth_codes`, written back in the same conditional update
  that claims the code (atomic). Both replay paths revoke the family
  and record `auth_code_replay_detected`: sequential (row already
  revoked) and concurrent (conditional update affects zero rows —
  the row is re-read to get the family the winning exchange wrote).
  A code with no family just returns `InvalidGrant`. A replay from
  a different client also revokes the family (RFC 6749 §4.1.2).
  Test: replay revokes the original access + refresh tokens and
  records the audit event.
- **Key rotation honesty.** Rustdoc on `add_signing_key` /
  `retire_signing_key` now states the keys live only in the running
  process (lost on restart, not shared across instances) and points
  to the config procedure (`PASSPORT_JWT_PRIVATE_KEY_PEM` +
  `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM` and a restart). Docs
  only; no behaviour change. DOCUMENTATION.md says the same.
- **Smaller fixes.** `load_keypair` (`src/jwt.rs`) tries PKCS#8
  then PKCS#1 and the error message mentions both; unit test loads
  the same key in both forms and checks the kid matches. The
  `require_passport_scope` rustdoc example matches on
  `token.user_id` instead of `unwrap_or(0)`. The GET/PUT/DELETE
  `/oauth/register/{client_id}` routes are throttled when
  `rate_limit > 0`, like POST `/register`. Test with a
  3-per-minute limit: register + 2 reads succeed, the third read
  is 429. (Routes with equal throttles share each client's count —
  confirmed by reading the framework's `Throttle` implementation.)
- **Packaging.** `Cargo.toml` gains an explicit `include` list
  (src, database/migrations, resources/views, build.rs, README,
  CHANGELOG, DOCUMENTATION, LICENSE). `build.rs` is real (it tells
  cargo to re-run when the migrations change); there is no `views/`
  or `migrations/` at the crate root — the views are in
  `resources/views` (embedded by `laravel::embed!`) and the
  migrations in `database/migrations` (embedded by `migrations!`).
  Verified with `cargo package --list` (45 files). The
  workspace-inherited version/edition/license are unchanged; the
  README notes the standalone-release requirement. This file moved
  out of the crate to the workspace root. CHANGELOG.md was cleaned
  for public readers (no internal jargon, grouped
  Added/Changed/Fixed/Security) and gained a round-2 section.
- **Docs.** DOCUMENTATION.md updated for every behaviour changed:
  redirect-URI rules in Concepts/Clients, the mobile example fixed
  to `com.example.app:/callback`, introspection + resource-server
  client, UserInfo scope filtering + DPoP + `openid` requirement
  (in "See who signed in" and Hooks), code-replay revocation (new
  subsection in Refresh tokens, plus a line in Security), key
  rotation in-memory note. README.md (136 lines) updated: the
  standalone-release note, the introspection limitation line, the
  new behaviours, and the migration count corrected 16 → 18.

### Audit, advisories, and dependency versions

- `cargo audit` (0.23.0, run with `--no-fetch --no-yanked` because
  the plain run floods stderr with crates.io yanked-check timeouts):
  **3 vulnerabilities** across the whole workspace (780 crate
  dependencies) — calamine 0.38.0 RUSTSEC-2026-0628 (high, fix
  ≥0.39.0), lopdf 0.35.0 RUSTSEC-2026-0187 (high, fix ≥0.42.0),
  **rsa 0.9.10 RUSTSEC-2023-0071 (medium, fix ≥0.10.0)** — plus
  9 warnings (8 unmaintained, including chrono 0.4.45, and 1
  unsound rand 0.7.3). calamine and lopdf are not passport
  dependencies (they come from other workspace crates); rsa is.
- **RUSTSEC-2023-0071 (rsa, Marvin attack): not reachable in
  passport.** The crate does no RSA decryption anywhere (only
  AES-GCM decryption of stored client secrets). rsa 0.9.10 is used
  only for key generation and PEM encode/decode in `src/jwt.rs`;
  RS256 signing/verification goes through `ring` inside
  jsonwebtoken 9.3.1, not the `rsa` crate. The advisory now has a
  fix: **rsa 0.10.0 stable shipped 2026-11-08** (verified via the
  crates.io API; default/max stable 0.10.0, not yanked), so the
  advisory is closable by upgrading. Upgrading is a breaking
  rewrite (crypto-bigint, edition 2024, MSRV rust 1.87,
  PKCS#1 v1.5 behind a `pkcs1v15` feature); API compatibility of
  the `src/jwt.rs` calls (`RsaPrivateKey::new`, `to_pkcs8_pem`,
  `from_pkcs8_pem`, `RsaPublicKey::from_public_key_pem`) was NOT
  verified. The workspace toolchain (rustc/cargo 1.100.1)
  satisfies 0.10's MSRV. Whether to upgrade is a user decision —
  do not upgrade silently.
- `cargo outdated` is **not installed** (and was not installed).
- **aes-gcm 0.11.1 and getrandom 0.4.3 are confirmed real, current,
  non-yanked stable releases** on crates.io (aes-gcm 0.11.1
  published 2026-08-21; getrandom 0.4.3 published 2026-06-17);
  both resolve as passport's direct dependencies in `Cargo.lock`
  and neither appears in the audit output.

### What was verified and how

- Full suite (`cargo test -p rupirate-passport`, default features)
  and verify-only suite (`cargo test -p rupirate-passport
  --no-default-features --features verify-only`) — see the final
  report for the exact commands and counts. `cargo check
  --all-targets` clean; clippy and fmt checked as part of the run.
- Race tests (`concurrent_double_exchange_only_one_succeeds`,
  `concurrent_double_refresh_only_one_pair_survives`) ran against
  **SQLite only**. Postgres could NOT be run: there is no Postgres
  on this VM (no `postgres`/`pg_ctl` binary, no
  `/var/lib/postgresql`, no `postgresql.service`, no listener on
  port 5432, no postgres packages installed; the testbed `.env`
  uses SQLite). The earlier note that "Postgres 16 is back online"
  no longer holds on this VM. The race tests pass on SQLite; the
  Postgres claim from the earlier round is not re-verified here.
- The `cargo package --list` output was read to verify the
  `include` list (45 files, all 18 migrations, all 3 views,
  `build.rs`, docs, license, all of `src/`; `tests/` excluded).
- The throttle's shared-count behaviour and 429 + `Retry-After`
  were confirmed by reading the framework's `Throttle`
  implementation (`laravel-rust-http-0.1.4/src/http/middleware/
  throttle.rs`), not just by the test.

### Could not verify

- Whether rsa 0.10's API is compatible with the `src/jwt.rs`
  calls (see above). Not attempted; it is a rewrite, not a bump.
- OIDC conformance: not run (same block as before — the suite
  needs a running OP and the testbed does not compile).
- Whether `request.parse::<RegisterForm>()` accepts an
  `application/json` body (carried over from the earlier notes).

### Decisions the user needs to make

- **rsa 0.10 upgrade?** RUSTSEC-2023-0071 is closable by upgrading
  rsa 0.9.10 → 0.10.0, but it is a breaking rewrite (edition 2024,
  MSRV 1.87, PKCS#1 v1.5 behind a feature). The Marvin attack is
  not reachable in passport, so there is no urgency. Upgrade, or
  accept the advisory as not applicable?
- **Client-auth lockout (proposal only, NOT implemented).** The
  review proposed locking out a client after repeated failed
  client-auth attempts. Suggested shape: count failed
  authentications per client id (not per IP, so one bad client
  cannot lock out others behind a shared IP), lock the client for
  a fixed window (for example 15 minutes) after a threshold (for
  example 10 failures in 10 minutes), return `invalid_client`
  with a `Retry-After` while locked, and record an audit event.
  Open: the threshold and window, whether the lockout is
  per-client-id or per-(client-id, IP), whether it covers all
  client-auth methods or only `client_secret_basic`/`post`, and
  whether a lockout should also revoke the client's tokens.
  Needs the user's call before any code is written.
- Admin client management, per-client PKCE method, consent-screen
  customization, OIDC conformance, and mTLS/SAML2: carried over
  from the earlier notes above.
- Brand rename (rupirate is taken on GitHub; laroxide is the
  user's preferred name, not yet chosen): blocks the rename and
  any crates.io release.

## Claims changed and why

### Contradictions

- "Tokens for scripts" and "Protecting your API" said users cannot revoke
  their own tokens with a session. That was wrong. "Your users' tokens"
  documents the session-based endpoints (`GET /oauth/tokens`,
  `POST /oauth/tokens/{id}/revoke`, and the authorized-apps pair). Both
  sections now link to "Your users' tokens".
- The Laravel comparison table said `actingAs` and `skipsAuthorization` are
  "Not built yet". Both exist now: `acting_as(user_id, scopes)` (test-only)
  and `skip_consent` on the client (first-party only). The table maps them.
  `hashClientSecrets` maps to hashed by default, AES-256-GCM-encrypted when
  `PASSPORT_SECRET_ENCRYPTION_KEY` is set.
- The admin section linked to "Open questions" for missing create/revoke/
  disable client endpoints. The admin API is read-only. The section now says
  so plainly and points at `create_client` / `revoke_client` from code. The
  dangling link is gone.
- The rename was mentioned at the top and in Upgrade, while Upgrade claimed
  to be the only place. Only a one-line pointer remains at the top ("Not on
  crates.io yet. Install from a path dependency, see Upgrade."). The details
  live in Upgrade only.
- The "Open questions" section was deleted from the public docs. The public
  facts that remain are in "What it does not do": conformance not yet
  validated, mTLS and SAML2 not supported, with the reasons. Everything else
  that was unresolved moved to this file.

### Restored content

- "Which flow do I need?" table restored at the top of "What is OAuth2?",
  8 rows, each linking to its section.
- Configuration prose replaced with a 29-field table (key, env var, default,
  meaning), verified against `src/config.rs`. A leftover block of the old
  prose after "Rotate the signing key" (Client secrets, Default scopes,
  Refresh behavior, Device and PAR, Subjects, Token exchange, Registration
  and admin) was deleted as duplication. The table and the JWT client auth
  section already cover it.
- New "Reference" section with four tables, all verified: Routes (30 routes,
  from `src/provider.rs`), Token endpoint grants (6, from `src/http.rs`),
  Errors (from `PassportError::oauth_error()` in `src/passport.rs`), CLI
  commands (from `src/commands.rs`).
- "What it does not do" restored: no password grant, no implicit grant, no
  mTLS, no SAML2 bearer, no conformance claim. The account-suspension note
  now describes the `user_validator` hook instead of saying no check exists.
- Security points restored as callouts: revoke all tokens on password change
  (`revoke_all_for_user`), exact redirect URI matching (https only, http only
  on localhost, no fragment), no-store headers on token responses,
  constant-time comparisons, authorize page HTML-escaping, SQLite-vs-Postgres
  concurrency caveat.
- Token exchange rules expanded: scope subset (wildcards count, empty
  inherits the subject's), subject live and unrevoked and belonging to the
  calling client with a still-valid user, DPoP-bound subject needs a same-key
  proof (new token inherits the binding when no proof is given), only
  access-token types accepted, resource subset-checked and inherited, actor
  chain nested as `{"sub": actor_sub, "act": [previous]}` and stored on the
  new token's row, no actor token means `act` is None and the subject's
  previous chain is not carried over.
- DPoP proof construction explained (header `typ` exactly `dpop+jwt`, `alg`
  RS256/ES256 only and matching the key type, `jwk` required with no
  private-key members; claims `htm`, `htu`, `iat`, `jti` all required, `iat`
  window 300s past / 60s future, `jti` non-empty, at most 128 chars,
  single-use, TTL 360s; `ath` only checked on resource access, not at the
  token endpoint; `nonce` optional but must be server-issued if present;
  proof length cap 8192; errors 400 `invalid_dpop_proof` + `DPoP-Nonce` at
  the token endpoint, 401 + `WWW-Authenticate: DPoP` on resource access)
  plus a real RS256 Rust example mirroring `tests/package.rs:2904-2941`.
- Logout URIs: set via dynamic registration fields or the service method
  `set_client_logout_uris(id, frontchannel_logout_uri, backchannel_logout_uri,
  post_logout_redirect_uris)` (passport.rs:4249). Not via `update_client`,
  `update_client_options`, or `create_client`. Handler behavior described
  (revokes tokens, POSTs a signed logout token best-effort with a 5s timeout,
  redirects only on an exact match, renders a logged-out page with a hidden
  iframe per front-channel URI).
- Consent screen mock now matches the real view
  (`resources/views/authorize.html`): heading "Authorize {client_name}",
  scope checkboxes checked by default with the scope name in bold and the
  description after it, Authorize/Deny buttons. The docs state plainly it
  cannot be customized through any Passport API, and that `authorize_post`
  ignores the hidden form fields and reads from the session (only `decision`
  and the checked `scope[]` come from the POST).

### Technical errors fixed

- Signing key: `openssl genrsa 2048` replaced with
  `openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out
  private-key.pem`. The code only calls `RsaPrivateKey::from_pkcs8_pem`
  (`src/jwt.rs:89-102`), so a PKCS#1 PEM (`BEGIN RSA PRIVATE KEY`) fails.
  A literal `\n` in the env var does not work: the PEM string is copied
  verbatim with no conversion anywhere in the crate. The docs now use
  `export PASSPORT_JWT_PRIVATE_KEY_PEM="$(cat private-key.pem)"` (real
  newlines). Exception: `jwt_additional_public_keys_pem` accepts a JSON
  array, where serde_json decodes JSON `\n` escapes.
- Middleware: axum `.layer(middleware::from_fn(...))` replaced with the
  framework's `.middleware(...)` (testbed `src/routes/api.rs:37`).
  `require_passport_scope` takes an owned `String`, not `&str`
  (`src/middleware.rs:170-175`). `list_notes` now imports `Request`,
  `Response`, and `AccessToken`.
- Client API: `list_clients(Some(42))` corrected to `list_clients(42)` (it
  takes `i64`, passport.rs:1868). `find_client(1)` noted as returning
  `Option<Client>`. `ClientOptions` examples end with
  `..Default::default()` (it implements `Default`, 4 fields, all `Option`).
  `personal_access_token` and `client_credentials` return
  `Result<_, PassportError>`, not `laravel::Result`, so the snippets use
  `.map_err(|e| laravel::Error::msg(e.to_string()))?`. There is no
  `From<PassportError>` for `laravel::Error` anywhere in `src/`.
- "Managing clients" gained a "Create from code" subsection showing
  `create_client`, `create_public_client`, and
  `create_client_with_options` with their real signatures.
- CLI: `passport:client` has no `--public` flag. Public clients are made
  through dynamic registration with `token_endpoint_auth_method` set to
  `none`, or from code with `create_public_client`. `passport:token`
  requires `--user`, `--client`, and `--name`, and needs `--show-token` to
  display the token. `passport:audit` has no flags and prints the 20 most
  recent events; filtering is via `list_audit_events` from code.
- Dynamic registration: the docs show form fields, not a JSON body.
  `RegisterForm` is `#[laravel::input]` with all fields `Option<String>`;
  list fields are space- or comma-separated strings. The response has
  `client_id` as a STRING, `client_secret` present (null for public
  clients), `client_id_issued_at` and `client_secret_expires_at` as
  numbers (the latter always 0). Only `redirect_uris` is required.
- Row deletion claims: authorization codes are MARKED `revoked = true`, not
  deleted (purged later). Device codes are deleted on a successful poll.
  CIBA rows are deleted when the pair is issued. PAR rows are deleted when
  used. The docs now word each accordingly.
- Rate limiting: the old "per client, by IP address" is wrong. The throttle
  key is the client IP address (the framework keys by the authenticated user
  id when one is resolvable, but the machine routes have no session, so in
  practice the key is the IP). No client id is ever in the key. Different
  clients behind one IP share a bucket; one client from different IPs gets
  separate buckets. All 7 throttled routes share one counter. Over the limit
  the server answers 429 with a `Retry-After` header.
- Introspection example: `client_id` and `user_id` are NUMBERS, and there
  is no `username` field in the `Introspection` struct (passport.rs:385-415).
- PKCE: a per-client `pkce_required` column exists in the data model
  (`Client.pkce_required: Option<bool>`, models.rs:29-31). `Some(true)`
  forces PKCE on, `Some(false)` turns it off even under mode `all`, `None`
  follows the server mode. There is NO public service method to set it.
  The docs say to set the column directly.
- `dpop_jkt` at authorize time binds the issued code to that key. The old
  wording ("require DPoP for a client by setting its `dpop_jkt`") was
  corrected to this meaning.
- Secrets: `client_secret_jwt` is only advertised when
  `PASSPORT_SECRET_ENCRYPTION_KEY` is set. Without the key, new secrets are
  SHA-256 hashes and a standard client signing with the raw secret fails.
  The full caveat lives once in Security; the JWT client auth section links
  to it.

### Quality fixes

- `SPLIT_CODE` renamed to `AUTH_CODE` everywhere (7 placeholder occurrences)
  and explained once.
- Comma splices fixed across the doc, including lines that started with a
  stray `, the...` after the em-dash removal, the Testing section splice,
  and two more in "Protecting your API" and "Mobile app or SPA".
- Duplication removed: the Quickstart is the minimal path and the full
  walkthrough; "Web app with login" adds only what is new (prompt options,
  consent, logout) and links back for PKCE, the ID token check, and UserInfo.
  The leftover Configuration prose after "Rotate the signing key" was
  deleted (the table covers it). The JWT revocation caveat and the
  `client_secret_jwt` caveat are stated once in Security and linked from the
  JWT sections.
- Quickstart is now copy-pasteable end to end: generating `state` and
  `nonce`, the PKCE pair, saving all three in the session (labelled
  `session_set` stub), building and returning the redirect response, plus
  the callback. Every app-specific piece is a clearly labelled stub with a
  signature (`session_get` / `session_set`, `load_user`, CIBA
  `lookup_decision`). No undefined function is left without a STUB comment.
- Key rotation example added (add_signing_key, current_signing_kid,
  retire_signing_key) with the order of operations and when it is safe to
  retire the old key. Key rotation and password-change revocation added to
  the production checklist.
- Internal links: `#par--dpop` fixed to `#par-dpop` in 3 places. All 46
  internal links were checked against the 91 headings and resolve.

## What was verified and how

- The DPoP Rust example was compiled and run as written, extracted verbatim
  from the docs into a standalone crate in /tmp (never in the repo). Both proofs (token endpoint
  without `ath`, resource request with `ath`) sign, decode, and verify
  against a fresh RSA-2048 keypair, and the `ath` value matches
  base64url(SHA-256(token)). Deps used: jsonwebtoken 9, serde 1 (derive),
  base64 0.22, sha2 0.10, rand 0.8. The test harness used the `rsa` crate
  only to generate the keypair; the doc example itself does not need it.
- Method signatures, config keys, routes, CLI flags, error codes, and row
  lifecycle claims were checked by reading `src/passport.rs`,
  `src/http.rs`, `src/config.rs`, `src/provider.rs`, `src/middleware.rs`,
  `src/models.rs`, `src/commands.rs`, `src/jwt.rs`, `src/dpop.rs`,
  `src/lib.rs`, the 16 migration files, `resources/views/authorize.html`,
  and the testbed (`~/workspace/rupirate-testbed/src/routes/api.rs`,
  `src/app.rs`). Four verification subagents read the code independently
  and their findings were re-checked by hand before the docs were changed.
- Internal links were checked with a script (GitHub-style anchors): 46
  links, 91 headings, 0 missing.
- Final checks: 0 em-dashes, 0 `SPLIT_CODE`, 0 "Open questions", no internal
  jargon ("tier-2", test counts, "verified against the code",
  "if this file is stale"). Example values are consistent
  (https://auth.example.com, https://app.example, client 1, user 42).

## Could not verify

- Whether `request.parse::<RegisterForm>()` accepts an
  `application/json` body with string values. The framework's `parse` is
  outside this crate, and the crate's own integration test sends form
  fields. A JSON body with arrays cannot map onto the `Option<String>`
  fields. The docs show form fields. JSON support is unverified.
- Whether the UserInfo handler validates the bearer token internally. The
  provider attaches no middleware to the userinfo routes, and the handler's
  internal validation was not confirmed.
- The in-handler auth details of `register_get`, `register_update`, and
  `register_delete` beyond the Bearer registration-token requirement.
- Whether the framework supports overriding the `passport::authorize`
  view. The docs say there is no Passport API to customize the consent
  screen; the only documented route is turning Passport's routes off and
  writing your own authorize handlers.
- The exact throttle key in the framework's `Throttle` implementation. The
  provider uses plain `Throttle::per_minute(rate_limit)` with no `.by()`,
  `.bucket()`, or `.global()`, and the framework's default key is
  `|user:{id}` when an authenticated identity is resolvable, otherwise
  `|ip:{request.ip()}`. The docs say the key is the IP because the machine
  routes have no session. The framework's throttle code was not read line
  by line.
- Whether the Quickstart and other framework-dependent Rust snippets
  compile as written. They were verified by signature and route checks
  against the code, not by compiling. Only the DPoP snippet was compiled
  and run as written (see above).
- The `dpop_jkt` authorize-time binding storage was not fully traced beyond
  the field existing and being read at exchange.

## Decisions the user needs to make

- Admin client management: the admin API is read-only. Build
  create/revoke/disable client endpoints, or keep it read-only?
- Per-client PKCE: add a public `set_client_pkce` (or similar) service
  method, or leave the per-client opt-out as a direct column write?
- Consent screen customization: add an override hook or a view override,
  or keep the routes-off workaround as the only way?
- OIDC conformance: the suite has not been run. It needs a running OP, and
  the testbed does not compile (og-image error), so there is no server to
  point it at. Conformance is not claimed.
- mTLS and SAML2 remain blocked (the framework exposes no TLS peer
  certificate to handlers; no XML canonicalization/XMLDSig crate exists in
  the registry). These are documented as not supported, not faked.
