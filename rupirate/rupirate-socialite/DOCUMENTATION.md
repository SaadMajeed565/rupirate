# rupirate-socialite

- [Introduction](#introduction)
- [Installation](#installation)
  - [Choosing providers](#choosing-providers)
- [Getting Started](#getting-started)
- [Redirect and Callback](#redirect-and-callback)
  - [The redirect](#the-redirect)
  - [The callback](#the-callback)
- [The Profile](#the-profile)
  - [Email verification](#email-verification)
  - [Storing the token](#storing-the-token)
- [Providers](#providers)
  - [Facebook](#facebook)
  - [Discord](#discord)
  - [GitLab](#gitlab)
  - [LinkedIn](#linkedin)
  - [Spotify](#spotify)
  - [Twitch](#twitch)
  - [Bitbucket](#bitbucket)
  - [Providers that cannot be drivers](#providers-that-cannot-be-drivers)
- [Extra Scopes and Parameters](#extra-scopes-and-parameters)
- [Custom Drivers](#custom-drivers)
- [Security](#security)
  - [The login nonce](#the-login-nonce)
  - [Throttling](#throttling)
  - [Audit logging](#audit-logging)
  - [Provider errors](#provider-errors)
- [Testing](#testing)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Socialite methods](#socialite-methods)
  - [Driver types](#driver-types)
- [Migrating from rupirate-socialite-providers](#migrating-from-rupirate-socialite-providers)
- [Troubleshooting](#troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Socialite lets users log in with a provider account instead of a password. You send the user to the provider, the provider checks them, and your app gets their verified profile back.

A **provider** is where the user logs in: Google, GitHub, Microsoft, Facebook, Discord, GitLab, LinkedIn, Spotify, Twitch, or Bitbucket. Your app never sees the password. A **login** has two halves: the redirect sends the user to the provider, and the callback receives them back with their **profile**. The **`Socialite` service** (`src/socialite.rs`) runs the flow with three calls: `redirect`, `user`, and `driver`. The **package routes** (`src/http.rs`) are a demo, not a login: they return the profile as JSON and never log anyone in.

The framework owns the login itself: the random state, the PKCE challenge, the session check, and the code exchange, plus the Google, GitHub, and Microsoft drivers. This package adds the `Socialite` service, the ready-made routes, the per-login nonce, and one driver per extra provider, each behind its own Cargo feature: Facebook, Discord, GitLab, LinkedIn, Spotify, Twitch, and Bitbucket. One package, one service provider, one config section.

This guide uses one example throughout: a web app where Taylor clicks "Sign in with Google". She is sent to Google, logs in there, and comes back to the app, which gets her profile and gives her an account. Swap in your own provider and user. The flow stays the same.

```mermaid
sequenceDiagram
    participant Taylor
    participant App
    participant Google
    Taylor->>App: GET /auth/google
    App->>Taylor: redirect with state and PKCE challenge
    Taylor->>Google: log in and approve
    Google->>Taylor: redirect to /auth/google/callback?code&state
    Taylor->>App: GET callback
    App->>Google: exchange code, read profile
    Google-->>App: verified profile
    App->>Taylor: account session, redirect to /dashboard
```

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

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::socialite::SocialiteServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(SocialiteServiceProvider);
});
```

The provider registers the `Socialite` service as a singleton, registers every enabled driver, and registers the package routes. It validates the config section at boot, so a bad Graph version, GitLab URL, or route prefix fails startup instead of the first login. With neither the `routes` feature nor any driver feature enabled it refuses to boot rather than register nothing. The package ships no migrations, so there is nothing to migrate, and there is no config file to publish: every setting comes from an environment variable and has a default. See [Configuration](#configuration).

### Choosing providers

You choose providers at compile time, one Cargo feature per driver: `facebook`, `discord`, `gitlab`, `linkedin`, `spotify`, `twitch`, and `bitbucket`, plus `routes` for the ready-made routes. The default features are `routes` and `facebook`. There is no default among the extra six, so name the providers you offer and the rest are not compiled at all.

Through the facade, the forwarding features are `socialite_facebook`, `socialite_discord`, `socialite_gitlab`, `socialite_linkedin`, `socialite_spotify`, `socialite_twitch`, and `socialite_bitbucket`, each of which also enables `socialite`. A driver-only install turns the defaults off (`default-features = false, features = ["discord"]`) and compiles no routes. With neither routes nor any driver enabled, the service provider refuses to boot and names the features to choose from, instead of registering nothing and answering `404` to every login.

`Socialite::drivers()` returns the framework built-ins plus every driver this build enabled, in registration order, which keeps your "log in with" links in step with the compiled drivers:

```rust
use rupirate::socialite::Socialite;

pub fn login_links() -> Vec<String> {
    Socialite::drivers()
        .iter()
        .map(|name| format!("/auth/{name}"))
        .collect()
}
```

A driver an app registers itself works in the flow but is not listed there. The framework keeps its driver registry private, so the list cannot read it. List custom drivers in the app's own code.

Each driver type is re-exported at the crate root when its feature is on (`rupirate::socialite::DiscordDriver`), carries a `NAME` constant with its provider name, and offers `new()`, `Default`, and `with_scopes(..)`. You configure each provider's OAuth client with variables named after the provider, such as `DISCORD_CLIENT_ID` and `DISCORD_CLIENT_SECRET`. A provider whose client ID or secret is not set answers `404`, the same as an unknown provider name, so visitors cannot learn how the application is configured. The log names the variables to set.

## Getting Started

Set Google's credentials in the environment:

```text
GOOGLE_CLIENT_ID=your-client-id
GOOGLE_CLIENT_SECRET=your-client-secret
GOOGLE_REDIRECT_URI=https://example.com/auth/google/callback
```

Both the client ID and the secret must be set, or Google is not configured. The redirect URI defaults to `/auth/google/callback` when unset.

Taylor clicks "Sign in with Google". Your app sends her to `/auth/google`, Google asks her to log in, and Google sends her back to `/auth/google/callback`. The package callback returns her profile as JSON:

```json
{"provider":"google","id":"1234","name":"Taylor","nickname":null,"email":"taylor@example.com","avatar":null}
```

That is all the package routes do. They never log anyone in, and the access token is left out of the JSON on purpose. The real login happens in your own callback, which you write with the `Socialite` service. The service lives in `src/socialite.rs`:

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

Turn the package routes off first, with `SOCIALITE_ROUTES=false`, so your routes own the URLs. Link by provider plus id, not by email. The id never changes for that user at that provider.

## Redirect and Callback

The two handlers live in `src/http.rs`, compiled only with the `routes` feature. They run on the `web` group, so the login has a session. A login outside the `web` group fails: the state and the PKCE verifier live in the session.

| Route | What it does |
|---|---|
| `GET {prefix}/{provider}` | Sends the user to the provider to log in. |
| `GET {prefix}/{provider}/callback` | Receives the user back and returns the profile as JSON. |

The `{prefix}` is `/auth` by default. Change it with `SOCIALITE_PREFIX`, together with the providers' `{PROVIDER}_REDIRECT_URI` values.

### The redirect

Send Taylor to Google with `Socialite::redirect`:

```rust
use laravel::auth::social::Provider;
use laravel::container::Inject;
use laravel::http::Redirect;
use laravel::routing::Params;
use rupirate::socialite::Socialite;

pub async fn redirect(
    Params(provider): Params<Provider>,
    socialite: Inject<Socialite>,
) -> laravel::Result<Redirect> {
    socialite.redirect(provider)
}
```

This is the handler the package route already runs for you. You only need to write it yourself when you turn the package routes off.

The redirect stores a 40-character random state and a 64-character PKCE verifier in the session, under `social.{provider}`, and sends Taylor to Google with the state and the S256 challenge. The state is compared in constant time on the callback and consumed single-use, so a replayed callback fails. A second login with the same provider overwrites the first: only one login per provider can be pending in a session at a time.

A login with an unknown provider, or one whose credentials are not set, fails with a 404. The 404 says only "Not Found", so visitors do not find out how the app is configured. A warning in the log names the variables to set.

**Note:** An Inertia visit to the redirect gets a 409 with an `X-Inertia-Location` header instead of a redirect, so the browser goes to the provider with a full page load.

### The callback

Google sends Taylor back to `/auth/google/callback` with a code and the state. The package callback checks the login nonce, exchanges the code, and returns her profile as JSON. The nonce check runs before the profile is fetched.

Write your own callback when you want a real login. It calls `socialite.user(provider)`, which returns the full profile including the access token, as in [Getting Started](#getting-started). Each login's callback works once. A callback that does not match a login this session started fails, and the state is already consumed, so a retry starts a new login from the redirect.

| Failure | Response |
|---|---|
| Taylor cancels the login at the provider | 403 |
| The callback state does not match the session, the login already finished, or the provider sent no code | 403 |
| The provider is unknown or not configured | 404 |
| The provider reports an error, or its response cannot be trusted | 502 |
| The profile has no id | 502 |

## The Profile

The profile is the `social::User` the framework returns, re-exported here as `SocialUser`. `ProfileResponse` is the JSON shape the package callback returns, and it lives in `src/socialite.rs`, compiled only with the `routes` feature. It leaves the token out: the callback answers the browser, and the token belongs in server-side code.

| Field | Type | What it is |
|---|---|---|
| `provider` | `Provider` | The provider Taylor logged in with, such as `google`. |
| `id` | `String` | Her id at the provider. It never changes, so it is the key you link your account to. |
| `name` | `Option<String>` | Her full name, when the provider has it. |
| `nickname` | `Option<String>` | Her handle, such as a GitHub login. |
| `email` | `Option<Email>` | Her email address, with whether the provider verified it. |
| `avatar` | `Option<String>` | The URL of her avatar. |
| `token` | `Token` | The access token, refresh token, expiry, and granted scopes. |
| `raw` | `serde_json::Value` | The profile exactly as the provider sent it. |

The JSON callback turns the profile into `ProfileResponse`, so `email` there is a plain string or `null`, and `token` and `raw` are absent. Use `verified_email()` to read the email: it returns the address only when the provider verified it.

```rust
use laravel::auth::social::User;

pub fn linking_email(profile: &User) -> Option<&str> {
    profile.verified_email()
}
```

For Taylor's Google login this returns `Some("taylor@example.com")`.

### Email verification

The profile email is only filled when the provider verified the address. `verified_email()` is the account-linking key. Google and Microsoft attest through their ID tokens, and GitHub attests through its `/user/emails` endpoint, which returns the primary address with its verified flag.

Facebook does not attest in its `/me` response: there is no `email_verified` field. The Facebook driver marks the email unverified, so the profile email comes back empty for a Facebook login. A Facebook login never links an account by email on its own. Ask the user to confirm the address another way, or link by the Facebook id instead. Spotify likewise does not state verification, so its emails arrive unverified. Discord's `verified` flag, the OpenID Connect `email_verified` claim (GitLab, LinkedIn, Twitch), and Bitbucket's `is_confirmed` do attest, and those addresses carry the verified flag. Only the boolean `true` counts, never a truthy string.

Avatar URLs are kept only when they are `https` URLs. A provider response is untrusted input that ends up in an image tag, so a `javascript:` or `data:` value is dropped during mapping. A profile without an ID fails the login; a driver never returns a half-built profile you might match an account by.

### Storing the token

The callback in your own handler returns the full profile, including the token. If you keep the token, encrypt it before you store it. `Token` derives `Serialize`, so the framework encryption works on it directly:

```rust
use laravel::auth::social::{Token, User};

pub fn encrypt_token(profile: &User) -> laravel::Result<String> {
    laravel::crypt::encrypt(&profile.token)
}

pub fn decrypt_token(encrypted: &str) -> laravel::Result<Token> {
    laravel::crypt::decrypt(encrypted)
}
```

Never put a token in a response body, a log line, or a URL. Debug output redacts the access and refresh tokens, but serialized output does not: serializing a `User` writes the tokens in plain text.

**Note:** `Token` also implements `Encryptable` for model attribute encryption, but only when the framework `database` feature is on. Without that feature, use `laravel::crypt::encrypt` as above.

## Providers

The drivers live in `src/drivers/`, one file per provider, each behind its own Cargo feature. The framework ships Google, GitHub, and Microsoft; this package adds the other seven.

| Provider | Driver | Scopes by default |
|---|---|---|
| `google` | framework built-in (OpenID Connect) | `openid`, `email`, `profile` |
| `github` | framework built-in (OAuth) | `read:user`, `user:email` |
| `microsoft` | framework built-in (OpenID Connect) | `openid`, `email`, `profile` |
| `facebook` | `FacebookDriver` (Graph API, `v27.0` by default) | `email`, `public_profile` |
| `discord` | `DiscordDriver` | `identify`, `email` |
| `gitlab` | `GitLabDriver` (OpenID Connect) | `openid`, `profile`, `email` |
| `linkedin` | `LinkedInDriver` (OpenID Connect) | `openid`, `profile`, `email` |
| `spotify` | `SpotifyDriver` | `user-read-private`, `user-read-email` |
| `twitch` | `TwitchDriver` (OpenID Connect) | `openid`, `user:read:email` |
| `bitbucket` | `BitbucketDriver` | `account`, `email` |

### Facebook

The Facebook driver lives in `src/drivers/facebook.rs`. The Graph API version it calls is configurable: set `FACEBOOK_GRAPH_VERSION` in the environment, and the service provider registers the driver on that version. The default is `v27.0`, named in one public constant, and all three URLs (authorize, token exchange, and the profile read) are built from the configured version:

```rust
use rupirate::socialite::drivers::facebook::DEFAULT_GRAPH_API_VERSION;

pub fn graph_version() -> &'static str {
    DEFAULT_GRAPH_API_VERSION
}
```

This returns `"v27.0"`. The value must look like `v26.0`: a `v`, a major, a dot, and a minor. Anything else fails startup when the `facebook` feature is enabled, even when the package routes are off, because the driver is registered either way and the version is interpolated into its URLs. In code, `FacebookDriver::new().with_version("v25.0")` pins a version for a driver you register yourself and returns a `Result`, `with_scopes` replaces the default scopes, and `FacebookDriver::from_config` is what the service provider registers. The pre-0.4.0 name `Facebook` remains as a deprecated alias.

Meta retires old versions on a public clock: v19.0 was removed in May 2026. When the default's sunset is announced, move first by setting `FACEBOOK_GRAPH_VERSION`; the test suite asserts the default constant, so a stale default breaks a test, not a login.

The driver reads `/me` directly, with the fields `id,name,email,picture.type(large)`. `/me` is not an OpenID Connect userinfo endpoint, so it is read directly instead of through `Tokens::user_info`. The avatar comes from `picture.data.url`, and the nickname is always `None`. Facebook emails arrive unverified; see [Email verification](#email-verification).

### Discord

`DiscordDriver` in `src/drivers/discord.rs` logs users in with Discord. You set `DISCORD_CLIENT_ID` and `DISCORD_CLIENT_SECRET`. The default scopes are `identify` and `email`, and the profile comes from `GET /users/@me`.

The name is the global display name, falling back to the username, which is also the nickname. Discord states whether the email is verified, and that state carries into the profile. The avatar is the CDN URL for the user's avatar hash, or Discord's default avatar for the account when the user has none.

### GitLab

`GitLabDriver` in `src/drivers/gitlab.rs` logs users in through OpenID Connect, on gitlab.com or a self-hosted GitLab. You set `GITLAB_CLIENT_ID` and `GITLAB_CLIENT_SECRET`. The default scopes are `openid`, `profile`, and `email`, and the profile comes from the server's `/oauth/userinfo` endpoint.

For a self-hosted server you also set `GITLAB_URL`:

```text
GITLAB_URL=https://git.example.com
```

The URL must be `https`, except for a loopback address in local development, and it must not carry credentials, a query, or a fragment. Access tokens are sent to this host, so an invalid URL fails startup when the `gitlab` feature is enabled, instead of pointing tokens somewhere unexpected. You can also build the driver for one server in code with `GitLabDriver::at("https://git.example.com")`, which applies the same validation and returns a `Result`.

### LinkedIn

`LinkedInDriver` in `src/drivers/linkedin.rs` logs users in through OpenID Connect. You set `LINKEDIN_CLIENT_ID` and `LINKEDIN_CLIENT_SECRET`. The default scopes are `openid`, `profile`, and `email`, and the profile comes from LinkedIn's userinfo endpoint.

Your LinkedIn app needs the "Sign In with LinkedIn using OpenID Connect" product enabled. Without it, LinkedIn refuses the scopes and the login fails at LinkedIn, before the callback.

### Spotify

`SpotifyDriver` in `src/drivers/spotify.rs` logs users in with Spotify. You set `SPOTIFY_CLIENT_ID` and `SPOTIFY_CLIENT_SECRET`. The default scopes are `user-read-private` and `user-read-email`, and the profile comes from `GET /v1/me`.

Spotify does not state whether the email is verified, so it arrives unverified. The name is the display name, and the avatar is the first profile image when Spotify sends one.

### Twitch

`TwitchDriver` in `src/drivers/twitch.rs` logs users in through OpenID Connect. You set `TWITCH_CLIENT_ID` and `TWITCH_CLIENT_SECRET`. The default scopes are `openid` and `user:read:email`, and the profile comes from Twitch's userinfo endpoint, with the login name as the nickname.

Twitch returns the email claim only when the login asked for `user:read:email`. Keep that scope if your application needs the address.

### Bitbucket

`BitbucketDriver` in `src/drivers/bitbucket.rs` logs users in with Bitbucket. You set `BITBUCKET_CLIENT_ID` and `BITBUCKET_CLIENT_SECRET` to the OAuth consumer's key and secret. The default scopes are `account` and `email`, and the profile comes from `GET /2.0/user`.

The profile ID is the account UUID without its braces, which stays the same when a username changes. The email comes from `GET /2.0/user/emails`: the primary address, verified only when Bitbucket says it is confirmed. When there is no primary address, the profile has no email rather than a guessed one, and when the email lookup itself fails the login still succeeds without an address.

### Providers that cannot be drivers

Some popular providers cannot work through the framework contract, and this package does not pretend otherwise. The framework exchanges the code by posting the client ID and secret in the form, expects a standard token response with a top-level `access_token`, and receives the callback as a GET with `code` and `state` in the query.

| Provider | Why it cannot be a driver here |
|---|---|
| Apple | Requesting the `name` or `email` scope makes Apple require a `form_post` callback, and the framework reads the callback from the query string. Apple also does not support PKCE, which the framework sends for every driver, and its client secret is a JWT you sign yourself. |
| X (Twitter) | The token endpoint requires HTTP Basic client authentication for confidential clients. |
| Reddit | The token endpoint requires HTTP Basic client authentication. |
| Slack | The token response nests the user token under `authed_user`, so there is no top-level `access_token`. |
| Steam | Steam sign-in is OpenID 2.0, not OAuth 2.0; there is no code to exchange. |

Each of these needs a framework change first, such as a driver hook for token-request authentication. Until then, an application that needs one runs that provider's flow itself, outside social login.

## Extra Scopes and Parameters

The defaults are enough for a login. When you need more, use `driver()` instead of `redirect()`:

```rust
use laravel::auth::social::Provider;
use laravel::container::Inject;
use laravel::http::Redirect;
use rupirate::socialite::Socialite;

pub async fn github_login(socialite: Inject<Socialite>) -> laravel::Result<Redirect> {
    socialite
        .driver(Provider::GITHUB)
        .scopes(["repo"])
        .with([("allow_signup", "false")])
        .redirect()
}
```

`scopes` adds scopes on top of the provider defaults, and a scope already in the defaults is not repeated. `with` adds extra authorization parameters, such as `prompt` or `login_hint`. The login then runs exactly as before.

You replace a driver's default scopes by registering the driver yourself with its `with_scopes` method, as [Custom Drivers](#custom-drivers) shows. A scope list must not be empty, and a scope is a single token: one containing whitespace panics, because it would smuggle a second scope into the authorization request. For the OpenID Connect drivers (GitLab, LinkedIn, Twitch), keep `openid` in the list or the profile endpoint returns no standard claims.

**Warning:** Asking for more scopes than your provider app is approved for makes the provider refuse the login. LinkedIn in particular gates scopes behind product enablement.

**Warning:** `with` panics when you pass a parameter social login sets itself: `client_id`, `redirect_uri`, `response_type`, `scope`, `state`, `code_challenge`, or `code_challenge_method`.

## Custom Drivers

Implement `laravel::auth::social::Driver` and register it with `app.social().extend`. The framework's social login runs the rest of the flow for every driver. A driver has four methods, and all four are required:

| Method | What it does |
|---|---|
| `authorize_url()` | The URL where the provider asks the user to approve the app. |
| `token_url()` | The URL where the code is exchanged for tokens. |
| `scopes()` | The scopes every login asks for. |
| `user(tokens)` | Reads the profile, from the ID token or the provider API. |

```rust
use laravel::auth::social::{self, Driver, Profile, Tokens};

pub struct Acme;

impl Driver for Acme {
    fn authorize_url(&self) -> String {
        "https://acme.example/oauth/authorize".to_owned()
    }

    fn token_url(&self) -> String {
        "https://acme.example/oauth/token".to_owned()
    }

    fn scopes(&self) -> &[&str] {
        &["openid", "profile", "email"]
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, social::Error> {
        tokens.user_info("https://acme.example/oauth/userinfo").await
    }
}
```

For an OpenID Connect provider, `user` reads the claims with `tokens.id_token()` or the profile with `tokens.user_info(url)`. The framework sends the client ID and secret in the token exchange, and checks the callback state and the PKCE verifier, for every driver.

Register it in your application setup, inside `with_services`, and set its credentials as `{PROVIDER}_CLIENT_ID`, `{PROVIDER}_CLIENT_SECRET`, and `{PROVIDER}_REDIRECT_URI`:

```rust
use laravel::Application;

Application::configure().with_services(|app| {
    app.social().extend("acme", |_config| Acme);
});
```

The service provider registers every enabled driver. You register one yourself when you want different default scopes, a self-hosted GitLab without the environment variable, or only some of the enabled drivers. A later registration under the same name replaces an earlier one, including a built-in provider or one from this package:

```rust
use laravel::Application;
use rupirate::socialite::DiscordDriver;

Application::configure().with_services(|app| {
    app.social().extend("discord", |_config| {
        DiscordDriver::new().with_scopes(&["identify", "email", "guilds"])
    });
});
```

The factory receives the final configuration, which is how `FacebookDriver::from_config` and `GitLabDriver::from_config` read this package's config section. The Discord example needs the `discord` feature enabled.

## Security

The login is bound to the browser that started it twice: the framework state, kept in the session and checked single-use, and a per-login nonce, kept in the session and carried in a cookie. The state alone stops the straightforward login-CSRF attack. The nonce adds a second, browser-bound check, so the protection does not rest entirely on the session store.

### The login nonce

The nonce lives in `src/http.rs`. The redirect stores a 40-character random nonce in the session, under `socialite.{provider}.nonce`, and sets it as the `socialite_nonce_{provider}` cookie. The callback checks it in constant time before the profile is fetched.

A callback whose nonce is missing or does not match is a 403, and the state is left unconsumed, so the same browser can retry. A matching nonce is forgotten from the session, and the cookie is removed on a completed login. The cookie is encrypted at rest by the `web` group's `EncryptCookies`.

The check is skipped when the session holds no nonce. That covers a login started before this check existed, and tests running against the social fake, whose requests do not share a session. In those cases the framework state check is the only gate.

### Throttling

The login routes are throttled at 60 requests a minute per client network (IPv4 address, IPv6 /64), in their own bucket, `socialite-login`. The 61st login in a minute gets a 429. The throttle lives in `src/provider.rs`.

### Audit logging

Logins, denials, invalid-state callbacks, and provider errors are logged through the `log` facade. The log carries the provider, the outcome, and the user id on a completed login. It never carries the code, the state, or a token.

| Event | What is logged |
|---|---|
| Login started | The provider. |
| Login completed | The provider and the user id. |
| Login denied by the user | The provider. |
| Callback rejected, bad nonce or bad state | The provider and the reason. |
| Provider error on the callback | The provider. |

### Provider errors

A provider error becomes a generic 502: "the provider returned an error". The provider `error_description` is never reflected and never logged, because it can echo request parameters; only the fact of the error is logged. A forged callback with no login is a 403, and a callback for the wrong provider is a 403: the state lives under the provider that started the login.

Every driver in this package reads its profile through one shared fetch: the access token travels in the `Authorization` header, never in a URL, redirects are not followed, the body is streamed with a 1 MiB cap, and a failed fetch names the provider and the HTTP status without echoing the response body, which is provider-controlled text.

## Testing

The framework social fake replaces the providers in tests, so no credentials or network are needed. The crate tests live in `tests/package.rs`, the extra-provider registration tests in `tests/providers.rs`, and the attack tests in `tests/redteam.rs`.

```rust
use laravel::auth::social::{self, Provider, User};

pub fn fake_logins() -> social::SocialFake {
    social::fake()
        .with(
            Provider::GITHUB,
            User::fake("1234").name("Taylor").verified_email("taylor@example.com"),
        )
        .denied(Provider::GOOGLE)
}
```

Hold the handle for the length of the test, then drive the routes: `app.get("/auth/github").await.assert_redirect_to("https://social.fake/github/authorize")` and `social.assert_redirected(Provider::GITHUB)`. The fake stays active while you hold the handle. Dropping it restores real logins, so bind it to a name. The fake replaces only registered providers: a name no provider is registered under still gets a 404. Driver profile mapping is tested against recorded profile shapes, including hostile ones, not against live provider accounts.

The crate tests also cover the real flow, with dummy credentials and the framework HTTP fake standing in for the provider token and user-info endpoints. State, PKCE, the token exchange, and the nonce are exercised, not only the social fake. The red-team suite covers forged callbacks, state reuse, wrong-provider callbacks, missing and wrong nonces, provider-error reflection, and the throttle.

**Note:** No live provider round-trip has been tested. The tests run against the framework fakes, dummy credentials, and the HTTP fake.

## Configuration

The config struct lives in `src/config.rs`. Every setting is an env var. Provider credentials live in the framework `social` section, not here.

| Setting | Env var | Default | What it does |
|---|---|---|---|
| `routes` | `SOCIALITE_ROUTES` | `true` | Register the package redirect and callback routes (needs the `routes` feature). Turn off when the app defines its own handlers. |
| `prefix` | `SOCIALITE_PREFIX` | `/auth` | URL prefix of the package routes. Change it only together with the providers' `{PROVIDER}_REDIRECT_URI` values. |
| `facebook_graph_version` | `FACEBOOK_GRAPH_VERSION` | `v27.0` | Graph API version the Facebook driver calls. Must look like `v26.0`; validated at boot when the `facebook` feature is enabled, even with the package routes off. |
| `gitlab_url` | `GITLAB_URL` | `https://gitlab.com` | Self-hosted GitLab address for the `gitlab` driver. Must be `https` (loopback `http` aside) without credentials, a query, or a fragment; validated at boot when the `gitlab` feature is enabled. |
| framework | `{PROVIDER}_CLIENT_ID` | unset | The provider client ID, such as `GOOGLE_CLIENT_ID`. |
| framework | `{PROVIDER}_CLIENT_SECRET` | unset | The provider client secret. |
| framework | `{PROVIDER}_REDIRECT_URI` | `/auth/{provider}/callback` | The callback URL registered with the provider. |

A provider is configured only when both its client ID and secret are set. You can also read the resolved routing state in code:

```rust
use laravel::container::Inject;
use rupirate::socialite::Socialite;

pub async fn routing_state(socialite: Inject<Socialite>) -> (bool, String) {
    (socialite.routes_enabled(), socialite.prefix().to_owned())
}
```

With the defaults this returns `(true, "/auth")`. `routes_enabled()` is true only when the `routes` feature is compiled in and `SOCIALITE_ROUTES` is not turned off. `prefix()` is normalized: one leading slash, no trailing slash, empty for the root prefix.

## API Reference

### Socialite methods

| Method | What it does |
|---|---|
| `Socialite::drivers()` | Provider names this build can log in with: framework built-ins plus enabled drivers. |
| `redirect(provider)` | Send the user to the provider with its default scopes. |
| `driver(provider)` | Start a login with extra scopes or authorization parameters, then `redirect()`. |
| `user(provider)` | The profile on the callback route, token included. Each login's callback works once. |
| `routes_enabled()` | Whether the package registered its routes. |
| `prefix()` | The normalized route prefix. |
| `Socialite::new(config)` | Build the service from a config section yourself. |

The crate re-exports the framework types for convenience: `Driver`, `Provider`, `Token`, `SocialUser`, and `SocialError`. `ProfileResponse` is the token-free JSON shape, compiled only with the `routes` feature.

### Driver types

| Type | Feature | Notes |
|---|---|---|
| `FacebookDriver` | `facebook` (default) | Graph API version from `FACEBOOK_GRAPH_VERSION`, `v27.0` by default. `with_version` pins one and returns a `Result`. |
| `DiscordDriver` | `discord` | Profile from `GET /users/@me`. |
| `GitLabDriver` | `gitlab` | OpenID Connect. `GITLAB_URL` or `GitLabDriver::at(url)` for self-hosted. |
| `LinkedInDriver` | `linkedin` | OpenID Connect. Needs the LinkedIn sign-in product enabled. |
| `SpotifyDriver` | `spotify` | Emails arrive unverified. |
| `TwitchDriver` | `twitch` | OpenID Connect. Keep `user:read:email` for the address. |
| `BitbucketDriver` | `bitbucket` | Profile ID is the account UUID without braces. |

Every driver carries a `NAME` constant, `new()`, `Default`, and `with_scopes(&[...])` to replace its default scopes.

## Migrating from rupirate-socialite-providers

The six extra drivers moved into this crate in 0.4.0, and `rupirate-socialite-providers` is deprecated in favour of it. The change is mechanical:

```toml
# before
rupirate-socialite-providers = { version = "0.1", features = ["discord"] }
# after (driver-only, no package routes)
rupirate-socialite = { version = "0.5.0", default-features = false, features = ["discord"] }
# or keep the defaults and gain the routes covering discord too:
rupirate-socialite = { version = "0.5.0", features = ["discord"] }
```

`DiscordDriver`, `GitLabDriver`, `LinkedInDriver`, `SpotifyDriver`, `TwitchDriver`, and `BitbucketDriver` keep their names, now at `rupirate_socialite::DiscordDriver` and so on. `SocialiteProvidersServiceProvider` becomes `SocialiteServiceProvider`, `SocialiteProvidersConfig` becomes `SocialiteConfig` (its `gitlab_url` field and `gitlab_base_url()` method move with it), and `Providers::names()` becomes `Socialite::drivers()`, which also lists the framework built-ins and Facebook. `Providers::register` is gone: the one service provider registers every enabled driver, and manual registration stays possible per driver with `app.social().extend(name, ...)`. `GITLAB_URL` and the `{PROVIDER}_CLIENT_ID` variables are unchanged. If you had both crates, delete one dependency and one provider registration, and the package routes cover the extra drivers for free.

## Troubleshooting

**Every login answers 404.** The provider is unknown to this build, or its client ID or secret is not set. Check the driver feature is enabled and both `{PROVIDER}_CLIENT_ID` and `{PROVIDER}_CLIENT_SECRET` are set. The log names the variables to set; the 404 itself deliberately says nothing.

**Boot refuses to start.** Either no routes or driver feature is enabled, or a validated value is bad: `FACEBOOK_GRAPH_VERSION` must look like `v26.0`, `GITLAB_URL` must be a clean `https` URL, and `SOCIALITE_PREFIX` must be a usable path prefix. The error names the problem.

**The callback answers 403.** Taylor cancelled, the state does not match the session, the login already finished, or the nonce cookie is missing or wrong. A second login with the same provider overwrites the first, so a callback for the overwritten login fails. Start a new login from the redirect.

**The profile email is empty.** The provider did not verify the address. Facebook and Spotify never attest, so their emails always arrive unverified and `verified_email()` returns `None`. Link by provider id, or ask the user to confirm the address another way.

**LinkedIn refuses the login.** Your LinkedIn app needs the "Sign In with LinkedIn using OpenID Connect" product enabled, and scopes beyond the defaults need product approval.

## Limitations

- No Apple Sign In. Its client secret is a signed ES256 JWT, not a static secret, and its callback is a form POST, so it needs a POST route and possibly framework changes. X, Reddit, Slack, and Steam likewise cannot be drivers through the current framework contract, for the reasons in [Providers that cannot be drivers](#providers-that-cannot-be-drivers).
- There is no token refresh or provider API client. The profile carries the access and refresh tokens the provider issued; calling the provider's API afterwards, and refreshing, is your application's job.
- Facebook and Spotify emails arrive unverified, because neither provider states verification in the profile.
- ID token `exp`, `iat`, and `nonce` are unchecked. The framework checks the ID token audience (`aud`) and, for Google and Microsoft, the issuer (`iss`), but it does not check the token expiry, its issued-at time, or the login nonce. That gap lives in the framework, not in this crate, and closing it needs a framework change.
- No stateless login. The flow needs a session: the state and the PKCE verifier live there, and the framework login errors without one. Mobile and API clients cannot log in through these routes without a session. A stateless mode needs a framework change, not a crate fix.
- One pending login per provider per session. Starting a second login with the same provider overwrites the first.
- No live provider round-trip has been tested. The tests run against the framework fakes, dummy credentials, and the HTTP fake.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-socialite/LICENSE).
