# rupirate-socialite-providers: Completion Report

**Date:** 2026-12-15. **Version:** 0.1.0 (not published, not pushed, no commits, per instructions).
**Necessity:** PASS, verified against installed laravel-rust 0.3.0 source. The framework registers exactly Google, GitHub, and Microsoft (`laravel-rust-0.3.0/src/auth/social/drivers.rs`, `Drivers::default`) and exposes the `Driver` trait plus `Drivers::extend` for additions. Grep for facebook/discord/gitlab/linkedin/spotify/twitch/bitbucket in the framework auth tree finds only doc examples (a GitLab example driver in comments), no shipped drivers. This package fills the gap through the framework extension point only: no parallel login flow, no routes, no token exchange of its own. The frozen rupirate-socialite 0.2.2 (crates.io only) is untouched and not duplicated; its core overlap is exactly what this package avoids.

## Framework contract (verified in source)

- The framework owns state (40 random chars, constant-time session check, single use), PKCE S256 for every driver, the callback, and the code exchange. The exchange posts `client_id` and `client_secret` in the form and expects a standard token response with a top-level `access_token`.
- A driver supplies only `authorize_url`, `token_url`, `scopes`, and `user(&Tokens) -> Profile`.
- OAuth clients come from the framework's `{PROVIDER}_CLIENT_ID` / `_CLIENT_SECRET` / `_REDIRECT_URI` variables. This package adds only `GITLAB_URL` and `FACEBOOK_GRAPH_VERSION`.

## API shape

One concept per type, one driver class per provider, one Cargo feature per driver (default: `facebook`):

- `SocialiteProvidersServiceProvider`: discovers the config section, registers enabled drivers, validates config at boot, refuses to boot with no provider feature enabled.
- `Providers::register(&mut Drivers)` and `Providers::names()`: registration helper and the compiled provider list.
- Drivers: `FacebookDriver`, `DiscordDriver`, `GitLabDriver` (gitlab.com or self-hosted), `LinkedInDriver`, `SpotifyDriver`, `TwitchDriver`, `BitbucketDriver`. Each has a `NAME` constant and a `with_scopes` builder (renamed from `scopes`, which shadowed the trait method and broke callers). Facebook and GitLab also have `from_config`; GitLab has `at(url)` for one self-hosted server.
- `SocialiteProvidersConfig`: the two driver-specific env settings, validated.

Profile mapping is honest about email verification: verified only when the provider states it (Discord `verified`, OIDC `email_verified` boolean true, Bitbucket primary plus `is_confirmed`). Facebook and Spotify emails arrive unverified. A profile without an ID fails the login. Avatar URLs must be https; email must be one plausible address; field lengths are capped.

## Apple: deliberately not a driver (deviation from the scope sketch, with evidence)

The sketch named Apple. A draft Apple driver existed in the tree; I removed it because it cannot work through the framework contract and would have shipped broken:

