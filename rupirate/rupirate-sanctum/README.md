# rupirate-sanctum — deprecated, use framework tokens

[![crates.io](https://img.shields.io/crates/v/rupirate-sanctum.svg)](https://crates.io/crates/rupirate-sanctum)
[![downloads](https://img.shields.io/crates/d/rupirate-sanctum.svg)](https://crates.io/crates/rupirate-sanctum)
[![license](https://img.shields.io/crates/l/rupirate-sanctum.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/LICENSE)

**This crate is deprecated and retired.** Laravel Rust 0.6 added framework personal access tokens and SPA session API authentication — issue/list/find/revoke, scopes, expiry, last-used tracking, pruning, token prefix, bearer authentication, and cookie-based SPA auth — duplicating about 90% of what this package did. Rupirate fills gaps in the framework; it does not fight it, so this package ends here instead of remaining a second token system.

This final 0.8.0 release is a **pointer only**. It carries no API, no provider, no guard, no middleware, and no migrations. Code importing `rupirate_sanctum::` (or `rupirate::sanctum::` through the facade) will not compile against 0.8.0. That break is deliberate: nobody should upgrade into a silently empty authentication layer. There is no re-export shim, because the survivor is the framework itself and its vocabulary (scopes, `RequireScopes`, `token_can`) is not this crate's vocabulary (abilities, `CheckAbilities`, `can`) — a fake-compatible shim would keep the parallel vocabulary alive.

This is the final release. After a ~90-day grace window from publishing, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

Remove this crate (and the `sanctum` facade feature, if you used it), move to Laravel Rust 0.6 or newer, and use the framework:

```toml
# Before (last API release; do not upgrade this line to 0.8)
rupirate-sanctum = "=0.6.0"
# or: rupirate = { version = "0.6", features = ["sanctum"] }

# After: no token crate at all — tokens are in laravel-rust 0.6+
laravel-rust = "0.7"
```

```rust
// Enable framework tokens alongside your session guard:
Application::configure()
    .with_auth(|auth, _| {
        auth.session::<model::Users<User>>();
        auth.tokens(); // .prefix("acme_") if you used SANCTUM_TOKEN_PREFIX
    });
```

Abilities become scopes. The strings can stay exactly as they are (`"notes:read"` is a fine scope name); only the checking code changes: `CheckAbilities::new([...])` becomes `RequireScopes::all([...])`, `CheckAbility::new([...])` becomes `RequireScopes::any([...])`, and `token.can("...")` becomes `user.token_can("...")`. For SPA cookie auth, replace `EnsureFrontendRequestsAreStateful` and the provider's `csrf-cookie` route with the framework's `stateful_api()` middleware config and your own `GET /csrf-cookie` route.

Two warnings, both breaking:

- **Same table name, incompatible schema.** Both systems call the table `personal_access_tokens`, but this crate stored `tokenable_type` / `tokenable_id` / `abilities` and the framework stores `user_id` / `scopes`. Do not enable both migrations. Rename or drop the old table, then create the framework table with the `laravel::auth::tokens_table!()` migration.
- **Tokens cannot migrate; reissue is required.** The stored hashes were computed over different inputs, so the framework cannot verify a token this crate issued, and there is no import path. Every holder — users, scripts, API clients, MCP clients — must be issued a fresh framework token with the same scopes the old token's abilities granted. Old tokens stop working at cutover, so schedule it and tell holders first.

One behaviour trap: a sanctum token created with an empty ability list could do nothing, but a framework token created without `.scopes(...)` can do **everything**. Always pass `.scopes([...])` explicitly for restricted tokens, and validate the list against your application's allowed scopes.

The full guide — call-by-call mapping, schema migration steps, the reissue procedure, SPA changes, what has no framework equivalent (multi-model tokens, token callbacks, the stateful-domain allowlist, the `TokenAuthenticated` event), and notes for API/MCP clients — is in [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/DOCUMENTATION.md).

If you must stay on the old API for now, pin the last published API release and plan the migration; do not start new work on it:

```toml
rupirate-sanctum = "=0.6.0" # Laravel Rust 0.5 line; unmaintained
```

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sanctum/LICENSE).
