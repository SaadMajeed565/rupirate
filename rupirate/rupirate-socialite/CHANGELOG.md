# Changelog

## 0.6.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Framework login throttling applies to credential attempts; social login callbacks are unchanged.

## 0.5.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- The pre-0.4.0 `Facebook` name remains as a deprecated alias in this release.

## 0.4.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.4.0 - 2026-12-18

`rupirate-socialite-providers` merges into this crate: one package
per purpose, one service provider, one config section, one driver
vocabulary. The plain install is unchanged (`default = ["routes",
"facebook"]` reproduces 0.3.0 behaviour exactly); everything else
is opt-in per provider.

Breaking changes:

- New Cargo features: `routes` and `facebook` (both default), plus
  `discord`, `gitlab`, `linkedin`, `spotify`, `twitch`, and
  `bitbucket` (none default). The redirect/callback routes, the
  per-login nonce, the throttle, `http`, and `ProfileResponse` are
  compiled only with `routes`; a driver-only install is
  `default-features = false, features = ["discord"]`. With neither
  routes nor any driver enabled, `SocialiteServiceProvider` refuses
  to boot rather than register nothing. `routes`, `serde`, `subtle`,
  and `log` are no longer unconditional direct dependencies.
- `Facebook` is renamed `FacebookDriver`, joining `DiscordDriver`
  and the rest, and gains `FacebookDriver::NAME = "facebook"`. The
  old name remains as a deprecated type alias for this minor
  release and is removed in 0.5.0. All seven drivers are re-exported
  at the crate root when their feature is enabled.
- `SocialiteConfig` gains a `gitlab_url` field (`GITLAB_URL`,
  default `https://gitlab.com`) and a `gitlab_base_url()` method,
  which breaks struct literals that do not use `..Default::default()`.
  Validation is scoped to the enabled features: the Graph version
  only with `facebook`, the GitLab URL only with `gitlab`, the route
  prefix only with `routes`. `FACEBOOK_GRAPH_VERSION` still defaults
  to `v27.0` and is validated at boot when the Facebook driver is
  enabled, even with the package routes off.
- `Socialite::drivers()` is now built from the enabled features:
  the framework built-ins plus every enabled driver, so the list
  grows beyond the old four names when extra drivers are on.
  `Socialite::routes_enabled()` is `false` when the `routes`
  feature is compiled out, whatever `SOCIALITE_ROUTES` says.
- The Facebook profile fetch now uses the shared hardened fetch
  every driver uses: access token in the `Authorization` header, no
  redirects, a streamed 1 MiB cap, and errors that name the HTTP
  status without echoing the response body. A profile response over
  the cap, or a non-object body, now fails with that shared wording.

Migration from `rupirate-socialite-providers` 0.1.0:

```toml
# before
rupirate-socialite-providers = { version = "0.1", features = ["discord"] }
# after (driver-only, no package routes)
rupirate-socialite = { version = "0.4", default-features = false, features = ["discord"] }
# or keep the defaults and gain the routes covering discord too:
rupirate-socialite = { version = "0.4", features = ["discord"] }
```

- `DiscordDriver`, `GitLabDriver`, `LinkedInDriver`,
  `SpotifyDriver`, `TwitchDriver`, and `BitbucketDriver` keep their
  names, scopes, endpoints, and profile mapping, now at
  `rupirate_socialite::DiscordDriver` and so on.
- `SocialiteProvidersServiceProvider` becomes
  `SocialiteServiceProvider`; `SocialiteProvidersConfig` becomes
  `SocialiteConfig`; `Providers::names()` becomes
  `Socialite::drivers()` (which also lists the framework built-ins
  and Facebook); `Providers::register` is gone, because the one
  service provider registers every enabled driver. Manual
  registration stays possible per driver with
  `app.social().extend(name, ...)`.
- `GITLAB_URL` and the `{PROVIDER}_CLIENT_ID` / `_CLIENT_SECRET` /
  `_REDIRECT_URI` variables are unchanged. Users who had both
  crates delete one dependency and one provider registration, and
  gain routes covering the extra drivers.
- The no-default-provider safety carries over in transformed form:
  the extra six still have no default among them, and a build with
  neither routes nor any driver refuses to boot.

## 0.3.0 - 2026-12-17

- Rebuilt on laravel-rust 0.4. The crate was frozen at 0.2.2 on the
  laravel-rust 0.1 line, so its `SocialiteServiceProvider` no longer
  satisfied a current application's `ServiceProvider` bound. The
  provider registration shape is unchanged; the framework line moved.
  This is a breaking release for anyone still on an older framework.
