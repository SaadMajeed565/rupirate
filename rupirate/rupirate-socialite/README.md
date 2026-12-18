# rupirate-socialite

OAuth login for Laravel Rust, in the Socialite style: send users to a provider to log in, and get their verified profile back.

Inspired by [laravel/socialite](https://github.com/laravel/socialite) and the SocialiteProviders pack, rebuilt natively in Rust on the framework's own social login. Google, GitHub, and Microsoft come from the framework, and this package adds the Socialite-style API, ready-made routes, and one driver per extra provider, each behind its own Cargo feature: Facebook, Discord, GitLab, LinkedIn, Spotify, Twitch, and Bitbucket. This package is not affiliated with Laravel or SocialiteProviders.

The framework owns the login itself: the random state, the PKCE challenge, the session check, and the code exchange. This package is the Socialite-shaped layer on top, plus the drivers and the ready-made routes. One package, one service provider, one config section: `rupirate-socialite-providers` merged into this crate in 0.4.0.

## Features

- Redirect and callback routes for every provider, under `/auth` by default (the `routes` feature, on by default).
- Google, GitHub, and Microsoft drivers from the framework, plus seven feature-gated drivers in this package: `facebook` (on by default), `discord`, `gitlab`, `linkedin`, `spotify`, `twitch`, and `bitbucket`. Enable only the providers you offer; there is no default among the extra six.
- Facebook's Graph API version is configurable through `FACEBOOK_GRAPH_VERSION` (`v27.0` by default), and a self-hosted GitLab through `GITLAB_URL`; both are validated at boot when their driver is enabled.
- The verified profile as JSON, with the access token left out of the response.
- A per-login nonce, checked in constant time, on top of the framework state and S256 PKCE.
- Extra scopes and authorization parameters on any login.
- Login routes throttled at 60 requests a minute per client IP.
- Audit logging of logins, denials, and failed callbacks, never of secrets.
- Honest email verification: an address is marked verified only when the provider states it verified it (Facebook and Spotify emails arrive unverified), so account linking by `verified_email` stays safe.
- Access tokens travel in the `Authorization` header, never in a URL, and profile errors name the provider and HTTP status without echoing the response body. Profile responses are capped at 1 MiB.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["socialite"] }
```

```bash
# Or with cargo:
cargo add rupirate --features socialite
```

Examples use the facade paths (`rupirate::socialite::`). If you installed the crate directly, use `rupirate_socialite::` instead.

```toml
# Or install the crate directly. The default features are the routes
# and the Facebook driver; name any extra providers you offer:
[dependencies]
rupirate-socialite = { version = "0.4.0", features = ["discord", "gitlab"] }
```

```toml
# Driver-only, no package routes:
[dependencies]
rupirate-socialite = { version = "0.4.0", default-features = false, features = ["discord"] }
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-socialite = { path = "../rupirate-socialite", features = ["discord", "gitlab"] }
```

Register the provider in `src/app.rs`:

```rust
use laravel::Application;
use rupirate::socialite::SocialiteServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(SocialiteServiceProvider);
});
```

One provider registration wires everything: the `Socialite` service, every enabled driver, and the routes. With neither the `routes` feature nor any driver feature enabled, the provider refuses to boot rather than register nothing.

Set a provider's credentials in the environment:

```env
GOOGLE_CLIENT_ID=...
GOOGLE_CLIENT_SECRET=...
GOOGLE_REDIRECT_URI=https://example.com/auth/google/callback
```

A provider is configured only when both its client ID and secret are set. The package ships no migrations, so there is nothing to migrate.

## Quick Start

The package routes already handle the login: send Taylor to `/auth/google`, and the callback at `/auth/google/callback` returns her profile as JSON. The same routes serve every enabled driver: with the `discord` feature on, `/auth/discord` starts a Discord login. To log her in, set `SOCIALITE_ROUTES=false` and write your own callback:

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
| `SOCIALITE_ROUTES` | `true` | Register the package redirect and callback routes (needs the `routes` feature) |
| `SOCIALITE_PREFIX` | `/auth` | URL prefix of the package routes |
| `FACEBOOK_GRAPH_VERSION` | `v27.0` | Graph API version the Facebook driver calls; validated at boot when the `facebook` feature is enabled, even with the package routes off |
| `GITLAB_URL` | `https://gitlab.com` | Self-hosted GitLab address for the `gitlab` driver; validated at boot when the `gitlab` feature is enabled |
| `{PROVIDER}_CLIENT_ID` | _(unset)_ | The provider client ID, such as `GOOGLE_CLIENT_ID` |
| `{PROVIDER}_CLIENT_SECRET` | _(unset)_ | The provider client secret |
| `{PROVIDER}_REDIRECT_URI` | `/auth/{provider}/callback` | The callback URL registered with the provider |

## Migrating from rupirate-socialite-providers

The six extra drivers moved into this crate in 0.4.0. The change is mechanical:

```toml
# before
rupirate-socialite-providers = { version = "0.1", features = ["discord"] }
# after (driver-only, no package routes)
rupirate-socialite = { version = "0.4", default-features = false, features = ["discord"] }
# or keep the defaults and gain the routes covering discord too:
rupirate-socialite = { version = "0.4", features = ["discord"] }
```

`DiscordDriver`, `GitLabDriver`, `LinkedInDriver`, `SpotifyDriver`, `TwitchDriver`, and `BitbucketDriver` keep their names, now at `rupirate_socialite::DiscordDriver` and so on. `SocialiteProvidersServiceProvider` becomes `SocialiteServiceProvider`, `SocialiteProvidersConfig` becomes `SocialiteConfig`, and `Providers::names()` becomes `Socialite::drivers()` (which also lists the framework built-ins and Facebook). `Providers::register` is gone: the one service provider registers every enabled driver, and manual registration stays possible per driver with `app.social().extend(name, ...)`. `GITLAB_URL` is unchanged. If you had both crates, delete one dependency and one provider registration.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-socialite/DOCUMENTATION.md) for the full guide.

## Limitations

- No Apple Sign In: its client secret is a signed ES256 JWT, not a static secret, and its callback is a form POST, so it needs a POST route and possibly framework changes. X, Reddit, Slack, and Steam likewise cannot be drivers through the current framework contract; the documentation explains each one.
- No stateless mode. The framework keeps the login state and PKCE verifier in the session for every driver, so the routes belong in the `web` group.
- The framework does not check the ID token `exp`, `iat`, or `nonce` claims. It checks the audience, and Google and Microsoft check the issuer.
- No live provider round-trip has been tested. The tests run against the framework fakes and dummy credentials, and the crate has never run in a real app.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-socialite/LICENSE).
