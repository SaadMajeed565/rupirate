# Stage 1 design: passport review fixes

Source of truth is the code. I read the relevant functions before writing this. No code is changed in this stage. This design covers every Stage 2 item, plus Stage 3 and Stage 4. Decisions the user must make are at the end.

## Ground rules

Backward compatible, additive, no breaking public signatures, no new required config, safe defaults. New behaviour is opt-in unless it fixes a security bug. Every code change gets a test in `tests/package.rs` (or `tests/unit.rs`). Full suite plus `verify-only` suite, and the race tests against Postgres if available. Nothing is claimed verified unless it was run.

## 1. Redirect URIs (RFC 8252)

### Current state (read from the code)

- `valid_redirect_uri` (`src/passport.rs:234`) accepts `https://`, `http://localhost`, and `http://127.0.0.1` only. It rejects fragments and whitespace. It does not accept `http://[::1]` or any custom scheme.
- `allows_redirect_uri` (`src/models.rs:80`) is an exact string match against the client's registered URIs.
- `validate_client_input` (`src/passport.rs:1660`) calls `valid_redirect_uri` for every URI at creation, update, and dynamic registration. It does not know whether the client is public or confidential.
- The docs use `myapp://callback` as the mobile example (`DOCUMENTATION.md` lines 694, 731, 740, 746, 1480). That example is currently rejected at client creation. The mobile flow does not work as documented.
- `valid_redirect_uri` is also used for the JWKS URI (`src/passport.rs:4222`), the logout URIs (`src/passport.rs:4264`), and the sector identifier (`src/passport.rs:4296`). Those must stay `https` only.

### Design

Split the check. Keep `valid_redirect_uri` as the strict `https` / loopback check, and keep using it for the JWKS URI, logout URIs, and sector identifier. Add a new function for client redirect URIs that takes whether the client is public, for example `valid_client_redirect_uri(uri, is_public)`.

A client redirect URI is accepted when it passes the strict check, or when it is a private-use scheme and the client is public. A private-use scheme is any scheme that is not `http`, `https`, or a known dangerous scheme. It must be reverse-domain style: the scheme contains a dot, for example `com.example.app:/callback`. Confidential clients never get a private-use scheme, because a secret inside an app that can be claimed by any other app is not a secret.

Loopback: add `http://[::1]` to the strict check, alongside `http://localhost` and `http://127.0.0.1`, with any port. At authorize time, match loopback URIs ignoring the port (RFC 8252 section 7.3). That means `allows_redirect_uri` changes: when the requested URI is a loopback `http` URI, it matches a registered loopback URI with the same scheme, host, and path, whatever the port. Everything else, including custom schemes, still needs an exact match.

Always reject: `javascript:`, `data:`, `file:`, `vbscript:`, any URI with a fragment or whitespace, and plain `http` to a non-loopback host. Most of this is already rejected. The new code makes the scheme allowlist explicit instead of relying on the prefix checks.

`validate_client_input` needs to know whether the client is public. I will thread an `is_public` flag through it. The call sites already know: `create_client` is confidential, `create_public_client` is public, `update_client` looks the client up first, and dynamic registration (`src/passport.rs:4600`) determines it from whether a secret is being created. No new config.

### Decision: bare schemes

Recommendation: reject bare schemes such as `myapp://`. Only reverse-domain schemes (the scheme contains a dot) are allowed.

Tradeoff. A bare scheme can be claimed by any app on the device. A malicious app that registers the same scheme can intercept the authorization code. PKCE S256 is mandatory for public clients in this crate, so an intercepted code cannot be exchanged without the verifier, which the interceptor does not have. The worst case is therefore not token theft, it is a broken flow and a phishing surface. A reverse-domain scheme is unique by construction, which is why RFC 8252 section 7.1 recommends it. The cost is that the docs example must change from `myapp://callback` to `com.example.app:/callback`, and developers with an existing bare scheme must re-register. If you prefer bare schemes allowed, it is a one-line change (drop the dot requirement), and the docs example works unchanged.

### Files and tests

- `src/passport.rs`: new validation function, `validate_client_input` signature, the four call sites.
- `src/models.rs`: `allows_redirect_uri` gains the loopback port-ignoring match.
- `src/tests.rs`: unit tests for the URI function.
- `tests/package.rs`: integration tests at client creation (each accepted and rejected form, public and confidential) and at authorize time (loopback with a different port matches, a custom scheme must match exactly, a rejected URI is refused).
- Migration: none. Redirect URIs live in a JSON text column.
- Backward compatibility: every URI accepted before is still accepted. Loopback with a different port is newly accepted, which is the intended behaviour. Custom schemes are newly accepted for public clients. No existing client breaks.

