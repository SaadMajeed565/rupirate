# rupirate-passport

- [Introduction](#introduction)
- [Installation](#installation)
  - [Add the dependency](#add-the-dependency)
  - [Register the provider](#register-the-provider)
  - [Run the migrations](#run-the-migrations)
  - [Set a signing key](#set-a-signing-key)
  - [Set the issuer](#set-the-issuer)
- [Getting Started](#getting-started)
  - [Create your first client](#create-your-first-client)
  - [Protect a route](#protect-a-route)
  - [Issue a token directly](#issue-a-token-directly)
- [Authorization Code Flow](#authorization-code-flow)
  - [Make a PKCE pair](#make-a-pkce-pair)
  - [Send the user to authorize](#send-the-user-to-authorize)
  - [The consent screen](#the-consent-screen)
  - [Handle the callback](#handle-the-callback)
  - [Check the ID token](#check-the-id-token)
- [Refresh Tokens](#refresh-tokens)
- [Personal Access Tokens](#personal-access-tokens)
- [Client Credentials](#client-credentials)
- [Device Flow](#device-flow)
- [Pushed Authorization Requests and DPoP](#pushed-authorization-requests-and-dpop)
  - [Push the request](#push-the-request)
  - [Bind the token with DPoP](#bind-the-token-with-dpop)
- [Token Exchange](#token-exchange)
- [CIBA](#ciba)
- [OpenID Connect](#openid-connect)
  - [ID tokens](#id-tokens)
  - [UserInfo](#userinfo)
  - [Discovery and JWKS](#discovery-and-jwks)
  - [Pairwise subjects](#pairwise-subjects)
  - [Step-up auth](#step-up-auth)
- [Protecting Your API](#protecting-your-api)
  - [The middleware](#the-middleware)
  - [Read the token in a handler](#read-the-token-in-a-handler)
  - [Check scopes](#check-scopes)
  - [Introspection](#introspection)
  - [Revoke a token](#revoke-a-token)
- [Scopes](#scopes)
- [Managing Clients](#managing-clients)
  - [Create from code](#create-from-code)
  - [List and update](#list-and-update)
  - [Rotate a secret](#rotate-a-secret)
- [Dynamic Registration](#dynamic-registration)
- [Token Management for Users](#token-management-for-users)
- [Logout](#logout)
- [Admin API and Audit Trail](#admin-api-and-audit-trail)
  - [The admin API](#the-admin-api)
  - [The audit trail](#the-audit-trail)
- [JWT Access Tokens and Client Auth](#jwt-access-tokens-and-client-auth)
  - [JWT access tokens](#jwt-access-tokens)
  - [JWT client auth](#jwt-client-auth)
- [Key Rotation](#key-rotation)
- [Hooks](#hooks)
- [Testing](#testing)
- [Security](#security)
- [Production Checklist](#production-checklist)
- [Troubleshooting](#troubleshooting)
- [API Reference](#api-reference)
  - [Concept classes](#concept-classes)
  - [Routes](#routes)
  - [Token endpoint grants](#token-endpoint-grants)
  - [Errors](#errors)
  - [Commands](#commands)
  - [Migrations](#migrations)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Passport is an OAuth2 authorization server for Laravel Rust. It runs inside your app, hands out tokens to other apps, and checks those tokens when they come back.

The running example in this guide uses two servers. Server 1 is a notes app at `https://auth.example.com`. It installs Passport. Server 2 is another app at `https://app.example`. It asks Server 1 for access to a user's notes. The client is client `1`. The user is user `42`, Ada Lovelace. These values appear in every example below.

Four roles take part in the flow:

- **The user** owns the data. They sign in on Server 1 and say yes or no.
- **The client** is Server 2, the app asking for access. It has an id, and sometimes a secret.
- **The authorization server** is Passport, installed on Server 1. It checks the user, hands out tokens, and checks them again on every request.
- **The resource server** is Server 1's API. It trusts the tokens Passport issued.

The flow goes like this. Server 2 sends the user to Server 1. The user signs in and agrees. Server 1 sends the user back to Server 2 with a short code. Server 2 swaps that code for an access token at Server 1. Server 2 shows the access token to Server 1's API. Every section in this guide is one version of that flow.

```mermaid
sequenceDiagram
    participant Ada
    participant Client as Server 2 (client 1)
    participant Passport as Server 1 (Passport)
    participant API as Server 1 API
    Client->>Ada: redirect to /oauth/authorize with PKCE challenge
    Ada->>Passport: sign in and approve scopes
    Passport-->>Client: redirect back with authorization code
    Client->>Passport: POST /oauth/token (code, verifier, client secret)
    Passport-->>Client: access token, refresh token, ID token
    Client->>API: GET /api/notes, Authorization: Bearer <redacted>
    API-->>Client: Ada's notes
```

Passport never sees a user's password. Users sign in through Server 1's own login page, and Passport only ever sees the session that login made. There is no password grant and no implicit grant, by design.

The service lives in `src/passport.rs`, and the concept classes live in `src/api.rs`. `Passport` is the server: configuration, hooks, and scope and metadata questions. Everything that acts on one concept lives on that concept's class, reached from `Passport`: `passport.clients()` for client management and client authentication, `passport.tokens()` for issuing, validating, and revoking tokens, `passport.grants()` for the OAuth grants, `passport.users()` for a user's tokens, authorized clients, and consent, `passport.admin()` for statistics and purging, `passport.audit()` for the audit trail, `passport.keys()` for signing keys, and `passport.registration()` for dynamic client registration. Each class is a borrowed view of the same service, so you resolve `Passport` once and call the concept you mean. The old flat methods on `Passport` (`create_client`, `revoke_token`, `admin_stats`, and friends) still work, but they are deprecated aliases for the concept classes and will be removed in a future release. The provider lives in `src/provider.rs`. The config struct lives in `src/config.rs`.

## Installation

### Add the dependency

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["passport"] }
```

```bash
cargo add rupirate --features passport
```

Examples use the facade paths (`rupirate::passport::`). If you installed the crate directly, use `rupirate_passport::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-passport = "0.5.0"
```

### Register the provider

The provider lives in `src/provider.rs`. Register it in your app:

```rust
use laravel::Application;
use rupirate::passport::PassportServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PassportServiceProvider);
});
```

The provider registers the config section, the `Passport` service, the `/oauth` routes (unless `routes` is `false`), the migrations, and the `passport:*` commands. It has no `boot()` hook. From here on, your app has a `Passport` service you can resolve, and the `/oauth` routes answer requests.

### Run the migrations

```console
$ laravel migrate
```

This creates 14 tables in your app's database. The 19 migration files live in the crate under `database/migrations/` and are registered by the provider, so `laravel migrate` picks them up on its own. You do not copy them anywhere. The tables are listed in [Migrations](#migrations).

Only the SHA-256 of a token is stored, never the token itself. A stolen database dump does not hand out live tokens.

### Set a signing key

Passport signs ID tokens and JWTs with RS256. The key code lives in `src/jwt.rs`. If you do not set a key, Passport makes an ephemeral RSA-2048 keypair the first time it needs one, and that key changes every time the server restarts, which kills every outstanding ID token. Set one for anything beyond local development.

Make one with `openssl genpkey`, which writes PKCS#8. PKCS#1 also works: `openssl genrsa` writes that.

```console
$ openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out private-key.pem
```

Then set the env var to the file's contents, with real newlines. A literal `\n` in the value does not work, because Passport reads the string as it is:

```console
$ export PASSPORT_JWT_PRIVATE_KEY_PEM="$(cat private-key.pem)"
```

If you keep it in a `.env` file, put real newlines inside the quotes, not `\n` escapes. With a key set, your tokens survive restarts, and other servers can check them against the public key at `/.well-known/jwks.json`.

### Set the issuer

Set the issuer to your app's base URL. ID tokens carry it, and other servers check it:

```console
PASSPORT_ISSUER=https://auth.example.com
```

The default is `http://localhost:8000`. That works on your machine, but a token stamped with `http://localhost:8000` gets turned away anywhere else.

## Getting Started
The examples below use the rupirate facade, the recommended way to use this package.

### Create your first client

The commands live in `src/commands.rs`. Make a client for Server 2:

```console
$ laravel passport:client --name "My App" --redirect https://app.example/callback --show-secret
Client ID: 1
Client secret: YOUR_CLIENT_SECRET
```

The secret prints once. Only its hash lands in `oauth_clients`. Keep it on your server. It must never reach the browser. If you lose it, rotate it (see [Rotate a secret](#rotate-a-secret)). You cannot get it back.

Without `--show-secret`, the secret is not printed, because command output is captured by CI logs and terminal scrollback. A secret printed by default ends up in a log.

### Protect a route

The middleware lives in `src/middleware.rs`. Put `authenticate_with_passport` on the routes that need a token:

```rust
use laravel::http::Request;
use rupirate::passport::{authenticate_with_passport, AccessToken};

route
    .get("/api/notes", list_notes)
    .middleware(authenticate_with_passport);

pub async fn list_notes(request: Request) -> laravel::Result<String> {
    let token = request.extension::<AccessToken>().unwrap();
    match token.user_id {
        Some(id) => Ok(format!("notes for user {id}")),
        None => Ok(format!("notes for client {}", token.client_id)),
    }
}
```

The middleware reads the `Authorization: Bearer ...` header and puts the checked `AccessToken` in the request extensions. A client-credentials token has no user, so `user_id` is `None`. Never read it as user `0`. There is no user `0`, and treating a service token as a user is a privilege bug.

### Issue a token directly

For a script or a test, issue a personal access token from code. The method lives in `src/passport.rs`:

```rust
use laravel::container::Inject;
use rupirate::passport::Passport;

pub async fn issue(passport: Inject<Passport>) -> laravel::Result<String> {
    let pair = passport
        .tokens()
        .personal_access(42, 1, "api", &[])
        .await
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    Ok(pair.access_token)
}
```

This mints a token for user `42` from client `1`, with the name `api` and no scopes. The token lasts one year by default. See [Personal Access Tokens](#personal-access-tokens) for the command-line version.

## Authorization Code Flow

The authorize and token handlers live in `src/http.rs`. The consent page is the view in `resources/views/authorize.html`. This is the flow for Server 2, a web app: a user signs in with their account on Server 1, and Server 2 gets an access token to call the API and an ID token to know who signed in.

### Make a PKCE pair

Server 2 makes a random `code_verifier` for each login. The client code in this section uses `base64 = "0.22"`, `rand = "0.8"`, and `sha2 = "0.10"` in Server 2's `Cargo.toml`. It and sends only its hash, the `code_challenge`, with the authorize request. The server checks they match when the code is swapped, so a stolen code is useless without the verifier.

```rust
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::RngCore;
use sha2::{Digest, Sha256};

fn generate_pkce() -> (String, String) {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}
```

Keep the verifier in the user's session. You need it again when the code comes back. PKCE is required for public clients and optional for confidential ones, but use it anyway. It costs nothing and stops code interception.

### Send the user to authorize

When the user clicks sign in, make a fresh `state`, `nonce`, and PKCE pair, save all three in the session, and send the user to the authorize URL:

```rust
use laravel::http::{IntoResponse, Redirect, Request, Response};

// STUB: replace with your app's session store.
fn session_set(_request: &Request, _key: &str, _value: &str) {}

fn random_string() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub async fn login(request: Request) -> laravel::Result<Response> {
    let (verifier, challenge) = generate_pkce();
    let state = random_string();
    let nonce = random_string();

    session_set(&request, "oauth_state", &state);
    session_set(&request, "oauth_nonce", &nonce);
    session_set(&request, "oauth_code_verifier", &verifier);

    let url = format!(
        "https://auth.example.com/oauth/authorize\
         ?response_type=code\
         &client_id=1\
         &redirect_uri=https://app.example/callback\
         &scope=openid%20profile%20read\
         &state={state}\
         &nonce={nonce}\
         &code_challenge={challenge}\
         &code_challenge_method=S256"
    );
    Ok(Redirect::to(&url).into_response())
}
```

`state` stops CSRF. Your app checks it matches on the way back. `nonce` goes into the ID token so your app can check it was not replayed. The `openid` scope is what gets you an ID token. The redirect back carries an `iss` parameter with the issuer, on success and on error (RFC 9207). Your app can check it matches your issuer.

You can also pass these parameters:

| Parameter | Effect |
|---|---|
| `prompt=login` | The user signs in again, even with a session |
| `prompt=consent` | The consent screen shows, even if they already agreed |
| `prompt=none` | No page ever shows. If the user is not signed in and agreed, the server sends them back with `error=login_required` instead |
| `prompt=select_account` | The user is sent to the login URL to pick an account |
| `max_age=300` | The user's sign-in must be less than 300 seconds old, or the server returns `login_required` |
| `acr_values=urn:mace:incommon:iap:gold` | The authentication context you want. See [Step-up auth](#step-up-auth) |

You can also pass a signed request object (`request=<JWT>`, JAR, RFC 9101) or a pushed `request_uri` (see [Pushed Authorization Requests and DPoP](#pushed-authorization-requests-and-dpop)) instead of plain parameters.

### The consent screen

After signing in, the user sees the authorize page. Each requested scope shows as a checkbox, checked by default, with its description next to it when one is configured. The user can uncheck scopes, and the code carries only the ones they approved.

A row appears in `oauth_consents` recording what they agreed to, so the next time the same client asks for the same scopes, the screen is skipped. `prompt=consent` forces it to show again. If the user says no, the server sends them back with `?error=access_denied&state=...`. Show them a message. Do not retry quietly.

The page is a view Passport renders (`passport::authorize`). There is no hook or setting to customize it. The only way to show your own screen is to turn Passport's routes off (`PASSPORT_ROUTES=false`) and write your own authorize handlers.

For an app you control and trust, you can skip the consent screen entirely. Set the client's `skip_consent` flag, with `ClientOptions.skip_consent` at creation or `clients().set_skip_consent` later, and the authorize flow goes straight to the code without showing the screen.

**Warning:** Only set `skip_consent` for your own first-party apps. A third-party client with this flag is a security hole.

### Handle the callback

When the user agrees, the server sends them to:

```text
https://app.example/callback?code=AUTH_CODE&state=STATE_YOU_GENERATED
```

`AUTH_CODE` is the authorization code. It lives 10 minutes and works once. A row for it sits in `oauth_auth_codes` until it is swapped or runs out.

Your callback handler checks the `state`, then swaps the code for tokens. The swap runs on your server, never in the browser, because it sends the client secret:

```rust
use laravel::http::{IntoResponse, Query, Redirect, Request, Response};
use serde::Deserialize;

#[derive(Deserialize)]
struct CallbackQuery {
    code: String,
    state: String,
}

// STUB: replace with your app's session store.
fn session_get(_request: &Request, _key: &str) -> String {
    String::new()
}

// STUB: replace with your app's session store.
fn session_set(_request: &Request, _key: &str, _value: &str) {}

pub async fn callback(
    Query(query): Query<CallbackQuery>,
    request: Request,
) -> laravel::Result<Response> {
    let expected_state = session_get(&request, "oauth_state");
    let code_verifier = session_get(&request, "oauth_code_verifier");

    if query.state != expected_state {
        laravel::abort!(400, "state mismatch");
    }

    let response = reqwest::Client::new()
        .post("https://auth.example.com/oauth/token")
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", query.code.as_str()),
            ("redirect_uri", "https://app.example/callback"),
            ("client_id", "1"),
            ("client_secret", "YOUR_CLIENT_SECRET"),
            ("code_verifier", code_verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|e| laravel::Error::msg(e.to_string()))?;

    let pair: serde_json::Value = response
        .json()
        .await
        .map_err(|e| laravel::Error::msg(e.to_string()))?;

    // STUB: store the tokens in the user's session.
    if let Some(access) = pair["access_token"].as_str() {
        session_set(&request, "access_token", access);
    }
    if let Some(refresh) = pair["refresh_token"].as_str() {
        session_set(&request, "refresh_token", refresh);
    }
    Ok(Redirect::to("/dashboard").into_response())
}
```

You need `reqwest` and `serde` in your app's `Cargo.toml` for this handler. The same swap from the command line looks like this:

```console
$ curl -X POST https://auth.example.com/oauth/token \
  -u 1:YOUR_CLIENT_SECRET \
  -d grant_type=authorization_code \
  -d code=AUTH_CODE \
  -d redirect_uri=https://app.example/callback \
  -d code_verifier=YOUR_VERIFIER
```

The `-u` flag sends the client id and secret as HTTP Basic auth. You can also send them as form fields instead. On the server, the code's row is marked revoked in `oauth_auth_codes`, and two rows appear, one in `oauth_access_tokens`, one in `oauth_refresh_tokens`. An event lands in `oauth_audit_log` saying a token was issued.

The swap gives you a token pair:

```json
{
  "access_token": "opaque-random-string",
  "token_type": "Bearer",
  "expires_in": 3600,
  "refresh_token": "opaque-random-string",
  "scope": "openid profile read",
  "id_token": "eyJhbGciOiJSUzI1NiIsImtpZCI6IjEyMzQifQ.eyJpc3MiOi..."
}
```

Keep both tokens in the user's session. The access token lasts 60 minutes. The refresh token lasts 14 days and gets you a new pair without another sign-in. See [Refresh Tokens](#refresh-tokens).

If the swap fails with `invalid_grant`, check that the `redirect_uri` matches the registered one exactly, and that the `code_verifier` is the one that made the `code_challenge`. See [Troubleshooting](#troubleshooting).

**Warning:** Do not retry a code exchange blindly. A replayed code revokes the tokens it issued, so a legitimate client that retries an exchange it did not get a response to will revoke its own tokens.

### Check the ID token

Decode the `id_token` and check its signature against `https://auth.example.com/.well-known/jwks.json`, its `iss` is `https://auth.example.com`, its `aud` is your client id (`"1"`), its `exp` is in the future, and its `nonce` matches the one you saved in the session. Then `sub` is the user id. A decoded ID token looks like this:

```json
{
  "iss": "https://auth.example.com",
  "sub": "42",
  "aud": "1",
  "exp": 1764800000,
  "iat": 1764796400,
  "auth_time": 1764796300,
  "nonce": "NONCE_YOU_GENERATED"
}
```

For more profile data, call UserInfo:

```console
$ curl https://auth.example.com/oauth/userinfo \
  -H "Authorization: Bearer opaque-random-string"
```

```json
{ "sub": "42", "name": "Ada Lovelace", "email": "ada@example.com" }
```

The `name` and `email` come from your app's UserInfo hook. See [Hooks](#hooks). Without a hook, UserInfo returns only `sub`.

## Refresh Tokens

The refresh logic lives in `src/passport.rs` (`passport.grants().refresh()`). An access token lasts 60 minutes. A refresh token lasts 14 days and gets you a new pair without making the user sign in again.

```console
$ curl -X POST https://auth.example.com/oauth/token \
  -u 1:YOUR_CLIENT_SECRET \
  -d grant_type=refresh_token \
  -d refresh_token=REFRESH_TOKEN
```

```json
{
  "access_token": "new-opaque-random-string",
  "token_type": "Bearer",
  "expires_in": 3600,
  "refresh_token": "new-opaque-random-string",
  "scope": "openid profile read"
}
```

Every refresh rotates the token. The old refresh token's row in `oauth_refresh_tokens` is marked revoked, a new pair of rows appears, and the new refresh token's row records the old one as the token it replaced. The old token stops working.

If a refresh token shows up twice, the server assumes it was stolen and revokes the whole token family: every access and refresh token from that original login gets marked revoked, and the user has to sign in again. An event lands in `oauth_audit_log` saying the family was revoked on reuse.

There is a 10-second grace window (`PASSPORT_REFRESH_REUSE_GRACE_SECONDS`) for the race where two requests use the same token at once, a retry or a client that fired twice. Inside the window, presenting the old token returns the already-issued pair instead of revoking the family. Outside it, reuse is treated as theft. Set the grace to `0` for strict mode: any reuse of a rotated token revokes the family at once. Set `PASSPORT_REFRESH_REUSE_REVOKES_FAMILY=false` and reuse is only an `invalid_grant`; the family is not revoked, so the attacker's rotated pair stays live until it expires.

To kill every token for a user, all clients, all sessions:

```rust
passport.users().revoke_all_tokens(42).await?;
```

To kill one family, one login:

```rust
passport.tokens().revoke_family("family-id").await?;
```

## Personal Access Tokens

The method lives in `src/passport.rs` (`passport.tokens().personal_access()`). A personal access token is a long-lived token, one year by default, tied to a user, with no refresh token. Use it when a user needs a token for themselves without the whole redirect dance, for a script, a CLI, or a tool they run.

```rust
let pair = passport
    .tokens()
    .personal_access(42, 1, "My script", &["read".into()])
    .await
    .map_err(|e| laravel::Error::msg(e.to_string()))?;
```

Or from the command line:

```console
$ laravel passport:token --user 42 --client 1 --name "My script" --scope read --show-token
Token: PERSONAL_TOKEN
```

Pass `--show-token` to print the token. Without it, the token prints as hidden and you cannot get it back. The token prints once, and a row appears in `oauth_access_tokens` with `user_id` set to `42` and a one-year expiry. Put the token where the script can read it.

Use it like any other token:

```console
$ curl https://app.example/api/notes \
  -H "Authorization: Bearer PERSONAL_TOKEN"
```

Your API sees it like any other token, with `user_id` set to `42`. A personal access token is a credential. If it leaks, revoke it. A user can take back their own tokens with just a session, see [Token Management for Users](#token-management-for-users).

## Client Credentials

The method lives in `src/passport.rs` (`passport.grants().client_credentials()`). This is the client credentials grant. Use it when a background worker or another service calls your API and there is no user involved. The client proves itself with its own secret and gets a token for itself.

A client for this flow needs no redirect URIs:

```console
$ laravel passport:client --name "Worker" --show-secret
Client ID: 2
Client secret: WORKER_SECRET
```

Or make it from code with an empty redirect list:

```rust
let (client, secret) = passport
    .clients()
    .create("Worker", None, &[], false)
    .await?;
```

Get a token:

```console
$ curl -X POST https://auth.example.com/oauth/token \
  -u 2:WORKER_SECRET \
  -d grant_type=client_credentials \
  -d scope=read
```

```json
{
  "access_token": "opaque-random-string",
  "token_type": "Bearer",
  "expires_in": 3600,
  "scope": "read"
}
```

A row appears in `oauth_access_tokens` with `user_id` set to nothing. There is no refresh token and no ID token, because there is no user. When the token runs out, ask for a new one the same way. Your API has to deal with a token that has no user: check `token.user_id` and treat `None` as "this is a service, not a person", not as user `0`.

You can limit which scopes a client may ask for with its `allowed_scopes` (see [Managing Clients](#managing-clients)). A request for a scope outside that list gets turned away.

## Device Flow

The device logic lives in `src/passport.rs` (`passport.grants().request_device_code()`, `approve_device_code()`, `poll_device_code()`). The verification page is the view in `resources/views/device.html`, and the done page is `resources/views/device_done.html`. Use this flow for a CLI, a smart TV, or an IoT device, anything with no browser or no keyboard. The device shows a code, and the user signs in on their phone or computer to approve it.

Ask for a device code:

```console
$ curl -X POST https://auth.example.com/oauth/device/code \
  -d client_id=1 \
  -d scope=read
```

```json
{
  "device_code": "DEVICE_CODE",
  "user_code": "WDJB-MJHT",
  "verification_uri": "https://auth.example.com/oauth/device",
  "verification_uri_complete": "https://auth.example.com/oauth/device?user_code=WDJB-MJHT",
  "expires_in": 600,
  "interval": 5
}
```

A row appears in `oauth_device_codes` with the device code (hashed) and the user code. Show the user the `user_code` and the verification URI, or a QR code for the complete URI. The code lives 10 minutes. The user code is 8 characters from an alphabet with no `0`/`O` or `1`/`I`/`l`, shown as `XXXX-XXXX`, so a code read off a screen is not mis-typed.

While the user approves, poll the token endpoint every `interval` seconds (5 seconds):

```console
$ curl -X POST https://auth.example.com/oauth/token \
  -d grant_type=urn:ietf:params:oauth:grant-type:device_code \
  -d device_code=DEVICE_CODE \
  -d client_id=1
```

Until the user approves, you get `authorization_pending`. If you poll too fast, you get `slow_down`, and you must wait longer before the next poll. When the user approves, the device code's row is deleted from `oauth_device_codes`, token rows appear in `oauth_access_tokens` and `oauth_refresh_tokens`, and you get a token pair, just like the authorization code flow. If they say no, you get `access_denied`. If the code runs out, `expired_token`.

The user opens the verification URI, signs in, and types in the `user_code`. The code is normalized first (uppercased, dashes and spaces ignored), so `wdjb-mjht` and `WDJBMJHT` are the same code. They see the same consent screen as the web flow, then the device gets its tokens. A decision is final: a code that is already approved or denied keeps its first decision.

## Pushed Authorization Requests and DPoP

PAR and DPoP live in `src/passport.rs` (`passport.grants().push_authorization_request()`, `resolve_par_request()`) and `src/dpop.rs` (`passport.tokens().validate_dpop_proof()`). Use them for a high-security third-party app. PAR (Pushed Authorization Requests, RFC 9126) sends the authorize parameters to the server first, over an authenticated back-channel, so they never show up in the browser URL. DPoP (RFC 9449) binds the access token to a key the client holds, so a stolen token cannot be used from another device.

### Push the request

```console
$ curl -X POST https://auth.example.com/oauth/par \
  -u 1:YOUR_CLIENT_SECRET \
  -d response_type=code \
  -d client_id=1 \
  -d redirect_uri=https://app.example/callback \
  -d scope=openid%20read \
  -d state=STATE_YOU_GENERATED \
  -d code_challenge=CHALLENGE_FROM_ABOVE \
  -d code_challenge_method=S256
```

```json
{
  "request_uri": "urn:ietf:params:oauth:request_uri:abc123",
  "expires_in": 60
}
```

A row appears in `oauth_par_requests` with the parameters you pushed. The `request_uri` works once and lives 60 seconds (`PASSPORT_PAR_REQUEST_SECONDS`). Redirect the user to:

```text
https://auth.example.com/oauth/authorize?request_uri=urn:ietf:params:oauth:request_uri:abc123&client_id=1
```

When the user lands on authorize, the server reads the parameters back out of `oauth_par_requests`, deletes the row, and the rest of the flow is the same as the web app. Only `code` is supported as the `response_type`. You can also pass a signed request object (`request=<JWT>`) instead of plain parameters.

### Bind the token with DPoP

The client makes a keypair and proves it holds the private key with a `DPoP` header on every token request. The server ties the access token to the public key's thumbprint (`jkt`). That thumbprint is stored on the token's row in `oauth_access_tokens`, and the proof's id lands in `oauth_dpop_jtis` so it cannot be replayed. A token shown without the matching proof gets turned away.

The response has `"token_type": "DPoP"` instead of `"Bearer"`, and introspection carries the `cnf` claim with the bound `jkt`. A proof is a JWT with a header and claims the server checks:

- Header: `typ` must be exactly `"dpop+jwt"`, `alg` must be `RS256` or `ES256` (and match the key type, EC must be P-256), and `jwk` must carry the public key, with no private-key members in it.
- Claims: `htm` is the HTTP method, `htu` is the request URL without query string or fragment, `iat` is when the proof was made, and `jti` is a random id used once. All four are required. `htm` and `htu` must match the request exactly. `iat` must be within 300 seconds in the past and 60 seconds in the future. A `jti` used twice gets turned away.
- `ath` is the hash of the access token, and it is only for resource requests. The server checks it when you show a token to an API, not at the token endpoint. If the server sent a `DPoP-Nonce`, you may include it as the `nonce` claim, but a proof without one is still accepted.
- A bad proof fails with `invalid_dpop_proof`: a 400 at the token endpoint, with a fresh `DPoP-Nonce` header, or a 401 with a `WWW-Authenticate: DPoP` header on a resource request.

Build a proof in Rust with `jsonwebtoken`, `base64`, `sha2`, and `rand`:

```toml
jsonwebtoken = "9"
serde = { version = "1", features = ["derive"] }
base64 = "0.22"
sha2 = "0.10"
rand = "0.8"
```

```rust
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use jsonwebtoken::{
    jwk::{AlgorithmParameters, CommonParameters, Jwk, RSAKeyParameters, RSAKeyType},
    Algorithm, EncodingKey, Header,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize)]
struct DpopClaims {
    jti: String,
    htm: String,
    htu: String,
    iat: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ath: Option<String>,
}

fn random_string() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn dpop_proof(
    private_pem: &str,
    n: &str,
    e: &str,
    htm: &str,
    htu: &str,
    access_token: Option<&str>,
) -> String {
    let header = Header {
        typ: Some("dpop+jwt".to_string()),
        alg: Algorithm::RS256,
        jwk: Some(Jwk {
            common: CommonParameters::default(),
            algorithm: AlgorithmParameters::RSA(RSAKeyParameters {
                key_type: RSAKeyType::RSA,
                n: n.to_string(),
                e: e.to_string(),
            }),
        }),
        ..Default::default()
    };

    // `ath` is only for resource requests. At the token endpoint, pass None.
    let ath = access_token
        .map(|token| URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes())));

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock before epoch")
        .as_secs() as i64;

    let claims = DpopClaims {
        jti: random_string(),
        htm: htm.to_string(),
        htu: htu.to_string(),
        iat: now,
        ath,
    };

    let key = EncodingKey::from_rsa_pem(private_pem.as_bytes()).expect("bad private key");
    jsonwebtoken::encode(&header, &claims, &key).expect("proof signing failed")
}
```

`n` and `e` are the base64url modulus and exponent of your public key, from your keypair or your own JWKS. Use it like this:

```rust
// At the token endpoint, no `ath`.
let proof = dpop_proof(PRIVATE_PEM, N, E, "POST", "https://auth.example.com/oauth/token", None);

// At the API, `ath` is the hash of the access token.
let proof = dpop_proof(PRIVATE_PEM, N, E, "GET", "https://app.example/api/notes", Some("opaque-random-string"));
```

To call an API with a DPoP-bound token, use the `DPoP` scheme and a fresh proof:

```console
$ curl https://app.example/api/notes \
  -H "Authorization: DPoP opaque-random-string" \
  -H "DPoP: eyJhbGciOiJFUzI1NiIsInR5cCI6ImRwb3Arand0In0...."
```

Protect the route with `require_passport_dpop` **instead of** the bearer middleware, not after it:

```rust
route
    .get("/api/notes", list_notes)
    .middleware(require_passport_dpop);
```

A DPoP-bound token sent as a plain `Bearer` token gets a 401. You can bind an authorization code to a key by passing `dpop_jkt`, the JWK thumbprint, at authorize time. The code can then only be swapped with a proof from that key.

## Token Exchange

The method lives in `src/passport.rs` (`passport.grants().exchange_token()`). Use token exchange (RFC 8693) when one service has a token and needs a token for another service, acting for the same user. Say your API calls a downstream service and hands it a token scoped to that service.

```console
$ curl -X POST https://auth.example.com/oauth/token \
  -u 2:WORKER_SECRET \
  -d grant_type=urn:ietf:params:oauth:grant-type:token-exchange \
  -d subject_token=USER_ACCESS_TOKEN \
  -d subject_token_type=urn:ietf:params:oauth:token-type:access_token \
  -d scope=read \
  -d resource=https://downstream.example
```

```json
{
  "access_token": "opaque-random-string",
  "token_type": "Bearer",
  "expires_in": 3600,
  "scope": "read",
  "resource": "https://downstream.example"
}
```

A new row appears in `oauth_access_tokens`. It carries only a subset of the original scopes, and only for the `resource` you asked for. The exchange has rules, and the server checks all of them:

- The requested scope must be a subset of the subject token's scopes. Ask for a scope the subject does not have and you get `invalid_scope`. Ask for no scope and the new token inherits the subject's scopes.
- The subject token must be live and unrevoked, and it must belong to the calling client. Its user, if it has one, must still be valid.
- A DPoP-bound subject token needs a DPoP proof from the same key. The new token is bound to the proof's key, or it inherits the subject's binding when no proof is given.
- `subject_token_type`, `actor_token_type`, and `requested_token_type` must all be the access-token URN (`urn:ietf:params:oauth:token-type:access_token`). Anything else gets `unsupported_token_type`.
- The `resource` has to be in the server's allowed list (`PASSPORT_ALLOWED_RESOURCES`), or the request fails with `invalid_target`. If the subject token is already bound to a resource, the requested resource must be within it. Ask for none and the new token inherits the subject's resource.

You can also pass an `actor_token`, the token of the service doing the passing. It must be a live access token too. The actor chain is stored on the new token's row and shows up in introspection as `act`, so the downstream service can see who passed it along. Without an `actor_token`, the new token carries no `act` claim, and the subject's previous chain is not carried over on its own.

## CIBA

The CIBA logic lives in `src/passport.rs` and the endpoint lives in `src/http.rs` (`bc_authorize`). Use CIBA (OpenID Connect Client Initiated Backchannel Authentication) for passwordless or backchannel login: a client asks the server to authenticate a user out of band, for example by pushing a notification to the user's phone, and the user approves there. The client polls until the user decides.

Start a CIBA request:

```console
$ curl -X POST https://auth.example.com/oauth/bc-authorize \
  -u 1:YOUR_CLIENT_SECRET \
  -d scope=openid \
  -d login_hint=ada@example.com \
  -d client_notification_token=NOTIFICATION_TOKEN
```

```json
{
  "auth_req_id": "AUTH_REQ_ID",
  "expires_in": 600,
  "interval": 5
}
```

A row appears in `oauth_ciba_requests` with the auth request id. Your app authenticates the user out of band. Register the hook that answers whether the user approved:

```rust
use rupirate::passport::CibaDecision;

let passport = passport.with_ciba_authenticator(|request| async move {
    // STUB: look the user up by the login hint (for example, an email) and
    // check whether they approved the request in your app.
    // lookup_decision(login_hint: Option<&str>) -> Option<i64>
    match lookup_decision(request.login_hint.as_deref()).await {
        Some(user_id) => CibaDecision::Approve(user_id),
        None => CibaDecision::Pending,
    }
});
```

With no hook registered, the request stays pending until it runs out. The server never makes up an approval.

Poll for the token:

```console
$ curl -X POST https://auth.example.com/oauth/token \
  -d grant_type=urn:openid:params:grant-type:ciba \
  -d auth_req_id=AUTH_REQ_ID \
  -d client_id=1 \
  -d client_secret=YOUR_CLIENT_SECRET
```

While the user has not decided, you get `authorization_pending`. When they approve, the CIBA row is deleted, token rows appear in `oauth_access_tokens` and `oauth_refresh_tokens`, and you get a token pair. When they say no, you get `access_denied`.

## OpenID Connect

The OIDC endpoints live in `src/http.rs` (`discovery`, `userinfo`, `jwks`, `logout`, `check_session`). The signing code lives in `src/jwt.rs`. Passport speaks OpenID Connect on top of the OAuth2 flows: ID tokens, UserInfo, discovery, and session management.

### ID tokens

An ID token is an RS256 JWT that says who signed in. It is issued when the grant includes the `openid` scope. Its claims are `iss` (your issuer), `sub` (the user id), `aud` (the client id, as a string), `exp`, `iat`, `auth_time` (when the user authenticated), and `nonce` (only when the authorize request supplied one). It is signed, not stored.

The ID token minted at exchange carries the same `nonce` as the code, and so does every ID token minted at refresh after it. When the auth-context hook is registered, the ID token also carries `acr` (the satisfied authentication context class) and `amr` (the authentication methods used). See [Hooks](#hooks).

### UserInfo

UserInfo answers both GET and POST at `/oauth/userinfo`. It needs a bearer token with the `openid` scope. Without it, UserInfo answers 403.

```console
$ curl https://auth.example.com/oauth/userinfo \
  -H "Authorization: Bearer opaque-random-string"
```

```json
{ "sub": "42", "name": "Ada Lovelace", "email": "ada@example.com" }
```

A claim is released only for a scope the token carries. The mapping is fixed:

| Scope | Claims released |
|---|---|
| `profile` | `name`, `family_name`, `given_name`, `middle_name`, `nickname`, `preferred_username`, `profile`, `picture`, `website`, `gender`, `birthdate`, `zoneinfo`, `locale`, `updated_at` |
| `email` | `email`, `email_verified` |
| `address` | `address` |
| `phone` | `phone_number`, `phone_number_verified` |

A claim for a scope the token was never granted is dropped, and a claim with no standard mapping (a custom claim from the hook) is dropped too. The claims come from your app's UserInfo hook. Without a hook, UserInfo returns only `sub`. A DPoP-bound token needs a valid DPoP proof at UserInfo, just as it does on a protected route. Presented as a plain bearer token, it is refused.

### Discovery and JWKS

Three public endpoints describe the server. They need no authentication:

| Endpoint | What it returns |
|---|---|
| `/.well-known/openid-configuration` | The OIDC discovery document: issuer, endpoints, supported grants, scopes, and auth methods |
| `/.well-known/oauth-authorization-server` | The RFC 8414 authorization server metadata |
| `/.well-known/jwks.json` | The public keys, so other servers can verify ID tokens and JWT access tokens |

The discovery document lists exactly the grants that are implemented, no more and no less. The deprecated implicit and password grants are deliberately absent, permanently. The `token_endpoint_auth_methods_supported` list omits `tls_client_auth`, because mTLS is not implemented, and lists `client_secret_jwt` only when the secret encryption key is set.

### Pairwise subjects

By default, every client sees the same `sub` for a user. For privacy, you can give each client a different `sub` for the same user:

```console
PASSPORT_SUBJECT_TYPE=pairwise
```

The pairwise `sub` is `base64url(SHA-256(issuer | sector | user_id))`. The sector is the client's `sector_identifier_uri` when set, else the host of the client's first redirect URI. The same user gets a different `sub` in each sector and the same `sub` for every client in one sector. The method is `passport.users().subject_for()` in `src/passport.rs`.

### Step-up auth

The authorize parameters `prompt`, `max_age`, and `acr_values` are listed in [Send the user to authorize](#send-the-user-to-authorize). `acr_values` asks for an authentication context, like `urn:mace:incommon:iap:gold`. Your app supplies the `acr` and `amr` claims through the auth-context hook (see [Hooks](#hooks)). The satisfied `acr` is stored on the code and the token, so ID tokens minted at refresh carry it too.

## Protecting Your API

### The middleware

The middleware lives in `src/middleware.rs`. Put `authenticate_with_passport` on the routes that need a token:

```rust
use rupirate::passport::{authenticate_with_passport, AccessToken};
use laravel::http::Request;

route
    .get("/api/notes", list_notes)
    .middleware(authenticate_with_passport);
```

Attach it with the framework's `.middleware(...)`, not with axum `.layer(...)`. Every request to that route now goes through the middleware first. It reads the `Authorization: Bearer ...` header, looks the token up in `oauth_access_tokens` by its SHA-256, and checks it is not revoked and not expired. A request without a valid bearer token gets a 401 with a `WWW-Authenticate: Bearer error="invalid_token"` header. A DPoP-bound token sent as a plain `Bearer` token also gets a 401. Use `require_passport_dpop` for those routes instead (see [Pushed Authorization Requests and DPoP](#pushed-authorization-requests-and-dpop)).

### Read the token in a handler

The middleware puts the checked `AccessToken` in the request extensions. The struct lives in `src/models.rs`:

```rust
use laravel::http::{Request, Response};
use rupirate::passport::AccessToken;

pub async fn list_notes(request: Request) -> laravel::Result<Response> {
    let token = request
        .extension::<AccessToken>()
        .expect("middleware guarantees a token");

    match token.user_id {
        Some(user_id) => {
            // A user token. Load their notes.
            // STUB: replace with your app's query, returning a Response.
            // list_notes_for(user_id: i64) -> laravel::Result<Response>
            list_notes_for(user_id).await
        }
        None => {
            // A client-credentials token: no user. Decide what a service
            // may see, and do not treat None as user 0.
            // STUB: replace with your app's query, returning a Response.
            // list_public_notes() -> laravel::Result<Response>
            list_public_notes().await
        }
    }
}
```

`user_id` is `None` for client-credentials tokens. Do not use `token.user_id.unwrap_or(0)`: there is no user `0`, and treating a service token as a user is a privilege bug.

### Check scopes

`require_passport_scope` takes a `String` and runs after `authenticate_with_passport`:

```rust
use rupirate::passport::require_passport_scope;

route
    .post("/api/notes", create_note)
    .middleware(authenticate_with_passport)
    .middleware(require_passport_scope("write".to_string()));
```

A token without the `write` scope gets a 403. In a handler, `token.token_can("read")` checks one scope and `token.token_can_all(&["read", "write"])` checks several. See [Scopes](#scopes) for wildcard matching.

### Introspection

If your API runs on another server and cannot read Passport's database, ask the authorization server whether a token is valid. The endpoint lives in `src/http.rs`:

```console
$ curl -X POST https://auth.example.com/oauth/introspect \
  -u 2:WORKER_SECRET \
  -d token=opaque-random-string
```

```json
{
  "active": true,
  "client_id": 1,
  "user_id": 42,
  "scope": "openid profile read",
  "exp": 1764800000,
  "token_type": "Bearer"
}
```

The server looks the token up in `oauth_access_tokens` and answers. A dead token returns `{ "active": false }`. `client_id` and `user_id` are numbers, and there is no `username` field. Introspection is rate-limited, see [Security](#security).

A token only answers to the client it was issued to. A resource server that needs to validate tokens issued to other clients must be marked as one: set `resource_server` on the client (a field on `ClientOptions`, or `clients().set_resource_server(id, true)`). Cross-client introspection is recorded in the audit trail.

**Warning:** The server does not check the token's audience. The resource server must check the `aud` and `scope` in the response itself before accepting a token.

### Revoke a token

```console
$ curl -X POST https://auth.example.com/oauth/revoke \
  -u 1:YOUR_CLIENT_SECRET \
  -d token=opaque-random-string
```

The token's row in `oauth_access_tokens` gets marked revoked, and an event lands in `oauth_audit_log`. Revoking through this endpoint needs client credentials. A user can also revoke their own tokens with just a session, see [Token Management for Users](#token-management-for-users). The service methods are `tokens().revoke`, `tokens().revoke_refresh`, `tokens().revoke_for_client`, and `tokens().revoke_refresh_for_client` in `src/api.rs`.

## Scopes

Scopes are the permissions a client asks for. Say your app has notes: a client might ask to read notes, or to create them. You define the list in config:

```console
PASSPORT_SCOPES=read,write
PASSPORT_SCOPE_DESCRIPTIONS="read=Read your data,write=Change your data"
```

The descriptions show on the consent screen, next to each scope. When a client asks for an authorization code, it lists the scopes it wants in the `scope` parameter. The user can uncheck scopes on the consent screen, and the token carries only the ones they agreed to. Those scopes are stored on the token's row in `oauth_access_tokens`, and your API checks them with `require_passport_scope` or `token.token_can`.

You can limit which scopes a client may ask for with its `allowed_scopes`, stored on the client's row in `oauth_clients`. The `openid` scope is never blocked.

A scope can be a wildcard. The matching lives in `src/passport.rs` (`scope_matches`). `notes.*` covers `notes.read` and `notes.write`, but not `billing.read` or `notes` itself. A bare `*` covers everything. A client configured with `notes.*` may ask for any scope in that namespace, and a token carrying `notes.*` passes a check for `notes.read`.

When a token request asks for no scope, the token gets the default scopes (`PASSPORT_DEFAULT_SCOPES`, empty by default, so the token carries no scopes).

## Managing Clients

The client methods live in `src/passport.rs`. The `Client` struct lives in `src/models.rs`. A client is an app that asks Passport for tokens. It has an id, a name, redirect URIs, and, for confidential clients, a secret. A client may belong to a user or be a first-party app with no owner. Each client is a row in `oauth_clients`.

There are two kinds. A **confidential** client is a server-side app that can keep a secret. It proves itself with the secret (or a JWT) at the token endpoint. A **public** client is a mobile app or SPA that cannot keep a secret. It has no secret and must use PKCE.

Redirect URIs follow RFC 8252. A confidential client accepts only `https` URIs, or `http` on a loopback address (`localhost`, `127.0.0.1`, `[::1]`). A public client may also use a reverse-domain private-use scheme, like `com.example.app:/callback`. The scheme must contain a dot, so a bare scheme like `myapp://callback` is rejected. Dangerous schemes (`javascript:`, `data:`, `file:`, `vbscript:`), fragments, and whitespace are rejected for every client, as is plain `http` on a non-loopback host. At authorize time, a loopback redirect URI matches regardless of port (`http://127.0.0.1:8080/callback` matches a registered `http://127.0.0.1/callback`), but the host must match exactly: `localhost`, `127.0.0.1`, and `[::1]` are three different hosts.

### Create from code

```rust
let (client, secret) = passport
    .clients()
    .create("Web App", Some(42), &["https://app.example/callback".into()], false)
    .await?;
```

`clients().create` returns the client and the plaintext secret. The secret is shown once, then only its hash (or its encrypted form) lives in `oauth_clients`. A client needs no redirect URIs at creation. An empty list is fine. The authorize flow fails later if there is no matching URI, so a client-credentials-only client can be made with none. A public client has no secret:

```rust
let client = passport
    .clients()
    .create_public("Mobile App", Some(42), &["com.example.app:/callback".into()])
    .await?;
```

For per-client settings, use `clients().create_with_options` (or `clients().create_public_with_options`):

```rust
use rupirate::passport::ClientOptions;

let (client, secret) = passport
    .clients()
    .create_with_options(
        "Web App",
        Some(42),
        &["https://app.example/callback".into()],
        false,
        ClientOptions {
            access_token_minutes: Some(30),
            refresh_token_minutes: None,
            allowed_scopes: Some(vec!["read".into()]),
            ..Default::default()
        },
    )
    .await?;
```

`ClientOptions` implements `Default`, so you only set the fields you want. Its fields are `access_token_minutes`, `refresh_token_minutes`, `allowed_scopes`, `skip_consent`, and `resource_server`. Personal access tokens always use the server-wide personal lifetime. There is no per-client personal lifetime.

### List and update

```rust
let clients = passport.clients().list(42).await?;
let client = passport.clients().find(1).await?; // None if there is no client 1

passport.clients().update(1, Some("Web App".into()), None).await?;
```

`clients().list` reads the client's rows out of `oauth_clients`. `clients().update` changes the name and redirect URIs on the row. To change per-client settings, token lifetimes or allowed scopes, use `clients().update_options`:

```rust
use rupirate::passport::ClientOptions;

passport
    .clients()
    .update_options(
        1,
        ClientOptions {
            access_token_minutes: Some(30),
            refresh_token_minutes: None,
            allowed_scopes: Some(vec!["read".into()]),
            ..Default::default()
        },
    )
    .await?;
```

`allowed_scopes` limits which scopes the client may ask for. `openid` is never blocked.

### Rotate a secret

```rust
let new_secret = passport.clients().rotate_secret(1).await?;
```

The old secret stops working right away. The hash on the client's row in `oauth_clients` is replaced. Show the new secret once and store it.

## Dynamic Registration

The endpoint lives in `src/http.rs` (`register`, `register_get`, `register_update`, `register_delete`). A third-party developer can register their own client without asking you (RFC 7591):

```console
$ curl -X POST https://auth.example.com/oauth/register \
  -d client_name=Third-party app \
  -d redirect_uris=https://third.example/callback
```

```json
{
  "client_id": "4",
  "client_secret": "SECRET_SHOWN_ONCE",
  "client_id_issued_at": 1764796400,
  "client_secret_expires_at": 0,
  "registration_access_token": "REGISTRATION_TOKEN",
  "registration_client_uri": "https://auth.example.com/oauth/register/4"
}
```

Only `redirect_uris` is required. The endpoint parses a form body, not JSON. List fields are space- or comma-separated strings. The `client_id` in the response is a string, not a number. A row appears in `oauth_clients` for the new client, and a row in `oauth_registration_tokens` holds the registration token. That token lets the developer read, update, and delete their client at the `registration_client_uri` (RFC 7592).

You can gate registration behind a token: set `PASSPORT_REGISTRATION_REQUIRES_TOKEN=true` and `PASSPORT_REGISTRATION_TOKEN=...`, and the request must carry `Authorization: Bearer ...`. Registration is open by default. If you do not want strangers making clients, gate it.

There is no `--public` flag on `passport:client`. A public client is made through dynamic registration with `token_endpoint_auth_method` set to `none`:

```console
$ curl -X POST https://auth.example.com/oauth/register \
  -d client_name=Mobile App \
  -d redirect_uris=com.example.app:/callback \
  -d token_endpoint_auth_method=none
```

```json
{
  "client_id": "3",
  "client_secret": null,
  "client_id_issued_at": 1764796400,
  "client_secret_expires_at": 0,
  "registration_access_token": "REGISTRATION_TOKEN",
  "registration_client_uri": "https://auth.example.com/oauth/register/3"
}
```

No secret is made, and no secret hash is stored. The redirect URI is your app's reverse-domain scheme (`com.example.app:/callback`), or an `https` App Link / Universal Link. The client lands in `oauth_clients` with no secret. You can also make one from code with `clients().create_public`, see [Managing Clients](#managing-clients).

The flow for a public client is the same as the web app, with two differences. There is no client secret. The token swap sends only `client_id`, `code`, `redirect_uri`, and `code_verifier`. And PKCE is required. The server turns away a public client that leaves out the `code_challenge`.

**Warning:** Never ship a client secret inside a mobile app or SPA. Anything in the app can be pulled out. If your app needs stronger binding, use DPoP.

## Token Management for Users

The endpoints live in `src/http.rs` (`user_tokens`, `user_token_revoke`, `authorized_apps`, `authorized_app_revoke`). A user can see their own tokens and take them back, with just a session. These are JSON endpoints, not HTML pages. Your app builds its own settings UI on top of them.

List the user's tokens, personal access tokens and tokens issued to clients for this user, with scopes and expiry:

```console
$ curl https://auth.example.com/oauth/tokens
```

Revoke one:

```console
$ curl -X POST https://auth.example.com/oauth/tokens/{id}/revoke
```

List the apps the user authorized, with the scopes granted and when:

```console
$ curl https://auth.example.com/oauth/authorized-apps
```

Take back everything a client got for this user:

```console
$ curl -X POST https://auth.example.com/oauth/authorized-apps/{client_id}/revoke
```

That revokes every token for that user and client. The service methods are `users().list_tokens`, `users().revoke_token`, `users().list_authorized_clients`, and `users().revoke_tokens_for_client` in `src/api.rs`.

## Logout

The logout handlers live in `src/http.rs` (`logout`, `check_session`). Set the logout URIs when the client registers, or later from code:

```console
$ curl -X POST https://auth.example.com/oauth/register \
  -d client_name=Web App \
  -d redirect_uris=https://app.example/callback \
  -d frontchannel_logout_uri=https://app.example/logout \
  -d backchannel_logout_uri=https://app.example/backchannel-logout \
  -d post_logout_redirect_uris=https://app.example/logged-out
```

Or from code with the service method:

```rust
let client = passport
    .clients()
    .set_logout_uris(
        1,
        Some("https://app.example/logout".into()),
        Some("https://app.example/backchannel-logout".into()),
        vec!["https://app.example/logged-out".into()],
    )
    .await?;
```

Each URI is checked like a redirect URI: `https`, or `http` on localhost, and no fragment. `clients().update` and `clients().update_options` cannot set them.

When the user signs out of your app, send them to the logout URL so the authorization server knows too (RP-initiated logout):

```text
https://auth.example.com/oauth/logout
  ?id_token_hint=ID_TOKEN
  &post_logout_redirect_uri=https://app.example/logged-out
  &state=STATE
```

The server checks the `id_token_hint`, marks all of the user's tokens for that client revoked in `oauth_access_tokens` and `oauth_refresh_tokens`, ends the OP session, and redirects to `post_logout_redirect_uri`, but only if that URI is registered for the client. An unregistered URI is ignored and the user lands on a plain confirmation page.

If the client registered a `frontchannel_logout_uri`, the server renders a page with a hidden iframe for each logged-in session's URI, so the client app can clear its own session cookie in the browser. If the client registered a `backchannel_logout_uri`, the server POSTs a signed `logout_token` (a JWT) to it. Your app checks the signature against the JWKS, checks the `sid` (session id) matches a session it holds, and clears it. No browser is involved.

The session-management iframe lives at `/oauth/check_session`. It lets a client page ask whether the OP session changed, without a redirect.

## Admin API and Audit Trail

### The admin API

The admin handlers live in `src/http.rs` (`admin_clients`, `admin_tokens`, `admin_stats`, `admin_audit`). Four read-only endpoints, gated by a flag **and** a token. Both have to be set, or the endpoints stay off:

```console
PASSPORT_ADMIN_API=true
PASSPORT_ADMIN_TOKEN=ADMIN_TOKEN
```

```console
$ curl https://auth.example.com/oauth/admin/clients \
  -H "Authorization: Bearer ADMIN_TOKEN"
$ curl https://auth.example.com/oauth/admin/tokens \
  -H "Authorization: Bearer ADMIN_TOKEN"
$ curl https://auth.example.com/oauth/admin/stats \
  -H "Authorization: Bearer ADMIN_TOKEN"
$ curl https://auth.example.com/oauth/admin/audit \
  -H "Authorization: Bearer ADMIN_TOKEN"
```

Each one reads out of the database, clients from `oauth_clients`, tokens from `oauth_access_tokens`, events from `oauth_audit_log`, and returns JSON. The admin API is read-only. There is no endpoint to create, revoke, or disable a client through it. Use the service methods (`clients().create`, `clients().revoke`) from your own code instead. A flag without a token logs a warning and leaves the API off.

### The audit trail

The audit methods live in `src/api.rs` (`audit().record`, `audit().list`). Every important event goes into `oauth_audit_log`: client created, token issued, token revoked, consent given, consent revoked, family revoked on reuse, client revoked, token family revoked, and all of a user's tokens revoked. Read it from code:

```rust
use rupirate::passport::AuditFilter;

let events = passport
    .audit()
    .list(
        AuditFilter {
            event: Some("refresh_reuse_detected".into()),
            client_id: None,
            user_id: Some(42),
        },
        50,
    )
    .await?;
```

Or from the command line:

```console
$ laravel passport:audit
```

It prints the 20 most recent events, one line each. It takes no flags. To filter by event, client, or user, use `audit().list` from code.

## JWT Access Tokens and Client Auth

### JWT access tokens

The signing and verification code lives in `src/jwt.rs`. By default, access tokens are opaque random strings. You can switch to RS256 JWTs:

```console
PASSPORT_ACCESS_TOKEN_FORMAT=jwt
```

The token is a signed JWT with `jti` set to the token row id. The row is still written to `oauth_access_tokens`, so revoking works just the same. Checking accepts both shapes no matter what this is set to, so you can switch without breaking tokens already out there.

A JWT access token carries `iss`, `sub`, `aud`, `exp`, `iat`, `jti`, `scope`, and `client_id`. A DPoP-bound token also carries `cnf` with the bound key thumbprint.

**Note:** JWT access tokens are still checked against the database. Passport writes a row for every token, even JWTs, and checks it on every request. A revoked JWT gets turned away. A setup that checks JWTs without looking at revocation would accept a revoked token. Do not do that.

A resource server that only validates tokens, with no database and no server code, depends on the crate directly with `default-features = false, features = ["verify-only"]` and uses `verify::JwtVerifier` in `src/verify.rs`. This build has no framework, no database, and no server code, and it is not available through the facade:

```toml
[dependencies]
rupirate-passport = { version = "0.5.0", default-features = false, features = ["verify-only"] }
```

```rust
use rupirate_passport::verify::JwtVerifier;

let verifier = JwtVerifier::from_jwks_url("https://auth.example.com/.well-known/jwks.json")
    .unwrap()
    .with_issuer("https://auth.example.com");
let claims = verifier.verify_access_token("eyJ...").unwrap();
assert_eq!(claims.client_id, "42");
```

Or introspect an opaque token at the server with `verify::IntrospectionClient`:

```rust
use rupirate_passport::verify::IntrospectionClient;

let client = IntrospectionClient::new(
    "https://auth.example.com/oauth/introspect",
    "my-client-id",
    "my-client-secret",
);
let result = client.introspect("opaque-token").unwrap();
assert!(result.active);
```

The verifier checks the signature, `exp`, and (when configured) `iss` and `aud`. It verifies RS256 JWTs only, because the server signs with RS256. Revocation is not checked locally: a revoked JWT still verifies until it expires, so call introspection when revocation must be fresh.

### JWT client auth

The client auth code lives in `src/client_auth.rs` (`passport.clients().authenticate_jwt()`). A confidential client can prove itself at the token endpoint with a signed JWT instead of a secret. Two methods work:

- **`private_key_jwt`**: the client signs a JWT with its private key (RS256 or ES256). The server checks it against the client's registered JWKS (`jwks_uri` or inline `jwks`). This is the one to use.
- **`client_secret_jwt`**: the client signs a JWT with its secret as the HMAC key (HS256).

`client_secret_jwt` works when the server can use the raw secret as the HMAC key. That needs the secret stored encrypted, not hashed. Set a 32-byte key:

```console
PASSPORT_SECRET_ENCRYPTION_KEY=$(openssl rand -base64 32)
```

With the key set, new secrets are stored AES-256-GCM-encrypted, and the raw secret becomes the HMAC key, so a standard client signing with the raw secret works. Without the key, `client_secret_jwt` is not advertised. Secrets stored as hashes before you set the key keep working for basic and post auth, but not for `client_secret_jwt`. Rotate them after enabling encryption. Losing the encryption key means rotating every secret stored encrypted with it.

Register a client's JWKS:

```rust
passport
    .clients()
    .set_jwks(1, Some("https://app.example/.well-known/jwks.json".into()), None)
    .await?;
```

The JWKS location is stored on the client's row in `oauth_clients`. Then prove yourself with a JWT assertion:

```console
$ curl -X POST https://auth.example.com/oauth/token \
  -d grant_type=client_credentials \
  -d client_id=1 \
  -d client_assertion_type=urn:ietf:params:oauth:client-assertion-type:jwt-bearer \
  -d client_assertion=CLIENT_SIGNED_JWT
```

The assertion has to be single-use, its id lands in `oauth_client_assertion_jtis` so it cannot be replayed, short-lived, and addressed to the token endpoint (`aud` is the token URL).

## Key Rotation

The rotation methods live in `src/api.rs` (`keys().add`, `keys().retire`, `keys().current_kid`). To rotate, add the new key first, then retire the old one:

```rust
// 1. Add the new key. It becomes the current signing key at once, and its
// kid appears in the JWKS. The old key stays in the JWKS too.
let new_kid = passport.keys().add(NEW_PRIVATE_PEM)?;
let current = passport.keys().current_kid()?;
assert_eq!(current, new_kid);

// 2. Wait until every token the old key signed has expired. Access tokens
// live `access_token_minutes` (60 minutes by default), ID tokens are
// short-lived, and refresh tokens are never signed, so they don't matter
// here.

// 3. Retire the old key. Tokens signed with it stop verifying.
let retired = passport.keys().retire(OLD_KID)?;
```

You cannot retire the last key. The server must always have a signing key. Signing keys accept PKCS#8 and PKCS#1 PEMs.

A key added or retired this way lives only in the running process: it is lost on restart and is not shared with other instances. For a real rotation, change the config instead: set `PASSPORT_JWT_PRIVATE_KEY_PEM` to the new key and put the old key's public PEM in `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM`, then restart (every instance, with the same values). The additional keys are published in the JWKS alongside the current signing key, so tokens signed with a retiring key keep verifying until it is retired.

## Hooks

Hooks live on the `Passport` service in `src/passport.rs`. They are how your app plugs its own logic into Passport. The provider builds the service itself, so you resolve it once at boot and call the `set_*` methods:

```rust
use laravel::Application;
use rupirate::passport::Passport;
use serde_json::json;

Application::configure()
    .booted(|app| async move {
        let passport = app.resolve::<Passport>().await?;

        passport.set_userinfo_claims(|user_id| async move {
            // STUB: load the user from your database and return their claims.
            // `sub` is always added by the server and wins over anything
            // returned here.
            // load_user(user_id: i64) -> User { name: String, email: String }
            let user = load_user(user_id).await;
            json!({
                "name": user.name,
                "email": user.email,
            })
        });

        Ok(())
    });
```

If you build the service by hand, use the `with_*` versions instead:

```rust
let passport = Passport::new(config)
    .with_userinfo_claims(|user_id| async move {
        json!({ "name": "Ada Lovelace" })
    });
```

There are four hooks:

- **`set_userinfo_claims` / `with_userinfo_claims`**: claims for the UserInfo endpoint. Without a hook, UserInfo returns only `sub`, because the framework's user exposes only an id. A claim is released only for a scope the token carries (`profile` for `name`, `email` for `email`), and a claim with no standard mapping is dropped. The hook cannot smuggle custom claims into UserInfo.
- **`set_auth_context_claims` / `with_auth_context_claims`**: the `acr` and `amr` claims for step-up auth. Return a JSON object like `{ "acr": "urn:mace:incommon:iap:gold", "amr": ["pwd"] }`.
- **`set_ciba_authenticator` / `with_ciba_authenticator`**: answers CIBA requests with `CibaDecision::Approve(user_id)`, `CibaDecision::Deny`, or `CibaDecision::Pending`. See [CIBA](#ciba).
- **`set_user_validator` / `with_user_validator`**: checks whether a user is still valid, called with the user id. It runs at authorize, refresh, token exchange, device and CIBA approval, and introspection. Return `false` for a suspended or deleted user, and the request fails: refresh and exchange fail with `invalid_grant`, introspection returns `active: false`. Without a hook, there is no check.

## Testing

The test helper lives in `src/passport.rs` (`passport.tokens().acting_as()`). Use `passport.tokens().acting_as()` to test a protected route. It mints a real token for a user and returns the token string:

```rust
let token = passport
    .tokens()
    .acting_as(42, &["read".into()])
    .await?;

// Send the request with:
// Authorization: Bearer {token}
```

The token is a real row in `oauth_access_tokens`, so your route sees a real token. The helper creates a personal access client called `acting_as` the first time it runs and reuses it after that.

**Warning:** `acting_as` is test-only. Never call it from application code. A production route that mints tokens without authorization is an open door.

You can also test with a real flow. Create a client, then call the service directly:

```rust
use laravel::container::Inject;
use rupirate::passport::Passport;

pub async fn issue_for_worker(
    passport: Inject<Passport>,
) -> laravel::Result<String> {
    let (client, _secret) = passport
        .clients()
        .create("Test", None, &[], false)
        .await?;
    let pair = passport
        .grants()
        .client_credentials(&client, &["read".into()])
        .await
        .map_err(|e| laravel::Error::msg(e.to_string()))?;
    // Send the request with:
    // Authorization: Bearer {pair.access_token}
    Ok(pair.access_token)
}
```

The calls above write the same rows a real flow would: a client row in `oauth_clients` and a token row in `oauth_access_tokens`. Your route sees a real token. For unit tests, call the concept methods directly (`clients().create`, `grants().client_credentials`, `tokens().personal_access`) and check the returned `TokenPair` and `AccessToken`.

## Security

Use HTTPS in production. Tokens and codes in a URL or a header are bearer credentials. Over plain HTTP anyone on the network can read them.

Set a signing key. Without `PASSPORT_JWT_PRIVATE_KEY_PEM`, Passport makes an ephemeral key on first use, which changes every restart and kills outstanding ID tokens and JWTs.

Set the issuer. ID tokens carry it. If it is still `http://localhost:8000` in production, other servers will turn them away.

**Warning:** Never put a client secret in the browser. Only your server sends it. A secret in a mobile app or SPA can be pulled out. Use a public client with PKCE instead, or DPoP.

Always use PKCE. It is required for public clients and a good idea for confidential ones. It stops code interception.

**Warning:** When a user changes their password, revoke all their tokens. A stolen refresh token survives a password change unless you kill it:
>

```rust
passport.users().revoke_all_tokens(42).await?;
```

**Note:** `client_secret_jwt` needs `PASSPORT_SECRET_ENCRYPTION_KEY` set, or it is not advertised. Without the key, a standard client signing with the raw secret will fail, because the server only has the SHA-256 hash of it. See [JWT client auth](#jwt-client-auth).

Redirect URIs must match exactly. A redirect URI has to be `https`, or `http` on localhost, and it must not have a fragment. The authorize flow turns away any URI that is not registered exactly, trailing slash included.

Token responses carry `Cache-Control: no-store`, so browsers and proxies do not cache them.

Secrets and tokens are compared in constant time, so an attacker cannot tell them apart by timing the comparison. The authorize page escapes every value it prints, so a crafted client name cannot inject HTML.

Rate limiting is keyed by the client network (IPv4 address, IPv6 /64, as Laravel Rust 0.5 keys guest limits). No client id is in the key, so different clients behind one address or /64 share a bucket, and one client from different networks gets separate buckets. The token, revoke, introspect, device-code, PAR, register, and CIBA routes are throttled at `token_rate_limit_per_minute` (60 by default), and they share one counter. A stolen client id cannot be brute-forced without limit. Over the limit, the server answers 429 with a `Retry-After` header.

Failed client authentication is also counted per client, so guessing spread over many IP addresses still runs into a wall. After `client_auth_max_failures` failures (10 by default) inside `client_auth_failure_window_seconds` (900), the client is locked out for `client_auth_lockout_seconds` (900): every authentication for that client is refused with the same `invalid_client` error as a wrong secret, including one with the correct secret, so the response does not reveal whether the client is locked, the secret is wrong, or the client does not exist. Wrong, missing, and over-long secrets count, and so do bad `client_secret_jwt` and `private_key_jwt` signatures; unknown and revoked clients are never counted. A successful authentication clears the counter. The lock is recorded in the audit trail as `client_auth_locked`. An operator can end a lockout early with `passport.clients().unlock_auth(id)`, and check one with `passport.clients().auth_locked_until(id)`. Set `PASSPORT_CLIENT_AUTH_MAX_FAILURES=0` to disable the lockout. One trade-off to know: anyone who knows a client id can lock that client out by failing on purpose, so a locked client is a denial-of-service lever against that one client. The default threshold and lockout period keep that window small, and the audit trail shows when it happens. If the lockout table cannot be read (for example you upgraded but have not run `migrate` yet), client authentication fails closed with a server error instead of skipping the lockout.

Refresh-token reuse revokes the family. If a refresh token shows up twice, every token from that login is revoked. That is by design, see [Refresh Tokens](#refresh-tokens). Replaying an authorization code does the same to the pair the code issued.

The atomic exchange and rotation are enforced in the database, with conditional updates. Gate registration and the admin API. Dynamic registration is open by default. If you do not want strangers making clients, set `registration_requires_token`. The admin API needs both `admin_api=true` and an `admin_token`, or it stays off.

Run behind a reverse proxy with the real client IP. Rate limiting and the audit trail use the client IP. If the proxy does not forward it, every request looks like it came from the proxy.

## Production Checklist

- HTTPS everywhere, with HSTS.
- `PASSPORT_ISSUER` set to your real base URL.
- `PASSPORT_JWT_PRIVATE_KEY_PEM` set to a key you control. Keep the key out of the repository. Rotate it on a schedule, see [Key Rotation](#key-rotation).
- When a user changes their password, revoke all their tokens with `passport.users().revoke_all_tokens`, see [Security](#security).
- Reverse proxy forwards the real client IP.
- `laravel passport:purge` on a schedule (daily is enough). It deletes expired rows from `oauth_access_tokens`, `oauth_refresh_tokens`, `oauth_auth_codes`, `oauth_device_codes`, and the rest.
- Dynamic registration gated (`registration_requires_token`), or the registration routes turned off.
- Admin API gated with `admin_api` and `admin_token`, or left off.
- `PASSPORT_SCOPES` and `PASSPORT_SCOPE_DESCRIPTIONS` set to the scopes you actually use.
- Error pages do not leak stack traces or token values.

## Troubleshooting

**I get `invalid_grant` when swapping a code.**

The usual causes, in order: the `redirect_uri` does not match the registered one exactly, trailing slash included; the `code_verifier` is not the one that made the `code_challenge`; the code was already used or ran out (10 minutes, single-use, the code is marked revoked either way).

**I get `invalid_client`.**

The client id or secret is wrong, or the client is revoked. If you are using HTTP Basic auth, check the `client_id:client_secret` pair. If the client was made without `--show-secret`, the secret was never shown. Rotate it.

**The state does not match in my callback.**

The `state` your app sent has to match the one in the callback. If your session was lost between the two, a different domain, or a cookie that did not survive the redirect, the check fails. Keep the state in a cookie that survives the round trip.

**The user goes to the login page in a loop.**

The authorize endpoint needs a session. If your login page sends the user back to authorize without making a session, it loops. Check that sign-in actually makes the session before redirecting.

**My ID token gets rejected by another server.**

Check the issuer (`iss` has to be your real domain), the signature (the JWKS at `/.well-known/jwks.json`), and that the signing key did not rotate. An ephemeral key changes every restart. Set `PASSPORT_JWT_PRIVATE_KEY_PEM`.

**The token endpoint returns 429.**

You hit the rate limit (60 per minute, keyed by IP address). Back off and try again. If your clients really need more, raise `PASSPORT_TOKEN_RATE_LIMIT_PER_MINUTE`. See [Security](#security) for how the limit is keyed.

## API Reference

### Concept classes

Day-to-day work goes through the concept classes in `src/api.rs`, reached from the `Passport` service. Each class is a borrowed view of the same service.

| Accessor | Class | Covers |
|---|---|---|
| `passport.clients()` | `Clients` | Create, list, update, and revoke clients. Rotate secrets. Client authentication, JWKS, logout URIs, sector identifier, auth lockout. |
| `passport.tokens()` | `Tokens` | Personal access tokens, validation, introspection, revocation, token families, `acting_as`, DPoP nonces and proofs. |
| `passport.grants()` | `Grants` | Authorization codes, client credentials, refresh, device flow, PAR, token exchange, CIBA. |
| `passport.users()` | `Users` | A user's tokens, authorized clients, consent, subject identifiers, backchannel logout tokens. |
| `passport.admin()` | `Admin` | Whether the admin API is enabled, statistics, client and token listings, purging expired rows. |
| `passport.audit()` | `Audit` | Recording and listing audit events. |
| `passport.keys()` | `SigningKeys` | Adding and retiring signing keys, the current key ID, the key count. |
| `passport.registration()` | `Registration` | Dynamic client registration: register, read, update, delete. |

The old flat methods on `Passport` still work, but they are deprecated aliases for these classes. New code uses the concept classes.

### Routes

The routes are registered in `src/provider.rs`. All routes live under the prefix (`/oauth` by default) and are only registered when `routes` is `true`. The well-known endpoints are the exception, they sit at the root.

| Method | Path | Auth |
|---|---|---|
| GET | `/oauth/authorize` | Session (`Authenticate`) |
| POST | `/oauth/authorize` | Session (`Authenticate`) |
| GET | `/oauth/device` | Session (`Authenticate`) |
| POST | `/oauth/device` | Session (`Authenticate`) |
| GET | `/oauth/logout` | None (the `id_token_hint` identifies the session) |
| GET | `/oauth/check_session` | None |
| POST | `/oauth/consent/revoke` | Session (`Authenticate`) |
| GET | `/oauth/tokens` | Session (`Authenticate`) |
| POST | `/oauth/tokens/{id}/revoke` | Session (`Authenticate`) |
| GET | `/oauth/authorized-apps` | Session (`Authenticate`) |
| POST | `/oauth/authorized-apps/{client_id}/revoke` | Session (`Authenticate`) |
| POST | `/oauth/token` | Client auth, throttled |
| POST | `/oauth/revoke` | Client auth, throttled |
| POST | `/oauth/introspect` | Client auth, throttled |
| POST | `/oauth/device/code` | Client auth, throttled |
| POST | `/oauth/par` | Client auth, throttled |
| GET | `/.well-known/jwks.json` | None |
| GET | `/.well-known/openid-configuration` | None |
| GET | `/.well-known/oauth-authorization-server` | None |
| GET | `/oauth/userinfo` | Bearer token (checked in the handler) |
| POST | `/oauth/userinfo` | Bearer token (checked in the handler) |
| POST | `/oauth/register` | Throttled (and a bearer token if registration is gated) |
| POST | `/oauth/bc-authorize` | Client auth, throttled |
| GET | `/oauth/register/{client_id}` | Registration token (checked in the handler) |
| PUT | `/oauth/register/{client_id}` | Registration token (checked in the handler) |
| DELETE | `/oauth/register/{client_id}` | Registration token (checked in the handler) |
| GET | `/oauth/admin/clients` | Admin token (checked in the handler) |
| GET | `/oauth/admin/tokens` | Admin token (checked in the handler) |
| GET | `/oauth/admin/stats` | Admin token (checked in the handler) |
| GET | `/oauth/admin/audit` | Admin token (checked in the handler) |

### Token endpoint grants

The token handler lives in `src/http.rs`. The grant methods live in `src/passport.rs`.

| Grant | `grant_type` | Needs |
|---|---|---|
| Authorization code | `authorization_code` | `code`, `redirect_uri`, client auth, `code_verifier` (PKCE) |
| Refresh token | `refresh_token` | `refresh_token`, client auth |
| Client credentials | `client_credentials` | Client auth |
| Device code | `urn:ietf:params:oauth:grant-type:device_code` | `device_code`, client auth |
| Token exchange | `urn:ietf:params:oauth:grant-type:token-exchange` | `subject_token`, `subject_token_type`, client auth |
| CIBA | `urn:openid:params:grant-type:ciba` | `auth_req_id`, client auth |

### Errors

The error codes live in `src/passport.rs` (`PassportError::oauth_error`).

| Error | HTTP status | Meaning |
|---|---|---|
| `invalid_client` | 401 | The client id or secret is wrong, or the client is revoked |
| `invalid_grant` | 400 | The code, refresh token, or subject token is unknown, revoked, or expired |
| `invalid_scope` | 400 | A requested scope is not allowed for this client or token |
| `unsupported_grant_type` | 400 | The `grant_type` is not one Passport supports |
| `unsupported_response_type` | 400 | The `response_type` is not one Passport supports |
| `invalid_request` | 400 | A required parameter is missing or malformed |
| `unauthorized_client` | 400 | The client is not allowed this grant or flow |
| `authorization_pending` | 400 | Device code or CIBA: the user has not decided yet |
| `slow_down` | 400 | Device code or CIBA: polling too fast, wait longer |
| `expired_token` | 400 | Device code or CIBA: the code or request ran out |
| `access_denied` | 400 | The user said no |
| `invalid_dpop_proof` | 400 | The DPoP proof is missing, malformed, or for the wrong key |
| `invalid_target` | 400 | The `resource` is not in the allowed list |
| `unsupported_token_type` | 400 | The token type is not one Passport supports |
| `server_error` | 500 | A storage or server failure |
| Rate limited | 429 | Too many requests; the response carries `Retry-After` |
| `login_required`, `consent_required` | Redirect | `prompt=none` and the user is not signed in or has not agreed; returned as a redirect back to the client, not a JSON body |

### Commands

The commands live in `src/commands.rs`.

| Command | Flags | Meaning |
|---|---|---|
| `passport:client` | `--name` (required), `--redirect` (repeatable), `--personal`, `--user`, `--show-secret` | Create a client |
| `passport:token` | `--user` (required), `--client` (required), `--name` (required), `--scope`, `--show-token` | Create a personal access token |
| `passport:purge` | None | Delete expired auth codes and expired or revoked tokens |
| `passport:audit` | None | Print the 20 most recent audit events |

`passport:client` has no `--public` flag. A public client is made through dynamic registration with `token_endpoint_auth_method` set to `none`, or from code with `clients().create_public`. `passport:purge` deletes expired rows from `oauth_access_tokens`, `oauth_refresh_tokens`, `oauth_auth_codes`, `oauth_device_codes`, and the rest. Run it on a schedule, daily is enough. A revoked refresh token is kept until it expires, because it is the tripwire that detects reuse, so purge never deletes one early.

### Migrations

The migration files live in `database/migrations/`. The provider registers them, so `laravel migrate` picks them up on its own.

| File | Table |
|---|---|
| `2026_12_02_000001_create_oauth_clients_table.rs` | `oauth_clients` |
| `2026_12_02_000002_create_oauth_access_tokens_table.rs` | `oauth_access_tokens` |
| `2026_12_02_000003_create_oauth_refresh_tokens_table.rs` | `oauth_refresh_tokens` |
| `2026_12_02_000004_create_oauth_auth_codes_table.rs` | `oauth_auth_codes` |
| `2026_12_03_000005_add_family_id_to_oauth_refresh_tokens.rs` | `oauth_refresh_tokens` (adds `family_id`) |
| `2026_12_03_000006_add_family_id_to_oauth_access_tokens.rs` | `oauth_access_tokens` (adds `family_id`) |
| `2026_12_03_000007_add_pkce_required_to_oauth_clients.rs` | `oauth_clients` (adds `pkce_required`) |
| `2026_12_03_000008_add_oauth_token_indexes.rs` | Indexes on the token tables |
| `2026_12_03_000009_add_oidc_columns_to_oauth_tables.rs` | OIDC columns (`nonce`, `auth_time`) |
| `2026_12_03_000010_add_per_client_config_to_oauth_clients.rs` | `oauth_clients` (per-client lifetimes and scopes) |
| `2026_12_03_000011_create_oauth_device_codes_table.rs` | `oauth_device_codes` |
| `2026_12_03_000012_create_oauth_par_requests_table.rs` | `oauth_par_requests` |
| `2026_12_03_000013_add_dpop_jkt_to_oauth_access_tokens.rs` | `oauth_access_tokens` (adds `dpop_jkt`) |
| `2026_12_03_000014_create_oauth_dpop_jtis_table.rs` | `oauth_dpop_jtis` |
| `2026_12_03_000015_add_rich_features_tables_and_columns.rs` | `oauth_consents`, `oauth_registration_tokens`, `oauth_ciba_requests`, `oauth_audit_log`, `oauth_client_assertion_jtis`, `oauth_dpop_nonces` |
| `2026_12_03_000016_add_secret_encryption_and_skip_consent.rs` | `oauth_clients` (secret encryption, `skip_consent`) |
| `2026_12_03_000017_add_resource_server_to_oauth_clients.rs` | `oauth_clients` (adds `resource_server`) |
| `2026_12_03_000018_add_family_id_to_oauth_auth_codes.rs` | `oauth_auth_codes` (adds `family_id`) |
| `2026_12_15_000019_create_oauth_client_auth_lockouts_table.rs` | `oauth_client_auth_lockouts` |

What each table holds:

| Table | What it holds |
|---|---|
| `oauth_clients` | Your clients: id, name, secret hash, redirect URIs, per-client settings |
| `oauth_access_tokens` | Access tokens: id (the SHA-256 of the token), user, client, scopes, expiry |
| `oauth_refresh_tokens` | Refresh tokens: family id, which token replaced it, when it was revoked |
| `oauth_auth_codes` | Authorization codes waiting to be swapped for tokens |
| `oauth_device_codes` | Device codes waiting for a user to approve them |
| `oauth_par_requests` | Pushed authorization requests, waiting to be used once |
| `oauth_dpop_jtis` | DPoP proof ids, so a proof cannot be replayed |
| `oauth_dpop_nonces` | DPoP nonces the server handed out |
| `oauth_client_assertion_jtis` | Client JWT assertion ids, so an assertion cannot be replayed |
| `oauth_consents` | Remembered consents: which user agreed to which client and scopes |
| `oauth_registration_tokens` | Tokens for dynamic client registration |
| `oauth_ciba_requests` | CIBA requests waiting for the user to decide |
| `oauth_audit_log` | Every important event: token issued, token revoked, family revoked |
| `oauth_client_auth_lockouts` | Failed client-authentication counts and lockout deadlines, one row per client |

## Configuration

The config struct lives in `src/config.rs`. Every setting is an env var. Change a lifetime and the next token issued uses the new value. Tokens already out there keep theirs.

| Key | Env var | Default | Meaning |
|---|---|---|---|
| `routes` | `PASSPORT_ROUTES` | `true` | Register the package's routes under `prefix` |
| `prefix` | `PASSPORT_PREFIX` | `"/oauth"` | URL prefix of the package's routes |
| `login_url` | `PASSPORT_LOGIN_URL` | `"/login"` | Where the authorize screen sends guests to log in |
| `access_token_minutes` | `PASSPORT_ACCESS_TOKEN_MINUTES` | `60` | Access token lifetime, minutes |
| `refresh_token_minutes` | `PASSPORT_REFRESH_TOKEN_MINUTES` | `20160` | Refresh token lifetime, minutes (14 days) |
| `auth_code_minutes` | `PASSPORT_AUTH_CODE_MINUTES` | `10` | Authorization code lifetime, minutes |
| `personal_token_minutes` | `PASSPORT_PERSONAL_TOKEN_MINUTES` | `525600` | Personal access token lifetime, minutes (1 year) |
| `scopes` | `PASSPORT_SCOPES` | empty | Scopes tokens may carry, comma-separated; empty means no scopes |
| `pkce_mode` | `PASSPORT_PKCE_MODE` | `"public"` | Which clients must use PKCE: `public`, `all`, or `off` |
| `refresh_reuse_grace_seconds` | `PASSPORT_REFRESH_REUSE_GRACE_SECONDS` | `10` | Grace window where presenting a rotated refresh token returns the already-issued pair instead of revoking the family; `0` means strict |
| `refresh_reuse_revokes_family` | `PASSPORT_REFRESH_REUSE_REVOKES_FAMILY` | `true` | Whether rotated-refresh-token reuse revokes the whole family |
| `token_rate_limit_per_minute` | `PASSPORT_TOKEN_RATE_LIMIT_PER_MINUTE` | `60` | Requests per minute; `0` disables it (see [Security](#security) for how the limit is keyed) |
| `issuer` | `PASSPORT_ISSUER` | `"http://localhost:8000"` | Issuer (`iss`) of ID and JWT access tokens, and the discovery base URL; set it to your app's base URL in production |
| `jwt_private_key_pem` | `PASSPORT_JWT_PRIVATE_KEY_PEM` | empty | PEM of the RSA private key (PKCS#8 or PKCS#1) signing ID tokens and JWT access tokens; empty means an ephemeral keypair |
| `jwt_public_key_pem` | `PASSPORT_JWT_PUBLIC_KEY_PEM` | empty | PEM of the RSA public key verifying tokens; only needed when the private key lives somewhere else |
| `jwt_additional_public_keys_pem` | `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM` | empty | Extra RSA public keys for rotation, as a JSON array of PEM strings or PEM blocks joined with newlines; published in the JWKS |
| `secret_encryption_key` | `PASSPORT_SECRET_ENCRYPTION_KEY` | empty | Base64 32-byte key encrypting client secrets at rest (AES-256-GCM) so `client_secret_jwt` can use the raw secret as its HMAC key; empty means SHA-256 hashes and `client_secret_jwt` is not advertised |
| `default_scopes` | `PASSPORT_DEFAULT_SCOPES` | empty | Scopes granted when a token request asks for none; empty means no scopes |
| `access_token_format` | `PASSPORT_ACCESS_TOKEN_FORMAT` | `"opaque"` | `opaque` (random strings) or `jwt` (RS256 JWTs, still recorded in `oauth_access_tokens` so revocation works) |
| `device_code_minutes` | `PASSPORT_DEVICE_CODE_MINUTES` | `10` | Device authorization (RFC 8628) lifetime, minutes |
| `device_verification_uri` | `PASSPORT_DEVICE_VERIFICATION_URI` | `"{prefix}/device"` | Verification URI shown during the device flow; `{prefix}` is replaced with the package prefix |
| `par_request_seconds` | `PASSPORT_PAR_REQUEST_SECONDS` | `60` | Pushed authorization request (RFC 9126) lifetime, seconds |
| `subject_type` | `PASSPORT_SUBJECT_TYPE` | `"public"` | OIDC subject type: `public` (`sub` is the user id) or `pairwise` (a different `sub` per client) |
| `scope_descriptions` | `PASSPORT_SCOPE_DESCRIPTIONS` | empty | `scope=description` pairs, comma-separated; shown on the authorize page next to each scope's checkbox |
| `allowed_resources` | `PASSPORT_ALLOWED_RESOURCES` | empty | Resource indicators (RFC 8707) clients may ask for, comma-separated; empty means any `resource` parameter gets turned away with `invalid_target` |
| `registration_requires_token` | `PASSPORT_REGISTRATION_REQUIRES_TOKEN` | `false` | Whether dynamic registration (RFC 7591) requires a bearer token |
| `registration_token` | `PASSPORT_REGISTRATION_TOKEN` | empty | Bearer token gating dynamic registration when the above is `true` |
| `admin_api` | `PASSPORT_ADMIN_API` | `false` | Whether the admin API (`{prefix}/admin/*`) is enabled; it also needs `admin_token` |
| `admin_token` | `PASSPORT_ADMIN_TOKEN` | empty | Bearer token gating the admin API |
| `client_auth_max_failures` | `PASSPORT_CLIENT_AUTH_MAX_FAILURES` | `10` | Failed client authentications in the window before the client is locked out; `0` disables the lockout (see [Security](#security)) |
| `client_auth_failure_window_seconds` | `PASSPORT_CLIENT_AUTH_FAILURE_WINDOW_SECONDS` | `900` | Window, in seconds, over which client-auth failures are counted |
| `client_auth_lockout_seconds` | `PASSPORT_CLIENT_AUTH_LOCKOUT_SECONDS` | `900` | How long, in seconds, a locked-out client stays locked |

## Limitations

- This package has never run in a real app. It is tested, not proven in production.
- OpenID Connect support is implemented from the specifications and covered by this package's own tests. It has not been validated against the OpenID conformance suite, and no OpenID conformance is claimed. Treat discovery, ID token, and UserInfo behavior as unproven against third-party relying parties until you test your client against it.
- No mTLS (RFC 8705). The framework does not expose the TLS peer certificate to handlers (re-verified against the installed laravel-rust 0.5 source on 2026-12-23: handlers can read only `ConnectInfo<SocketAddr>`), so there is no certificate to check. The reason is recorded in code in `src/mtls.rs`. The `oauth_clients.tls_client_auth_subject_dn` column is reserved for the day the framework exposes it, and it is not read today.
- No SAML2 bearer grant (RFC 7522). Pure-Rust XML canonicalization and XMLDSig crates now exist, but none has been vetted and adopted as a dependency, and hand-rolled canonicalization risks accepting forgeries. The reason is recorded in code in `src/saml.rs`.
- No password grant and no implicit grant, by design.
- The full suite runs on SQLite. On PostgreSQL 16 the refresh, concurrent-exchange/refresh, and grace-0 reuse tests pass live (13 tests, 2026-12-15), so the atomic token claims are proven there; the rest of the suite has not been run on PostgreSQL, and MySQL has not been run live.
- The verify-only client (`src/verify.rs`) does not check revocation locally. A revoked JWT still verifies until it expires, so call introspection when revocation must be fresh.
- Dynamic registration is open by default. Anyone may register a client unless you gate it with `PASSPORT_REGISTRATION_REQUIRES_TOKEN`.
- The admin API is read-only. There is no endpoint to create, revoke, or disable a client through it.
- Introspection is client-scoped: a token only answers to the client it was issued to, unless that client is marked as a resource server. The server does not check the token's audience, so a resource server must check `aud` and `scope` in the response itself.
- Passport does not check whether a user is suspended or deleted. Register a `user_validator` hook and it checks at authorize, refresh, token exchange, device and CIBA approval, and introspection.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passport/LICENSE).
