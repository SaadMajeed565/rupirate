# Changelog

## 0.8.0 — 2026-12-27

- **Final deprecation release (pointer only).** Laravel Rust 0.6 added framework personal access tokens and SPA session API authentication, duplicating about 90% of this package, so `rupirate-sanctum` is retired rather than kept as a second token system fighting the framework. This release removes the entire API surface: the `Sanctum` service, `SanctumGuard`, `CheckAbilities`/`CheckAbility`, `EnsureFrontendRequestsAreStateful`, `SanctumServiceProvider`, `PersonalAccessToken`, `NewAccessToken`, `SanctumConfig`, the `TokenAuthenticated` event, the token callbacks, the `sanctum:prune-expired` command, and both migrations. The crate now contains only a deprecation notice in `src/lib.rs` and the migration guide; it has no dependencies. Code importing `rupirate_sanctum::` (or `rupirate::sanctum::` through the facade) will not compile against 0.8.0 — that break is deliberate.
- **Breaking, migration required.** Move to Laravel Rust 0.6+ framework tokens: `auth.tokens()` to enable, `laravel::auth::tokens_table!()` for the table, `Authenticate` + `RequireScopes::all`/`any` on routes, `PersonalAccessToken::create(...).scopes([...])` to issue, `user.token_can(...)` to check, `stateful_api()` plus your own `GET /csrf-cookie` route for SPA auth, and `auth:prune-tokens` for pruning. Abilities become scopes; the strings can stay identical. README.md and DOCUMENTATION.md are rewritten as the deprecation notice and full migration guide, including API/MCP client notes.
- **Tokens cannot migrate; reissue is required.** Both systems use a table named `personal_access_tokens` with incompatible schemas (`tokenable_type`/`tokenable_id`/`abilities` here, `user_id`/`scopes` in the framework), and the stored hashes were computed over different inputs, so the framework cannot verify tokens this crate issued. Rename/drop the old table before creating the framework one, and reissue every holder a fresh token with scopes equal to its old abilities. Old tokens stop working at cutover.
- **Behaviour trap named in the guide:** an empty ability list here denied everything, but a framework token created without `.scopes(...)` can do everything. Always pass scopes explicitly for restricted tokens. Multi-model tokens, token callbacks, the stateful-domain allowlist, global expiry (`SANCTUM_EXPIRATION`), and the `TokenAuthenticated` event have no framework equivalent; the guide lists the replacement or the decision each one needs.
- Version note: 0.6.0 was the last published API release. 0.7.0 below was prepared for the Laravel Rust 0.7 wave but never published; this pointer is 0.8.0, the breaking minor bump past it, so existing `version = "0.7"` requirements (including the facade's) can never silently resolve to an empty crate.
- This is the final release. After a ~90-day grace window from publishing, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. There will be no new releases, fixes, or maintenance here.

## 0.7.0 — prepared 2026-12-27, never published (superseded by 0.8.0)

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Laravel Rust 0.6 added framework personal access tokens and SPA session API authentication. This package is unchanged in scope in this wave (pin-only); a shrink/deprecation decision is pending, so do not enable both token systems on the same routes without choosing one authority.

## 0.6.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.5.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.5.0 — 2026-12-15

- **Behavior change:** a state-changing SPA (session) request that fails
  the CSRF check now returns `403` with an `X-CSRF-Error: token-mismatch`
  header, matching laravel-rust 0.3's own `PreventRequestForgery`
  middleware, instead of the old Laravel-PHP-style `419`. Frontends that
  branch on `419` to refresh the CSRF cookie or send the user to login
  must branch on `403` plus the `X-CSRF-Error: token-mismatch` header
  instead (a plain `403` without the header is an authorization denial).
  Bearer-token requests are unaffected.
- An empty `X-CSRF-TOKEN` header now counts as no token, like the
  framework's check, so it no longer blocks the `X-XSRF-TOKEN` fallback.

## 0.4.1 — 2026-12-09

- Docs only: fixed the DOCUMENTATION.md and LICENSE links to absolute GitHub URLs so they work from crates.io. No code changes.

## 0.4.0 — 2026-12-09

- Laravel Rust 0.3: sqlx removed, unified database API; `AnyTransaction` renamed to `Transaction`.

## 0.3.3 — 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::sanctum::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.3.3.

## 0.3.2 - 2026-12-08

Docs only, no code changed. DOCUMENTATION.md now shows the facade install instructions first (`cargo add rupirate --features sanctum`), matching the README. The direct install snippets now say 0.3.2.

## 0.3.1 - 2026-12-08

Docs only, no code changed. README now shows the facade install
instructions (`cargo add rupirate --features sanctum`). The direct install
snippets now say 0.3.1.

## 0.3.0 - 2026-12-07

Laravel Rust 0.2 support: the framework pin moves 0.1 to 0.2 and the
provider uses the module-level `laravel::db::migrations!` declaration.
No feature changes. Breaking because the framework dependency crossed
a minor.

## 0.2.2 - 2026-12-05

Docs only, no code changed. README rewritten short to the two-file spec
and DOCUMENTATION.md rewritten as a full Laravel-style guide, with file
references at the start of each section. The install snippets now say
0.2.2.

## 0.2.1 - 2026-12-05

Docs only, no code changed. Five accuracy fixes in the README and
DOCUMENTATION.md: `prune_expired()` deletes all expired tokens (the
24-hour window applies only to the `prune-expired` command and
`prune_expired_older_than(24)`); the settings count is six, not two;
the example token is a verified 48-character secret; and the PHP-ism
`tokenCan` is now the Rust method `can`.

## 0.2.0 - 2026-12-04

The full-feature pass: SPA authentication, test helpers, token
hooks, a token-authenticated event, a token prefix, and prune
`--hours`. Backward-compatible for existing tokens (pre-0.2.0
tokens, a 40-character secret with no prefix or checksum, still
authenticate). One small break: adding fields to `SanctumConfig`
breaks exhaustive `SanctumConfig { ... }` literals; build configs
with `..Default::default()` to stay forward-compatible.

### Added

- **SPA authentication.** `EnsureFrontendRequestsAreStateful`
  middleware (starts a session for requests from a stateful
  domain), `GET /{prefix}/csrf-cookie` (empty 204, or JSON 204
  when the request wants JSON, setting the XSRF-TOKEN cookie),
  and a dual-mode guard: a test's `acting_as`, then a first-party
  session (with a CSRF check on state-changing requests), then
  the bearer token. Session-authenticated requests get a transient
  token (`["*"]`, id `0`) so `current_token()` and `tokenCan` work
  unchanged. New config: `SANCTUM_STATEFUL_DOMAINS` (default
  `localhost,localhost:3000,127.0.0.1,127.0.0.1:8000,::1`),
  `SANCTUM_ROUTES` (default `true`), `SANCTUM_PREFIX` (default
  `sanctum`).
- **`acting_as` / `stop_acting_as`** on `Sanctum`, for tests:
  authenticate as a user without issuing a real token. The guard
  loads the user from the acting-as id and checks the user type.
- **Token prefix and checksum.** New config `SANCTUM_TOKEN_PREFIX`
  (default empty). New secrets are prefix + 40 random alphanumeric
  characters + an 8-character crc32b checksum. The checksum is not
  verified on lookup, it only helps a human spot a mistyped token.
- **Token hooks.** `set_token_retrieval_callback` /
  `with_token_retrieval_callback` (find the token somewhere other
  than the `Authorization` header) and
  `set_token_authentication_callback` /
  `with_token_authentication_callback` (refuse a valid token; can
  never admit an invalid one).
- **`TokenAuthenticated` event**, fired on a successful bearer-token
  authentication. Not fired for SPA or `acting_as` requests.
- **`PersonalAccessToken::cant`** (the inverse of `can`) and
  **`is_transient`** (id `0`, a transient SPA or `acting_as`
  token), plus `PersonalAccessToken::transient`.
- **`prune_expired_older_than(hours)`** and `sanctum:prune-expired
  --hours` (default 24, upstream parity). Also deletes tokens
  created more than `expiration + hours` ago when `SANCTUM_EXPIRATION`
  is set.
- **`Sanctum::from_frontend`, `current_request_host`, and
  `current_application_url_with_port`** helpers.

### Not added, with reasons

- **Custom token model** (`usePersonalAccessTokenModel`): not
  implementable backward-compatibly. The token model is a concrete
  `#[model]` struct; making the crate generic over it would be a
  breaking change. The token hooks are the customisation path.
- **`sanctum.guard` config**: not applicable. The framework has one
  session guard per application, so the guard checks the session
  for its own user type.
- **`AuthenticateSession` middleware**: not needed. The framework's
  session guard already invalidates sessions on password change.

### Notes

- API routes need `EncryptCookies` before
  `EnsureFrontendRequestsAreStateful`: the session cookie is
  encrypted by the web group, and the session cannot be read from
  an encrypted cookie. Without it, first-party requests silently
  get a fresh empty session and a 401.
- The `_token` form field is not read for CSRF: form clients send
  the token in `X-CSRF-TOKEN` or `X-XSRF-TOKEN`.
- The app URL is not auto-added to the stateful list: add the
  production domain to `SANCTUM_STATEFUL_DOMAINS` explicitly.
- Tests: 31 passed before this release, 61 after (8 lib unit, 18
  package, 20 red-team, 8 SPA, 7 doctests).

## 0.1.1 - 2026-12-04

- Docs only, no code changed. The README now shows the path dependency
  without the `/rupirate/` folder (`rupirate-sanctum = { path = "../rupirate-sanctum" }`),
  the testbed mention is removed, and the install section now walks
  through the full migration detail plus a Commands section
  (`laravel sanctum:prune-expired`).

## 0.1.0 - 2026-12-04

First release.

- `Sanctum` service: `create_token` (plaintext shown once, SHA-256 hash
  stored), `find_token` (constant-time secret check, expiry check,
  `last_used_at` refresh), `revoke`, `revoke_all_for`, `prune_expired`,
  `current_token`.
- `SanctumGuard<U>`: a `RequestGuard` for model users, authenticating
  `Authorization: Bearer {id}|{secret}`.
- `CheckAbilities` (all) and `CheckAbility` (any) middleware.
- `sanctum:prune-expired` command.
- `personal_access_tokens` table migration, registered by the provider.

A hostile audit (21 findings: 0 Critical, 1 High, 5 Medium, 15 Low)
and a red-team re-attack. All 21 fixed; see `SANCTUM-AUDIT.md` and
`SANCTUM-COMPLETION-REPORT.md` at the workspace root.

### Security

- **Guard checks the token's user type (R-H1, High).** A token minted
  for one user model no longer authenticates as another model with
  the same id. Strict by default, no opt-out.
- **`CheckAbilities::new([])` denies (R-M1).** An empty ability list
  used to let every authenticated token through (vacuous truth in
  `can_all`); it now denies, and `can_all(&[])` is false.
- **Audit logging (A-M1).** Token creation, auth success (debug),
  auth failure (warn, with id and reason), cross-type rejection
  (warn), revocation and pruning (info), through the `log` facade.
  No line ever carries a token or secret value.
- **Bearer input is capped (R-L6).** Tokens over 256 characters are
  rejected before hashing or hitting the database.
- **Expiry arithmetic is checked (A-L2).** An absurd
  `SANCTUM_EXPIRATION` fails `create_token` with an error, never a
  panic.

### Added

- `list_tokens_for` - a user's tokens, oldest first (hash only).
- `revoke_for_user` - revoke one of a user's tokens by id, scoped
  to that user.
- `revoke_all_for_type` - revoke by stored type name + id, the
  escape hatch for tokens orphaned by a model move or a deleted user.
- `SANCTUM_REFRESH_LAST_USED_AT` config (default `true`). Off, a
  successful authentication stops writing `last_used_at` (R-L7).
- Indexes: composite on `(tokenable_type, tokenable_id)` and one on
  `expires_at` (new migration `2026_12_04_000001`) (A-M3).
- `current_token()` re-checks expiry on every call (R-L1).
- `create_token` validates inputs: name max 255 chars, at most 100
  abilities, each max 255 chars and never empty (A-L1).
- Corrupt abilities JSON logs a warning and yields no abilities
  (A-L3). The stored hash is skipped by serde, so it cannot leak
  into a JSON response (R-L10).
- All five doc examples now compile (`no_run` instead of `ignore`)
  (A-M4).

### Production-ready fixes

- **Compiles standalone.** `laravel-rust` now declares the
  `database-sqlite` feature in its real dependencies, so the crate
  checks and publishes on its own. Before this, it only enabled the
  `database` feature and failed to compile outside the test suite
  with 57 errors in the framework's database crate.
- **Standalone publishing.** Version `0.1.0`, edition `2021`, and
  license `MIT` are set explicitly in this crate's `Cargo.toml`,
  with an explicit `include` list, so it publishes on its own with
  `cargo publish`.
- **Long-form guide.** `DOCUMENTATION.md` is a complete step-by-step
  guide: install, quickstart, tokens, routes, abilities, expiry,
  revocation, pruning, config, how it works, security, production
  checklist, troubleshooting, reference. The README points at it.

### Design decisions (defaults the application can override)

- Guard type check is strict, no opt-out (Q1).
- Empty ability list denies (Q2).
- Never-expire default stays `0` (upstream Laravel parity) (Q3).
- Audit logging uses the `log` facade (Q4).
- `current_token()` re-checks expiry (Q5).
- Index additions ship as a new migration; the framework is
  forward-only, so there is no down migration (Q6).
- Orphaned tokens are the application's job (`revoke_all_for`
  before deleting a user) plus the `revoke_all_for_type` escape
  hatch (Q7).
- The SHA-256 hash format was deliberately not changed: the secret
  is a 40-character CSPRNG value (~238 bits), so offline brute
  force is infeasible, and a slow hash would be a breaking schema
  change with no gain (R-L2).
- No token binding (DPoP/mTLS) and no in-crate rate limiting: the
  crate has no routes of its own, so throttling belongs to the app's
  routes (R-L3, R-L4). Token-id existence stays timing-observable;
  knowing an id is useless without the secret (R-L5).