- Apple requires `response_mode=form_post` whenever the `name` or `email` scope is requested (Apple's authorization documentation). The framework callback reads `code` and `state` from the query string only (`auth/social/mod.rs` `callback()`), so a form-post callback is invisible to it. The draft requested `openid email` with the default query response mode, which Apple rejects with `invalid_request`.
- Apple does not support PKCE; the framework sends a code challenge and verifier for every driver with no opt-out hook.
- Apple's client secret is an ES256 JWT the app signs and rotates (max six months); the package cannot sign it without holding the private key.

Apple, X, Reddit, Slack, and Steam are documented in DOCUMENTATION.md under "Providers That Cannot Be Drivers" with the reason each needs a framework change first (form-post callback support, token-request Basic auth hook, nested token response, OpenID 2.0).

## Hostile pass

Attacked as a hostile caller and hostile provider; fixes landed with tests:

- Profile fetches use the framework's provider client (`Client::for_provider`, no redirects, no retries), the same client the built-in drivers use, instead of the application client that follows redirects. The access token travels in the `Authorization` header, never the URL.
- Profile bodies are streamed with a 1 MiB cap enforced during the read, must be a JSON object, and errors name the provider and HTTP status only: never the body, token, or URL (tested with a loopback server echoing the token and markup).
- OIDC drivers (GitLab, LinkedIn, Twitch) map userinfo through the package's checked mapper instead of the framework helper, which passes the `picture` claim through unchecked. A `javascript:` avatar and a string `"true"` email_verified are refused/downgraded in tests.
- Discord avatar construction requires a numeric snowflake ID and an alphanumeric hash, so a hostile ID cannot smuggle path segments into the CDN URL.
- Bitbucket UUID must be a single braced alphanumeric/hyphen value; `{{abc}}` and `{a/b}` fail.
- Self-hosted GitLab URL validation: https only (loopback http aside), no credentials, query, fragment, backslash, percent-escaped host, dot segments, or out-of-range port. Errors never echo the URL. Facebook Graph version must be `v<major>.<minor>` with short numeric parts, so it cannot traverse into another Graph path.
- Scope replacement lists are validated: non-empty, at most 32, each a single printable token, so a scope cannot smuggle a second scope.
- Email fields must be one plausible address (no lists, headers, whitespace, or CRLF) before they can be marked verified and used for account linking.
- State, nonce, PKCE, redirect URI, and the token exchange are the framework's; there is no package code to attack there, and no package logging of tokens anywhere. Driver structs hold no secrets, so their `Debug` output is safe.

## Tests

29 tests passing with `--all-features`: 25 unit (driver URL/scope/mapping, hostile profile shapes, config validation, loopback profile-fetch tests for header token, error non-echo, oversized and non-object bodies) and 4 integration (registration of every enabled provider through the framework social fake, callback profile, unknown provider 404, denied login 403). 3 doc examples are `ignore`d (they need a full application). Clippy `--all-features --all-targets -D warnings` clean, `cargo fmt --check` clean, feature matrix checked with zero warnings (none, default, gitlab-only, twitch-only, bitbucket-only, all), and `cargo publish --dry-run` passes (20 files, 45.1KiB compressed).

Verification ran in isolated copies under `~/workspace/.tmpdir/iso-spcodes/` with a shared target dir, because the shared workspace resolution was broken by parallel builders (facade/excel version mismatch) and its target lock was saturated. The crates are workspace members (already listed in `~/workspace/rupirate/Cargo.toml`); a workspace-level run by the coordinator is still owed once resolution is coherent. Cargo.lock was left alone.

## Facade wiring spec (coordinator)

- `rupirate/Cargo.toml`: `rupirate-socialite-providers = { version = "0.1", path = "../rupirate-socialite-providers", optional = true }`
- Feature: `socialite-providers = ["dep:rupirate-socialite-providers"]` (enables the crate default, Facebook). Optional per-provider forwarding, following the cashier-paddle pattern: `socialite-providers-discord = ["socialite-providers", "rupirate-socialite-providers/discord"]`, and likewise for gitlab, linkedin, spotify, twitch, bitbucket. The docs currently tell users to install the crate directly to choose providers; update them if forwarding features land.
- `rupirate/src/lib.rs`: `#[cfg(feature = "socialite-providers")] pub use rupirate_socialite_providers as socialite_providers;`
- docs.rs: no special metadata needed; the crate has no docs.rs-only features. Note the facade's existing `socialite` feature (frozen 0.2.2) is a different package; both can coexist, but registering both providers under `facebook` means the later registration wins.

## Caveats and needs from the user

- Own audit, not independent. Never run in a real application and never against live provider accounts: profile mapping is tested against recorded response shapes and a loopback fake, registration against the framework's social fake. A provider changing its profile shape, scope rules, or token-endpoint authentication can break a driver until updated. Live verification needs real OAuth apps at each provider (Facebook app review and LinkedIn product enablement gate scopes in particular).
- Bitbucket and Spotify token endpoints are documented with HTTP Basic client authentication; both are widely used with form-body credentials through League/Socialite in PHP, which is the shape the framework sends, but this was not proven live.
- Design defaults are mine: Facebook as the default feature, unverified Facebook/Spotify email, boot failure with no provider feature, Apple excluded. All overridable.
- Nothing published, pushed, or committed. Ship needs the user's approval, then crates.io publish, GitHub push, and the facade wiring above.
