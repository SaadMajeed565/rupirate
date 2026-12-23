# rupirate-socialite

[![crates.io](https://img.shields.io/crates/v/rupirate-socialite.svg)](https://crates.io/crates/rupirate-socialite)
[![downloads](https://img.shields.io/crates/d/rupirate-socialite.svg)](https://crates.io/crates/rupirate-socialite)
[![license](https://img.shields.io/crates/l/rupirate-socialite.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-socialite/LICENSE)
[![docs.rs](https://docs.rs/rupirate-socialite/badge.svg)](https://docs.rs/rupirate-socialite)

Socialite gives your Laravel Rust application OAuth login: send users to a provider to log in, and get their verified profile back. Google, GitHub, and Microsoft drivers come from the framework's social login, which owns the login itself: the random state, the PKCE challenge, the session check, and the code exchange. This package adds the `Socialite` service, ready-made redirect and callback routes, and one driver per extra provider, each behind its own Cargo feature: Facebook, Discord, GitLab, LinkedIn, Spotify, Twitch, and Bitbucket. One package, one service provider, one config section.

## Features

- Redirect and callback routes for every provider, under `/auth` by default (the `routes` feature, on by default).
- Google, GitHub, and Microsoft from the framework, plus seven feature-gated drivers in this package: `facebook` (on by default), `discord`, `gitlab`, `linkedin`, `spotify`, `twitch`, and `bitbucket`. Enable only the providers you offer.
- Facebook's Graph API version is configurable through `FACEBOOK_GRAPH_VERSION` (`v27.0` by default), and a self-hosted GitLab through `GITLAB_URL`; both are validated at boot when their driver is enabled.
- The verified profile as JSON, with the access token left out of the response.
- A per-login nonce, checked in constant time, on top of the framework state and S256 PKCE.
- Extra scopes and authorization parameters on any login.
- Login routes throttled at 60 requests a minute per client network (IPv4 address, IPv6 /64).
- Audit logging of logins, denials, and failed callbacks, never of secrets.
- Honest email verification: an address is marked verified only when the provider states it verified it, so account linking by `verified_email` stays safe. Facebook and Spotify emails arrive unverified.
- Access tokens travel in the `Authorization` header, never in a URL, and profile errors name the provider and HTTP status without echoing the response body. Profile responses are capped at 1 MiB.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable. The `socialite` feature brings the routes and the Facebook driver; each extra provider has its own forwarding feature:

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["socialite", "socialite_discord", "socialite_gitlab"] }
```

```bash
cargo add rupirate --features socialite,socialite_discord
```

Or install the crate directly. The default features are the routes and the Facebook driver; name any extra providers you offer:

```toml
[dependencies]
rupirate-socialite = { version = "0.5.0", features = ["discord", "gitlab"] }
```

A driver-only install compiles no package routes:

```toml
[dependencies]
rupirate-socialite = { version = "0.5.0", default-features = false, features = ["discord"] }
```

Examples use the facade paths (`rupirate::socialite::`). If you installed the crate directly, use `rupirate_socialite::` instead.

Register the provider:

```rust
use laravel::Application;
use rupirate::socialite::SocialiteServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(SocialiteServiceProvider);
});
```

One provider registration wires everything: the `Socialite` service, every enabled driver, and the routes. With neither the `routes` feature nor any driver feature enabled, the provider refuses to boot rather than register nothing. The package ships no migrations, so there is nothing to migrate.

Set a provider's credentials in the environment:

```text
GOOGLE_CLIENT_ID=your-client-id
GOOGLE_CLIENT_SECRET=your-client-secret
GOOGLE_REDIRECT_URI=https://example.com/auth/google/callback
```

A provider is configured only when both its client ID and secret are set.

## Quick Start

The package routes already handle the login: send the user to `/auth/google`, and the callback at `/auth/google/callback` returns the profile as JSON, without the access token. The same routes serve every enabled driver: with the `discord` feature on, `/auth/discord` starts a Discord login.

The package routes never log anyone in. For a real login, turn them off with `SOCIALITE_ROUTES=false` and write your own callback:

```rust
use laravel::auth::social::Provider;
use laravel::container::Inject;
use laravel::http::Redirect;
use laravel::routing::Params;
use rupirate::socialite::Socialite;

pub async fn callback(
    Params(provider): Params<Provider>,
    socialite: Inject<Socialite>,
) -> laravel::Result<Redirect> {
    let profile = socialite.user(provider).await?;
    // Find or create the user by `profile.provider` + `profile.id`,
    // then log them in.
    Ok(Redirect::to("/dashboard"))
}
```

Link by provider plus id, not by email. The id never changes, and the email is only filled when the provider verified it. `Socialite::drivers()` lists the framework built-ins plus every driver this build enabled, for building "log in with" links that match the compiled drivers.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `SOCIALITE_ROUTES` | `true` | Register the package redirect and callback routes (needs the `routes` feature). |
| `SOCIALITE_PREFIX` | `/auth` | URL prefix of the package routes. |
| `FACEBOOK_GRAPH_VERSION` | `v27.0` | Graph API version the Facebook driver calls. Validated at boot when the `facebook` feature is enabled, even with the package routes off. |
| `GITLAB_URL` | `https://gitlab.com` | Self-hosted GitLab address for the `gitlab` driver. Validated at boot when the `gitlab` feature is enabled. |
| `{PROVIDER}_CLIENT_ID` | unset | The provider client ID, such as `GOOGLE_CLIENT_ID`. |
| `{PROVIDER}_CLIENT_SECRET` | unset | The provider client secret. |
| `{PROVIDER}_REDIRECT_URI` | `/auth/{provider}/callback` | The callback URL registered with the provider. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-socialite/DOCUMENTATION.md) for the full guide: the redirect and callback, the profile, every provider, extra scopes, custom drivers, security, and testing.

## Limitations

- No Apple Sign In, X, Reddit, Slack, or Steam. Each needs a framework change first; the guide explains why for each one.
- No stateless mode. The framework keeps the login state and PKCE verifier in the session for every driver, so the routes belong in the `web` group.
- The framework does not check the ID token `exp`, `iat`, or `nonce` claims. It checks the audience, and Google and Microsoft check the issuer.
- No live provider round-trip has been tested. The tests run against the framework fakes and dummy credentials.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-socialite/LICENSE).