## 2. Introspection: resource-server clients

### Current state

`introspect` (`src/http.rs:1915`) calls `passport.introspect(token)`, then replaces the response with `active: false` and clears every field when the token's client is not the calling client. A separate resource server therefore cannot validate tokens. The service method `introspect` (`src/passport.rs:3783`) already runs the `user_valid` check and returns the full `Introspection` struct, including `aud` (resource binding), `scope`, `token_type`, and `cnf`.

### Design

A new per-client flag, `resource_server`, default off.

- Migration `000017`: add a `resource_server` boolean column to `oauth_clients`, default false.
- `Client` (`src/models.rs`): a new public field `pub resource_server: bool`, following the `skip_consent` pattern.
- `ClientRow`: the same column.
- `ClientOptions` (`src/passport.rs:679`): a new `resource_server: Option<bool>` field, so it can be set at creation like `skip_consent`.
- Service method `set_client_resource_server(id, bool)`, modelled on `set_client_skip_consent` (`src/passport.rs:1957`): it looks the client up, updates the column, errors when the client does not exist.
- Behaviour: in the `introspect` handler, when the calling client has `resource_server` set, return the full introspection even when the token belongs to another client. When the flag is off, the current behaviour is unchanged.
- Audit: when a resource-server client introspects another client's token and it is active, record an audit event `cross_client_introspection` with the introspecting client id, the token's client id, and the user id.
- Audience and resource check: recommendation is no server-side restriction beyond the flag. The introspection response already carries `aud` (the resource the token is bound to) and `scope`, and the resource server is expected to check those itself. That is the standard OAuth2 pattern. A server-side restriction would need a per-client list of resources the resource server serves, which is a bigger feature. The docs will state that a resource server must check `aud` and `scope` before accepting a token. See the open questions if you want the per-client list instead.

### Files and tests

- `database/migrations/2026_12_03_000017_add_resource_server_to_oauth_clients.rs` (new).
- `src/models.rs`, `src/passport.rs`, `src/http.rs`.
- `tests/package.rs`: a resource-server client introspects another client's token and gets `active: true` with the right `client_id`; a normal client still gets `active: false`; the audit event is recorded.
- Backward compatibility: default off, so existing behaviour is unchanged. Additive only.

## 3. UserInfo

### Current state

`userinfo` (`src/http.rs:1783`) validates the bearer token, requires a user id, returns the hook claims with the server's `sub` winning. It does not check the `openid` scope, does not filter claims by scope, accepts a DPoP-bound token as a plain bearer token, and does not run the `user_valid` check. `userinfo_claims_for` (`src/passport.rs:1187`) returns the hook's object verbatim. `validate_token` (`src/passport.rs:3653`) returns the `AccessToken`, which carries `scopes` and `dpop_jkt`.

### Design

Four changes, all in the `userinfo` handler and one helper.

- Require the `openid` scope. After validating the token, check `token.token_can("openid")`. When it is not granted, answer 403 with `insufficient_scope`, in the OAuth2 error format, with `no-store` headers.
- Filter hook claims by granted scopes, using the OIDC standard mapping. `sub` is always included. The mapping is:
  - `profile`: `name`, `family_name`, `given_name`, `middle_name`, `nickname`, `preferred_username`, `profile`, `picture`, `website`, `gender`, `birthdate`, `zoneinfo`, `locale`, `updated_at`
  - `email`: `email`, `email_verified`
  - `address`: `address`
  - `phone`: `phone_number`, `phone_number_verified`
  - Claims the hook returns that map to no granted scope are dropped. Claims with no standard mapping (custom claims) are also dropped, because they map to no granted scope. The mapping will be documented in `DOCUMENTATION.md`. The filter lives in a new function, for example `filter_userinfo_claims(claims, scopes)` in `src/passport.rs`, so it is unit-testable.