- Back in the workspace and wired into the rupirate facade 0.4.0 as
  `rupirate::socialite` behind the `socialite` feature.
- Facebook profile mapping hardened: a `/me` response with a missing
  or blank `id` now fails the login instead of returning an empty id,
  the avatar is kept only as an `https` URL, blank or oversized
  fields become `None`, an implausible email is dropped, and profile
  fetch errors no longer carry the underlying client error text.
- `SOCIALITE_PREFIX` is normalized (`auth`, `/auth`, and `/auth/` are
  the same routes) and validated at boot: a URL, a protocol-relative
  `//` prefix, a query or fragment, or route-parameter braces fail
  startup instead of registering unreachable routes.
- Facebook lives only in this crate: `rupirate-socialite-providers`
  no longer ships a Facebook driver, so the two packages compose
  without a registration clash. The Graph API version is now
  configurable through `FACEBOOK_GRAPH_VERSION`, defaulting to
  `v27.0`, validated at boot even when the package routes are off.
  The driver gained `Facebook::new()` / `Default`, `with_version`,
  `with_scopes`, and `from_config`; it is no longer a unit struct,
  and the version constant is renamed `DEFAULT_GRAPH_API_VERSION`
  (was `GRAPH_API_VERSION`).
- Docs: facade-first installation, the boundary against the
  framework's built-in social login and `rupirate-socialite-providers`
  stated plainly, and DOCUMENTATION.md now ships in the published
  crate.

## 0.2.2 - 2026-12-05

Docs only, no code changed. README rewritten short to the two-file spec
and DOCUMENTATION.md created as a full Laravel-style guide, with file
references at the start of each section. The install snippets now say
0.2.2.

## 0.2.1 - 2026-12-05

Docs only, no code changed. The README is rewritten as a walkthrough:
one sign-in example carried end to end, five Concepts sections, and
six narrated steps. The Limitations section now states that Apple
Sign In is not included (planned 0.3.0) and that ID token `exp`,
`iat`, and `nonce` checks are a framework gap.

## 0.2.0 - 2026-12-04

- Facebook Graph API pin bumped from v19.0 (removed by Meta in May
  2026) to **v26.0**, as a named constant (`GRAPH_API_VERSION`) that
  the test suite asserts, so the next sunset is caught by a test.
- Facebook email is no longer marked verified: the `/me` response
  carries no `email_verified` field, so the profile's `email` now
  comes back empty for Facebook logins. A Facebook login never links
  an account by email on its own. (Behavior change, approved.)
- Login nonce (R-M1): every login now carries a per-login nonce in the
  session and a cookie, checked in constant time before the profile is
  fetched. A callback without the nonce, or with the wrong one, is a
  403 and the state is left unconsumed. Logins started before this
  check, and tests running against the social fake, skip it when the
  session holds no nonce.
- Facebook driver now uses the framework's no-redirect provider
  client (`Client::for_provider()`), so credentials only reach
  Facebook.
- Provider errors are no longer reflected: a provider error becomes a
  generic 502 ("the provider returned an error"); the provider's
  `error_description` is logged, never sent back.
- Login routes throttled: 60 requests a minute per client IP, their
  own bucket; over-limit requests get a 429.
- Audit logging through the `log` facade: logins, denials,
  invalid-state callbacks, and provider errors. Never the code, the
  state, or a token.
- Tests: the real login flow is now covered (dummy credentials plus
  the HTTP fake), Google and Facebook logins end to end, state and
  S256 PKCE wiring, the Graph API version, the unverified Facebook
  email, plus a red-team suite (forged callbacks, state reuse,
  wrong-provider callbacks, missing and wrong nonces, provider-error
  reflection, the throttle). Doctests are `no_run` compile-checked
  instead of ignored.
- Documented, not fixed in-crate: no stateless login mode (needs a
  framework change); `Socialite::drivers()` lists only the built-in
  providers plus the ones this package registers; one pending login
  per provider per session.
- Standalone publishing: explicit version, edition, and license in
  `Cargo.toml`, an include list, and `cargo publish --dry-run` passes.
  Not published yet.

## 0.1.0 - 2026-12-02

- Initial release.
- Socialite-style API (`Socialite::driver` / `redirect` / `user`) over
  the framework's social login (Google, GitHub, Microsoft built in).
- Facebook driver (Graph API `/me`, verified email, avatar).
- Ready-made routes `GET /auth/{provider}` and
  `GET /auth/{provider}/callback` (configurable prefix, disable with
  `SOCIALITE_ROUTES=false`); the default callback answers the profile
  as JSON, without tokens.
