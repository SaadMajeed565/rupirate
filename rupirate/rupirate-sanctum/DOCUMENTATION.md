# rupirate-sanctum — deprecation and migration guide

- [Deprecated](#deprecated)
- [Why](#why)
- [The two breaking facts](#the-two-breaking-facts)
- [Migration at a glance](#migration-at-a-glance)
- [Step 1: Remove the package](#step-1-remove-the-package)
- [Step 2: Enable framework tokens](#step-2-enable-framework-tokens)
- [Step 3: Replace the table](#step-3-replace-the-table)
- [Step 4: Rewrite the call sites](#step-4-rewrite-the-call-sites)
- [Abilities become scopes](#abilities-become-scopes)
- [SPA cookie authentication](#spa-cookie-authentication)
- [Step 5: Reissue every token](#step-5-reissue-every-token)
- [API and MCP clients (e-store notes)](#api-and-mcp-clients-e-store-notes)
- [What has no framework equivalent](#what-has-no-framework-equivalent)
- [Configuration](#configuration)
- [Testing](#testing)
- [Cutover checklist](#cutover-checklist)
- [Staying on 0.6.0 for now](#staying-on-060-for-now)
- [License](#license)

## Deprecated

`rupirate-sanctum` is retired. The final release, 0.8.0, is a pointer only: it carries no API, no `SanctumServiceProvider`, no `SanctumGuard`, no abilities middleware, and no migrations. Code that imports `rupirate_sanctum::` (or `rupirate::sanctum::` through the rupirate facade) will not compile against 0.8.0. That compile break is deliberate — an authentication layer must never upgrade into a silently empty crate.

This document is the migration guide to Laravel Rust's framework personal access tokens and SPA session API authentication. It replaces the old package guide, which described an API that no longer exists here. The last release with the old API is 0.6.0 (Laravel Rust 0.5 line); see [Staying on 0.6.0 for now](#staying-on-060-for-now).

After a ~90-day grace window from publishing 0.8.0, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. There will be no new releases, fixes, or maintenance.

## Why

When this package was written, Laravel Rust had session auth and the `RequestGuard` pattern but no personal-access-token model and no first-party SPA mode. Laravel Rust 0.6 closed that gap in the framework itself: personal access tokens with issue/list/find/revoke, scopes, expiry, last-used tracking, pruning, a token prefix, and bearer authentication, plus cookie-based SPA session authentication for API routes. That duplicates about 90% of this package — and the framework does some of it better, with `WWW-Authenticate` challenge headers, a checksum verified before the database lookup, and last-used writes throttled to at most once a minute instead of on every request.

Rupirate's rule is to empower the framework, not fight it. A package that duplicates the framework's own token system — with the same table name and an incompatible schema — is a footgun, not a feature. So the package is deprecated in full rather than thinned: the parts that were unique here (multi-model tokens, token callbacks, a stateful-domain allowlist) cannot delegate to the framework, because the framework exposes no hooks for them, so a "thin wrapper" would have been this same pointer with extra steps. What you lose is listed honestly in [What has no framework equivalent](#what-has-no-framework-equivalent).

## The two breaking facts

Read these before planning anything else.

**Same table name, incompatible schema.** Both systems store tokens in a table named `personal_access_tokens`, but the columns differ:

| | rupirate-sanctum (old) | Laravel Rust framework |
|---|---|---|
| Owner | `tokenable_type` + `tokenable_id` (any model type) | `user_id` (your user provider's users) |
| Permissions | `abilities` (JSON array) | `scopes` (JSON array) |
| Credential | `token` (unique, hash of the secret) | `token` (64-char hash) |
| Timestamps | `last_used_at`, `expires_at`, `created_at`, `updated_at` | `last_used_at`, `expires_at`, `created_at` |

You cannot run both systems against one database table, and you must not enable both migrations. The old table has to be renamed or dropped before the framework table is created. See [Step 3](#step-3-replace-the-table).

**Tokens cannot migrate; reissue is required.** Only hashes of token secrets were ever stored, and the two systems hash different inputs, so a framework lookup can never verify a token this crate issued. There is no import, conversion, or dual-read bridge in this release. Every existing token — held by a user, a script, an API client, or an MCP client — stops working at cutover and must be replaced with a freshly issued framework token. Plan holder communication and a cutover window around that fact; it is the real cost of this migration, and no code change avoids it.

## Migration at a glance

1. Inventory: token holders, ability strings in use, routes behind `CheckAbilities`/`CheckAbility`, SPA usage, and any use of the unique features (callbacks, multi-model tokens, the event).
2. Upgrade to Laravel Rust 0.6 or newer.
3. Remove `rupirate-sanctum` (and the facade `sanctum` feature), the provider registration, the guard service registration, and the `SANCTUM_*` environment variables.
4. Enable framework tokens with `auth.tokens()`; for SPA auth, add `stateful_api()` and your own `GET /csrf-cookie` route.
5. Export old token metadata (owner, name, abilities, expiry) for the reissue list, then rename/drop the old `personal_access_tokens` table and create the framework one.
6. Rewrite call sites: abilities become scopes, middleware becomes `RequireScopes`, token management becomes `PersonalAccessToken::create` / `of` / `find` / `revoke` / `revoke_all`.
7. Reissue every token with scopes equal to its old abilities, distribute the new plaintext once through a secure channel, and confirm each client works.
8. Delete the renamed legacy table once the grace period you promised holders has passed.

## Step 1: Remove the package

```toml
# Before — delete one of these
rupirate-sanctum = "0.6"
# or
rupirate = { version = "0.6", features = ["sanctum"] }

# After: tokens come from the framework; no token crate remains.
laravel-rust = "0.7"
```

Then remove, from your application code:

- The `SanctumServiceProvider` registration in `with_providers`. This also removes the old migrations, the `sanctum:prune-expired` command, and the provider's `GET /{prefix}/csrf-cookie` route.
- The `SanctumGuard::<User>` service registration and every `Authenticate::via::<SanctumGuard<User>>()` on your routes (replaced by plain `Authenticate`, below).
- Every `CheckAbilities` / `CheckAbility` middleware and `EnsureFrontendRequestsAreStateful`.
- Every use of the `Sanctum` service, `PersonalAccessToken` (this crate's), `NewAccessToken` (this crate's), `SanctumConfig`, and `TokenAuthenticated`.
- The `SANCTUM_*` environment variables (see [Configuration](#configuration)).

Do not "upgrade" to `rupirate-sanctum = "0.8"` as a migration step. 0.8.0 exists so the crates.io page and docs.rs point here; depending on it gives you an empty crate and compile errors where your auth code was.

## Step 2: Enable framework tokens

Framework tokens reuse your existing user provider and database connection. Enable them in `with_auth`, next to your session guard:

```rust
use laravel::model;

Application::configure()
    .with_auth(|auth, _| {
        auth.session::<model::Users<User>>();
        auth.tokens();
    });
```

If you used `SANCTUM_TOKEN_PREFIX`, set the equivalent here — a distinctive prefix lets secret scanners recognise a leaked token. Changing it affects only new tokens:

```rust
auth.tokens().prefix("acme_");
```

Protect API routes with the same `Authenticate` middleware as your web routes. A valid bearer token makes the user available through `Authenticated<User>`, `Auth<User>`, and `request.user()`, without starting a session:

```rust
use laravel::auth::{Authenticate, Authenticated};

route.get("/user", me).middleware(Authenticate);

async fn me(Authenticated(user): Authenticated<User>) -> Json<User> {
    Json(user)
}
```

Clients keep sending `Authorization: Bearer <token>`; only the token value changes (reissue, below). One visible difference: the framework answers `401` with a `WWW-Authenticate` header — `Bearer` when no token was sent, `Bearer error="invalid_token"` when the token was invalid, expired, or revoked — and `403` with `Bearer error="insufficient_scope", scope="..."` when a scope is missing. If any client branched on this crate's bare `401`/`403` (or on the SPA `X-CSRF-Error: token-mismatch` header), update it to read these headers.

## Step 3: Replace the table

First, export what you need for reissue. The plaintext secrets are unrecoverable and the hashes are useless to the framework, but the metadata is your reissue list — who holds a token, what it is called, which abilities it had, and when it expires:

```sql
SELECT tokenable_type, tokenable_id, name, abilities, expires_at, last_used_at
FROM personal_access_tokens
ORDER BY tokenable_type, tokenable_id, id;
```

`last_used_at` tells you which tokens are actually alive; holders of long-unused tokens may not need a replacement at all. Note any `tokenable_type` that is not your user model — those tokens have no framework equivalent (see [What has no framework equivalent](#what-has-no-framework-equivalent)) and need a decision before cutover.

Then, in a migration or a maintenance window, move the old table out of the way and create the framework table. Rename rather than drop if you want an audit trail during the grace period:

```sql
ALTER TABLE personal_access_tokens RENAME TO personal_access_tokens_sanctum_legacy;
```

Create the framework table with a normal application migration. For integer user ids, the framework ships the whole definition as a macro:

```shell
laravel make:migration create_personal_access_tokens_table
```

```rust
// database/migrations/<timestamp>_create_personal_access_tokens_table.rs
laravel::auth::tokens_table!();
```

For UUID user ids or a different users table, write the migration out and adjust `user_id`:

```rust
use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("personal_access_tokens", |table| {
            table.id();
            table
                .foreign_id("user_id")
                .index()
                .constrained()
                .cascade_on_delete();
            table.string("name");
            table.string("token").length(64);
            table.text("scopes");
            table.timestamp("last_used_at").nullable();
            table.timestamp("expires_at").nullable().index();
            table.timestamp("created_at");
        })
        .await
}
```

Run `laravel migrate`. From this moment the old tokens are dead: the framework table starts empty, and nothing in it can verify an old secret. That is why the export and the holder notice come first, and why the reissue in Step 5 should happen in the same window.

## Step 4: Rewrite the call sites

| rupirate-sanctum (old) | Laravel Rust framework |
|---|---|
| `SanctumServiceProvider` registration | `auth.tokens()` in `with_auth` |
| `SanctumGuard::<User>` + `Authenticate::via::<SanctumGuard<User>>()` | `Authenticate` |
| `CheckAbilities::new(["notes:read", "notes:write"])` | `RequireScopes::all(["notes:read", "notes:write"])` |
| `CheckAbility::new(["notes:read", "notes:admin"])` | `RequireScopes::any(["notes:read", "notes:admin"])` |
| `sanctum.create_token(&user, "laptop", &["notes:read"], None)` | `PersonalAccessToken::create(&user, "laptop").scopes(["notes:read"]).await?` |
| `created.plain_text_token` | `created.plain_text()` |
| `created.access_token` (the row) | `created.token()` |
| `sanctum.list_tokens_for(&user)` | `PersonalAccessToken::of(&user).await?` |
| `sanctum.revoke_for_user(&user, id)` | `PersonalAccessToken::find(&user, id).await?` then `token.revoke().await?` |
| `sanctum.revoke_all_for(&user)` | `PersonalAccessToken::revoke_all(&user).await?` |
| `sanctum.find_token(plaintext)` | No public equivalent; the framework authenticates bearer tokens itself. For "revoke the token this request used", use `auth.token().await?` then `revoke()`. |
| `sanctum.current_token()` | `auth.token().await?` |
| `token.can("notes:read")` / `cant` / `can_all` / `can_any` | `user.token_can("notes:read")` (or `auth.token_can(...)`); compose with `&&` / `||` for all/any |
| `token.abilities_list()` | `token.scopes` on the framework `PersonalAccessToken` record |
| Explicit expiry argument to `create_token` | `.expires_in(30.days())` on the create builder |
| `SANCTUM_EXPIRATION` global default lifetime | No equivalent; set `.expires_in(...)` per token (see below) |
| `sanctum:prune-expired [--hours]` | `auth:prune-tokens [--hours]` (default 24) |
| `sanctum.acting_as(&user, &["notes:read"])` in tests | `acting_as(&user).with_scopes(["notes:read"])` in feature tests |
| `EnsureFrontendRequestsAreStateful` + provider `csrf-cookie` route | `stateful_api()` middleware config + your own `GET /csrf-cookie` route |
| `TokenAuthenticated` event | No equivalent (see below) |
| Token retrieval/authentication callbacks | No equivalent; a custom `RequestGuard` is the framework's extension point |

Issuing a token from a settings page (session-authenticated web route, plaintext shown once):

```rust
use laravel::auth::PersonalAccessToken;

let token = PersonalAccessToken::create(&user, "laptop")
    .scopes(["notes:read", "notes:write"])
    .await?;
// Show token.plain_text() once; only its SHA-256 hash is stored.
```

Listing and revoking from the same settings page:

```rust
use laravel::auth::PersonalAccessToken;

let tokens = PersonalAccessToken::of(&user).await?;

if let Some(token) = PersonalAccessToken::find(&user, id).await? {
    token.revoke().await?;
}

PersonalAccessToken::revoke_all(&user).await?;
```

`find` is scoped to the owner: an id belonging to someone else returns `None`, so a delete handler can answer `404` without leaking existence. Records expose `id`, `name`, `scopes`, `created_at`, `last_used_at`, and `expires_at` — never the credential or its hash — so they are safe to hand to a settings page as-is.

Pruning keeps the same shape and the same default retention:

```shell
laravel auth:prune-tokens            # expired more than 24 hours ago
laravel auth:prune-tokens --hours=0  # everything already expired
```

Schedule it daily if you scheduled `sanctum:prune-expired` before.

## Abilities become scopes

The rename is the whole change for most applications. Ability strings were always application-chosen, exact, case-sensitive names, and scope strings are the same: `"notes:read"` can stay `"notes:read"` in routes, in stored configuration, and in client documentation. Only the enforcement code changes name:

```rust
use laravel::auth::{Authenticate, RequireScopes};

route.middleware(Authenticate).group(|route| {
    route
        .get("/notes", notes::index)
        .middleware(RequireScopes::all(["notes:read"]));
    route
        .post("/notes", notes::store)
        .middleware(RequireScopes::any(["notes:write", "notes:admin"]));
});
```

Three semantic differences to check while you rewrite:

- **Empty means opposite things.** Here, a token with an empty ability list could do nothing, and `CheckAbilities::new([])` denied everyone. In the framework, a token created **without** `.scopes(...)` is granted **every** scope. There is no deny-all token. Always pass `.scopes([...])` explicitly for a restricted token, validate submitted scope lists against your application's allowed scopes before creating the token, and never let a missing/empty list from user input fall through to an unrestricted token.
- **`"*"` becomes "no restriction".** A sanctum token with abilities `["*"]` maps to a framework token created without `.scopes(...)`. Audit those tokens during reissue: confirm each holder really needs unrestricted access before reissuing it that way.
- **Session requests pass scope checks.** `user.token_can(...)` returns `true` for browser-session authentication, matching this crate's transient-token behaviour (`["*"]` for SPA requests), so one policy can guard both the web UI and the API. Scopes limit what a token may do on behalf of its owner; they do not replace policies checking the owner's own permissions.

## SPA cookie authentication

If your first-party single-page app authenticated through this crate's stateful-domain mode, move it to the framework's session sharing. You do not need personal access tokens for your own frontend at all:

```rust
Application::configure()
    .with_middleware(|middleware, _| {
        middleware.stateful_api();
    });
```

Sign users in through the normal login route and protect API routes with `Authenticate`; the session cookie authenticates them, with CSRF protection on state-changing requests. The provider's `csrf-cookie` endpoint is gone, so register the route yourself if your frontend fetches one before login:

```rust
use laravel::http::NoContent;

// in src/routes/web.rs
route.get("/csrf-cookie", async || NoContent);
```

The framework's CSRF middleware sets the `XSRF-TOKEN` cookie on that response; the frontend sends its URL-decoded value back in the `X-XSRF-TOKEN` header on state-changing requests, with credentials included — the same dance as before. What changes:

- There is **no stateful-domain allowlist** (`SANCTUM_STATEFUL_DOMAINS` has no equivalent). Any origin that can present the session cookie and pass CSRF is a first-party caller as far as `stateful_api()` is concerned. If you relied on the allowlist to keep other subdomains out of the API, review your cookie domain (`SESSION_DOMAIN`), CORS configuration (exact origins, `credentials: true`, and `api/*` plus `csrf-cookie` in the CORS paths), and subdomain control before cutover. Only share cookies across subdomains you control.
- The `X-CSRF-Error: token-mismatch` response header this crate added is gone; CSRF failures are the framework's standard response. Update any frontend code that branched on that header to refresh the CSRF cookie or redirect to login.
- `SANCTUM_ROUTES` / `SANCTUM_PREFIX` are gone with the provider route; your own route's path is whatever you register.

## Step 5: Reissue every token

Because hashes cannot migrate, reissue is a people-and-clients procedure, not a data conversion:

1. **Build the list** from the Step 3 export: owner, token name, abilities, expiry, last used. Drop tokens that are expired or long unused, after confirming with their owners.
2. **Notify holders before cutover** with the date, the reason (token system replaced; old tokens stop working), and exactly what they must do: replace the stored token value. Nothing else about their integration changes if you keep the scope strings identical — same routes, same `Authorization: Bearer` header, same permission names.
3. **At cutover**, after the framework table exists, create each replacement token with scopes equal to the old abilities (translating `["*"]` deliberately, per above) and an expiry matching the old token's remaining lifetime where it had one:

   ```rust
   use laravel::auth::PersonalAccessToken;

   let token = PersonalAccessToken::create(&user, "laptop")
       .scopes(["notes:read", "notes:write"]) // the old abilities, verbatim
       .expires_in(30.days())                 // only if the old token expired
       .await?;
   let plaintext = token.plain_text(); // shown once, never recoverable
   ```

   For user-owned tokens, prefer letting users create the replacement themselves from the settings page (the framework flow above) over an operator generating secrets for them. For service/client tokens, generate and hand over through your existing secret-distribution channel — never email or chat plaintext tokens.
4. **Verify each client** against a protected route, including one scope-denied route, so both the `200` and the `403 insufficient_scope` paths are proven.
5. **Close out**: once the grace period you promised has passed, drop `personal_access_tokens_sanctum_legacy`. Until then it is inert — nothing reads it — but it does contain credential hashes, so treat the renamed table as sensitive and do not keep it longer than the audit need.

Expect a support tail: any holder who missed the notice gets `401` with `WWW-Authenticate: Bearer error="invalid_token"`. That header is your signal in logs and support reports that a client is still presenting an old token.

## API and MCP clients (e-store notes)

Applications that issued sanctum tokens to machine clients — the rupirate e-store pattern, where personal access tokens authenticate REST API callers and MCP tool clients, with abilities gating which endpoints/tools a token may use — migrate the same way, with client coordination as the main work:

- **Inventory by ability, not just by token.** List every ability string your API routes and MCP tools check, and map each one to a scope of the same name. Keeping the strings identical means client configuration, documentation, and per-client permission grants carry over unchanged; only the token value in each client's secret store changes.
- **Gate checks move, grants don't.** Route-level `CheckAbilities`/`CheckAbility` become `RequireScopes::all`/`any`; in-handler and per-tool ability checks (`token.can("...")`) become `user.token_can("...")`. An MCP server that authenticated the bearer token once and then checked abilities per tool keeps that shape: authenticate with `Authenticate`, then `token_can` per tool.
- **Reissue per client, least privilege first.** Create each client's replacement token with exactly the scopes its old abilities granted — and use the reissue as the moment to drop abilities a client no longer uses. Never reissue a restricted API/MCP token without `.scopes(...)`: in the framework that mints an unrestricted token (see [Abilities become scopes](#abilities-become-scopes)).
- **Update secret stores, then verify tool by tool.** Replace the token value wherever each client keeps it (environment, secret manager, MCP client config), then call one allowed and one denied endpoint/tool per client. A denied call should now answer `403` with `WWW-Authenticate: Bearer error="insufficient_scope", scope="..."`; if a client parsed the old bare `403`, update it.
- **Storefront/admin SPA sessions are unaffected** by token reissue: browser users keep signing in through the session, moved to `stateful_api()` as above. Only bearer-token clients see the cutover.
- **Old tokens die at cutover, including MCP ones.** There is no dual-read window in this release. If a client cannot be updated in the window, it stays broken until reissued — schedule those clients explicitly rather than discovering them from `invalid_token` logs.

## What has no framework equivalent

These were this package's unique remainder. Each needs a decision, not a rename:

- **Multi-model tokens.** Tokens here could belong to any model type (`tokenable_type`/`tokenable_id`); framework tokens belong to your user provider's users (`user_id`). If you issued tokens for a second model (a team, a device, a service account that is not a user), model it as a user, or keep that one credential type on a custom `RequestGuard` with its own table — do not resurrect this crate for it.
- **Token retrieval and authentication callbacks.** There are no framework hooks to find the token somewhere other than the `Authorization` header or to veto a valid token. The framework's extension point is a custom `RequestGuard` registered with `Authenticate::via`, which means owning that credential scheme yourself.
- **Stateful-domain allowlist.** Covered in [SPA cookie authentication](#spa-cookie-authentication): cookie domain, CORS, and subdomain control are the replacement controls.
- **Global token expiry (`SANCTUM_EXPIRATION`).** The framework has per-token `.expires_in(...)` only. If you relied on a global default, set the lifetime at every creation site (a small helper in your app that wraps `PersonalAccessToken::create` keeps it in one place).
- **`TokenAuthenticated` event and audit logging.** No framework event fires on token authentication. If you audited token use from the event, move that logging into your own middleware after `Authenticate`, reading `auth.token()`.
- **Input caps and empty-abilities deny-all.** This crate capped ability count/length and treated an empty list as deny-all. The framework expects you to validate scope lists against your allowed scopes at creation time (see the trap in [Abilities become scopes](#abilities-become-scopes)).
- **Orphan cleanup across model types.** Framework tokens cascade with the user row when the migration declares `cascade_on_delete` (the `tokens_table!()` definition does); there is no cross-type orphan sweep because there are no other tokenable types.

## Configuration

All of this crate's environment variables are dead after migration. Remove them so nobody tunes a system that no longer exists:

| Old variable | Replacement |
|---|---|
| `SANCTUM_EXPIRATION` | Per-token `.expires_in(...)`; no global default |
| `SANCTUM_REFRESH_LAST_USED_AT` | None; the framework throttles last-used writes to once a minute |
| `SANCTUM_STATEFUL_DOMAINS` | None; `stateful_api()` plus cookie/CORS configuration |
| `SANCTUM_TOKEN_PREFIX` | `auth.tokens().prefix("...")` in code |
| `SANCTUM_ROUTES` / `SANCTUM_PREFIX` | Your own `GET /csrf-cookie` route registration |
| `APP_URL` (for `current_application_url_with_port`) | Unchanged as an app setting; the helper itself is gone |

## Testing

`Sanctum::acting_as(&user, &abilities)` becomes the framework feature-test helper. Without `with_scopes`, the acting user has every scope; with it, only the listed ones:

```rust
use laravel::testing::prelude::*;

#[laravel::test]
async fn the_export_cannot_create_orders(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/api/orders")
        .acting_as(&user)
        .with_scopes(["orders:read"])
        .await
        .assert_forbidden();

    Ok(())
}
```

Update tests that asserted this crate's exact `401`/`403` shapes to the framework's `WWW-Authenticate` challenges, and add one test per restricted-token creation path asserting the token was created **with** scopes — that is the regression that matters most in this migration.

## Cutover checklist

- [ ] Laravel Rust 0.6+ in place; `rupirate-sanctum` and the facade `sanctum` feature removed; provider, guard, and middleware registrations deleted.
- [ ] `auth.tokens()` enabled (prefix set if you had one); `stateful_api()` and own `/csrf-cookie` route if you have an SPA.
- [ ] Old token metadata exported; holders notified with date and instructions; multi-model tokens and `["*"]` tokens decided explicitly.
- [ ] Old table renamed, framework table created and migrated, in the same window.
- [ ] Call sites rewritten per the mapping table; every restricted token creation passes `.scopes(...)` explicitly and validates against allowed scopes.
- [ ] Every live token reissued with scopes equal to its old abilities; each API/MCP client verified on an allowed and a denied call.
- [ ] `SANCTUM_*` variables removed; `auth:prune-tokens` scheduled if pruning was scheduled before.
- [ ] Legacy table drop date set; `invalid_token` responses monitored for stragglers.

## Staying on 0.6.0 for now

If you cannot migrate yet, pin the last published API release exactly and stay on its framework line:

```toml
rupirate-sanctum = "=0.6.0" # Laravel Rust 0.5; unmaintained
```

Understand what that pin means: no fixes, including security fixes; no Laravel Rust 0.6+ upgrade for your application, because this crate's table collides with the framework's; and a forced migration later under worse conditions. The pin is a bridge with a date on it, not a destination. Do not start new work on 0.6.0, and do not enable framework tokens alongside it.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/LICENSE).