- DPoP-bound tokens must not be accepted as plain bearer tokens. When `token.dpop_jkt` is set, require a valid DPoP proof with the same checks as `require_passport_dpop` (`src/middleware.rs:87`): the `DPoP` header carries a proof, `validate_dpop_proof` passes for this request's method and URL with `ath` equal to the hash of the presented token, and the proof's key thumbprint matches the token's `cnf.jkt`. Otherwise answer 401 with `invalid_dpop_proof` and a `WWW-Authenticate` header, matching the middleware. To avoid duplicating the logic, I will extract a shared helper used by both the middleware and the UserInfo handler, for example `validate_dpop_for_token` in `src/http.rs` or a method on `Passport`. The middleware keeps its exact behaviour.
- Run the `user_valid` check as introspection does. After getting the user id, call `passport.user_valid(user_id)` (it is `pub(crate)`, so the handler can call it). When the user is no longer valid, answer 401 `invalid_token`, matching what introspection reports as `active: false`.

These three behaviour changes (scope check, claim filtering, DPoP) apply unconditionally. They are security and correctness fixes, not opt-in features: a token without the `openid` scope should not get UserInfo, a DPoP-bound token presented as a bearer token defeats the binding, and claims for ungranted scopes are a privacy leak. Existing callers that relied on the loose behaviour will see 403s, dropped claims, or 401s. That is the point of the fix, and it will be called out in the changelog and docs.

### Files and tests

- `src/http.rs`: the `userinfo` handler.
- `src/passport.rs`: the claim-filter helper.
- `src/middleware.rs`: only to share the DPoP helper, no behaviour change.
- `tests/package.rs`: one test per change: no `openid` scope gives 403; a hook claim for an ungranted scope is dropped while a granted one is kept and `sub` is always present; a DPoP-bound token as a bearer gives 401, and with a valid proof it succeeds; a deleted user (validator hook returning false) gives 401.

## 4. Authorization code replay

### Current state

`exchange_code_with_dpop` (`src/passport.rs:2265`) reads the code row, validates everything before claiming, then claims it with a conditional `UPDATE oauth_auth_codes SET revoked = true WHERE id = {code_id} AND revoked = false` inside a transaction. The `family_id` for the issued pair is generated at exchange time (`random_token(40)`) and stored on the access and refresh token rows, but it is not written back to the code row. `AuthCodeRow` (`src/models.rs:404`) has no `family_id` field. On replay, the row is already `revoked`, so the handler returns `InvalidGrant("the authorization code was already used")` and revokes nothing.

### Design

- Migration `000018`: add a nullable `family_id` string column to `oauth_auth_codes`.
- `AuthCodeRow`: a new `pub family_id: Option<String>` field.
- At claim time, write the family back to the code row in the same conditional update: `UPDATE oauth_auth_codes SET revoked = true, family_id = {family_id} WHERE id = {code_id} AND revoked = false`. The claim and the family write are atomic, so a crash cannot leave a claimed code with no family.
- On replay, revoke the family. There are two replay paths, and both must revoke:
  - Sequential replay: the code row is read and `revoked` is already true. When `row.family_id` is set, call `revoke_family` and record an audit event `auth_code_replay_detected` with the presenting client id, the row's user id, and the family id, then return `InvalidGrant` as before.
  - Concurrent replay: the row is read with `revoked` false, but the conditional update affects zero rows because another exchange claimed it first. In that path, re-read the code row by id to get the family the winning exchange wrote, then revoke it and record the same audit event.
  - When `family_id` is `None` (a code revoked without ever issuing a pair, which should not happen in practice), just return `InvalidGrant` with no revocation.
- A replay from a different client than the one the code was issued to also revokes the family. RFC 6749 section 4.1.2 says the server MUST deny the request and SHOULD revoke all tokens previously issued from the code. A replay after a successful exchange is treated as a compromise, whoever presents it. The tradeoff is that a legitimate client that retries an exchange it did not get a response to will revoke its own tokens. That is the RFC's stance, and clients should not retry a code exchange blindly. The ID token is a JWT and cannot be revoked; it expires on its own, which is short-lived.
- `revoke_family` already exists (`src/passport.rs:2096`) and revokes the access and refresh tokens of the family.

### Files and tests

- `database/migrations/2026_12_03_000018_add_family_id_to_oauth_auth_codes.rs` (new).
- `src/models.rs`, `src/passport.rs`.
- `tests/package.rs`: exchange a code, present it again, assert the original access token no longer validates, the original refresh token is rejected, and an audit event `auth_code_replay_detected` is recorded.
- Backward compatibility: additive (a new nullable column). Codes issued before the migration have no family, so a replay of one just returns `InvalidGrant` as before. No change to a legitimate single-use flow.

## 5. Signing key rotation honesty

### Current state

`add_signing_key` and `retire_signing_key` (`src/passport.rs:1469`, `1493`) mutate an in-memory `RwLock` (`self.jwt_keys`). The change is lost on restart and is not shared across instances. The rustdoc does not say this. It says "See the README's rotation procedure."

### Design

Recommendation: option (a), document it clearly and describe the real rotation procedure using the environment variables. Do not silently change the behaviour, and do not persist keys in this change.

- Update the rustdoc on both methods: state that the change is in-memory only, lost on restart, and not shared across instances. Point to the environment-variable procedure for a durable rotation.
- Document the real rotation procedure in `DOCUMENTATION.md`, with a short version in the README:
  1. Generate a new key and set it as `PASSPORT_JWT_PRIVATE_KEY_PEM`. It becomes the signing key.
  2. Put the old key's public key in `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM`, so tokens signed with the old key keep verifying.
  3. Deploy and restart.
  4. Wait until every token signed with the old key has expired (access tokens live `access_token_minutes`, ID tokens are short-lived; refresh tokens are never signed, so they do not block a rotation).
  5. Remove the old public key from the additional keys.
- Option (b), persisting keys in the database, is not recommended now. It would make rotation durable and shared, but it turns the database into a key store: private key material would live in a table, which needs encryption at rest, and the decryption key becomes a new secret to manage, with backup and access-control implications. That is a significant security surface for a library. It is listed as a future decision in the open questions.

### Files

- `src/passport.rs` (rustdoc only), `DOCUMENTATION.md`, `README.md`. No migration, no config change, no behaviour change.

## 6. Smaller fixes

### PKCS#1 private keys

The `jwt_private_key_pem` doc (`src/config.rs:83`) says "PKCS#8, or PKCS#1", but `load_keypair` (`src/jwt.rs:88`) only calls `RsaPrivateKey::from_pkcs8_pem`. Fix the code, not the comment, as requested. In `load_keypair`, try PKCS#8 first, then fall back to `RsaPrivateKey::from_pkcs1_pem`. Update the error message to mention both formats. Add a test with a PKCS#1 PEM (generate one with `openssl genrsa`, embed it as a test constant the way the existing PKCS#8 test key is embedded in `tests/package.rs`, or add a unit test in `src/tests.rs` calling the `pub(crate)` `load_keypair` directly). This is additive: keys that worked before still work.

### `require_passport_scope` rustdoc

The rustdoc (`src/middleware.rs`, the example in the `require_passport_scope` docs) shows `token.user_id.unwrap_or(0)`. Replace it with a match on `Some`/`None`, the same shape as the README example. Doc only. The example is `no_run`, so it still compiles as a doctest.

### Throttle the register management routes

In `src/provider.rs`, the `GET`, `PUT`, and `DELETE /oauth/register/{client_id}` routes are registered without a throttle, while `POST /oauth/register` and `POST /oauth/bc-authorize` are throttled when `rate_limit > 0`. Add the same `Throttle::per_minute(rate_limit)` middleware to the three management routes when the limit is on, mirroring the existing pattern. The admin routes (`/oauth/admin/*`) are also unthrottled, but they are gated by their own token, so I will leave them and note it as a question.

### Lockout or backoff for repeated failed client authentication (proposal only, do not implement)

Proposed design, for your decision. Track failed client-authentication attempts keyed by client id. Two shapes:

- In-memory: a map from client id to a count and a last-attempt time, held on the service. Cheap, no schema, but lost on restart and not shared across instances. A distributed deployment would need a shared store.
- Persistent: a table (for example `oauth_client_auth_failures` with client id, failure count, and last failure time), or columns on `oauth_clients`. Durable and shared, but a new table and a new write on every failed attempt.

Either way, the policy needs numbers: how many failures before a lockout, how long the lockout lasts, and whether the count resets on a success. A simple shape is exponential backoff (after 5 failures, wait 1 minute, then 2, then 4, capped at 15), or a fixed lockout (after 10 failures in 5 minutes, refuse for 15 minutes). The failure count must reset on a successful authentication, or a client that once had a bad secret stays locked out. The response to a locked-out client is 401 `invalid_client`, the same as a bad secret, so the lockout does not leak whether the client exists. I will write this up in `REVIEW_NOTES.md` with the tradeoffs and ask you to pick the shape and the numbers. No code in this change.

### `cargo audit`, `cargo outdated`, and the `rsa` advisory

During Stage 2 I will run `cargo audit` and `cargo outdated` (if available) and report the real output. For RUSTSEC-2023-0071 (`rsa` 0.9, the Marvin attack), I will report the real impact for this crate: `rsa` is used here for signing ID tokens and JWT access tokens only, never for decryption, and the Marvin attack targets RSA decryption with PKCS#1 v1.5 padding, so the practical impact on signing is low. I will confirm that from the advisory text and the crate's actual use, and report whether a fixed `rsa` version exists or whether the advisory is still open. I will also confirm that the `aes-gcm` 0.11 and `getrandom` 0.4 versions in `Cargo.toml` exist and are stable releases, and say so if they are not.

## Stage 3: packaging

- `Cargo.toml` uses `version.workspace`, `edition.workspace`, and `license.workspace`, so the crate does not build standalone. Do not change it. Add a note in the README: the crate is published from the workspace, which resolves the inherited fields. A standalone release (copying the crate out of the workspace) would need an explicit `version`, `edition`, and `license` in its `Cargo.toml`, plus its own copy of the workspace's shared config. I will write that note and tell you the same in the final report.
- Move `REVIEW_NOTES.md` out of the crate directory to `~/workspace/rupirate/REVIEW_NOTES.md` (the workspace root). The new review notes for this work go in the same file, outside the package.
- Clean `CHANGELOG.md` for public readers. Remove the internal notes I found: "parent agent", commit hashes, the local database credential (`hatch:hatch@...`), "red-team", "tier" / "tier-1" / "tier-2", and test counts. Keep the user-facing changes, grouped by Added / Changed / Fixed / Security.
- Add `include` (or `exclude`) in `Cargo.toml`. I will check what is in the crate directory first (`build.rs`, `views/`, and `migrations/` at the crate root need verifying: whether they are used or dead). The likely `include` list is `src`, `database`, `resources`, `tests`, `README.md`, `CHANGELOG.md`, `DOCUMENTATION.md`, and `LICENSE`. Non-essential files stay out of the published package.

## Stage 4: docs and README

- Update `DOCUMENTATION.md` for every behaviour changed above: the redirect URI rules (and fix the mobile example to `com.example.app:/callback` so it actually works), introspection and the resource-server client, UserInfo scope filtering and DPoP, code-replay revocation, and key rotation. Every changed snippet will be verified against the code.
- Rewrite `README.md` to about 100-150 lines. Note: the README was just rewritten to 135 lines (commit `6441b34`, not yet pushed), so Stage 4 is an update pass on that version, not a rewrite from scratch. It already fixes the table count (it lists 13 tables) and it does not contain the "No account suspension check" or "No per-client PKCE opt-out" claims. What Stage 4 still needs to do to it: add the introspection client-scoping limitation (it is a limitation, not only a feature), add the new behaviours (resource-server flag, redirect URI rules, code-replay revocation, key rotation honesty), keep it in the 100-150 line range, and keep the long feature sections in `DOCUMENTATION.md` only. No internal jargon in public files: no "red-team", "tier", test counts, or agent names.

## Test plan (Stage 2)

- `cargo test` for the full suite (default features) and `cargo test --no-default-features --features verify-only`, run from the workspace with the disk `TMPDIR` (the `/tmp` tmpfs is 512M and doctest linking overflows it).
- The race tests against Postgres, using `PASSPORT_TEST_DATABASE_URL`. Postgres 16 is online on this VM, so I expect to run them and report the result. If it is not available at the time, I will say so.
- New tests in `tests/package.rs` for each item, as listed above. No existing test is weakened or deleted.

## Open questions and decisions for you

1. **Bare schemes.** Reject `myapp://` and require reverse-domain schemes (recommended), or allow bare schemes too? The tradeoff is above. If you allow them, the docs example works unchanged.
2. **Resource-server audience check.** Flag only, with the resource server checking `aud` and `scope` itself (recommended), or a per-client allowed-resources list enforced by the server?
3. **UserInfo custom claims.** Drop claims with no standard scope mapping (recommended, per the review item), or keep them?
4. **Signing key persistence.** Document the environment-variable rotation only (recommended), or persist keys in the database?
5. **Client-auth lockout.** In-memory or persistent counters, and what thresholds (failures before lockout, lockout duration)? This is a proposal only; no code until you pick.
6. **Admin routes.** Also throttle `/oauth/admin/*`, or leave them (they are gated by their own token)?
7. **`rsa` RUSTSEC-2023-0071.** I will report the real impact in Stage 2. If no fixed version exists, is documenting the signing-only impact and keeping `rsa` 0.9 acceptable, or do you want a different RSA implementation?

No code has been changed. Waiting for your approval on this design before Stage 2.
