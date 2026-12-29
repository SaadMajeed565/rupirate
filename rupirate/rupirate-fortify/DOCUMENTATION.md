# rupirate-fortify

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Registration](#registration)
- [Login and Throttling](#login-and-throttling)
  - [Logging Out](#logging-out)
- [One-Time Login Codes](#one-time-login-codes)
  - [Requesting a Code](#requesting-a-code)
  - [Logging In with a Code](#logging-in-with-a-code)
  - [How Codes Are Protected](#how-codes-are-protected)
- [Two-Factor Authentication](#two-factor-authentication)
  - [Setting Up the Framework Column](#setting-up-the-framework-column)
  - [Enrollment](#enrollment)
  - [The Login Challenge](#the-login-challenge)
  - [Recovery Codes](#recovery-codes)
- [Password Confirmation](#password-confirmation)
- [Password Reset](#password-reset)
- [Email Verification](#email-verification)
- [Profile and Password Update](#profile-and-password-update)
- [Password Policy](#password-policy)
- [Events](#events)
- [Errors](#errors)
- [Configuration](#configuration)
- [Upgrading from 0.2](#upgrading-from-02)
- [API Reference](#api-reference)
  - [Fortify](#fortify)
  - [Concept Classes](#concept-classes)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-fortify` is the authentication flows layer for Laravel Rust: the flows the framework still leaves to every application, plus thin gates over the ones it now ships itself.

Since Laravel Rust 0.6/0.7 the framework provides login throttling, TOTP two-factor authentication with recovery codes, and password confirmation (`RequirePassword`). Fortify 0.4.0 therefore owns none of that. There is no fortify TOTP implementation, no secret or recovery-code storage, no pending-challenge session state, no confirmation session state or middleware, and no per-login-and-address throttle bucket. What fortify keeps is registration, one-time login codes, enumeration-safe password reset and email verification wrappers, distributed login budgets (per login across addresses, per address across logins), password policy extras, profile email-change handling, fail-closed feature toggles, and audit events — one concept class per flow, delegating to the framework primitives.

The entry point is `Fortify` in `src/fortify.rs`, with one accessor per concept: `registration()`, `authentication()`, `login_attempts()`, `login_codes()`, `password_reset()`, `verification()`, `two_factor()`, `password_confirmation()`, `profile()`, and `password_policy()`. Each concept lives in its own file, named in its section below.

This guide uses one example throughout: an application whose user is Ada, `ada@example.com`, with a `Users` provider registered as the session guard and handlers under `/register`, `/login`, and `/settings`. Fortify is headless: it ships no routes, views, migrations, or user table. Your handlers own the URLs and responses, and your closures own storage. The examples write handlers generically over your user type `U`, so the storage closure and the guard are the only application-specific pieces.

**Note:** Fortify composes with the token layers instead of competing with them. Fortify logs the browser session in; Laravel Rust framework personal access tokens (`auth.tokens()`) and rupirate-passport issue API tokens for the same account. (`rupirate-sanctum` is retired: its 0.8.0 release is a pointer deprecation, and the framework tokens supersede it.)

Examples use the facade paths (`rupirate::fortify::`). If you installed the crate directly, swap the prefix for `rupirate_fortify::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["fortify"] }
```

```bash
# Or with cargo:
cargo add rupirate --features fortify
```

Or install the crate directly:

```toml
[dependencies]
rupirate-fortify = "0.4.0"
```

Register the provider and your session guard. `Users` is your application's user provider type. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::fortify::FortifyServiceProvider;

fn register() {
    Application::configure()
        .with_providers(|providers| {
            providers.add(FortifyServiceProvider);
        })
        .with_auth(|auth, _| {
            // Users is your application's user provider type.
            auth.session::<Users>();
        });
}
```

The provider discovers the `FORTIFY_*` configuration and registers one `Fortify` for handlers to inject. A bad setting fails the boot with a clear message. Two-factor storage is the framework's `two_factor` column on your user record, described under Two-Factor Authentication; fortify ships no migration for it.

## Getting Started

Inject `Fortify` into a handler and take the concept you need. Here Ada's chosen password is checked against the shared policy before anything is stored:

```rust
use laravel::container::Inject;
use rupirate::fortify::Fortify;

async fn check_password(fortify: Inject<Fortify>) -> laravel::Result<()> {
    fortify
        .password_policy()
        .validate("correct horse battery", Some("ada@example.com"), Some("Ada"))
        .map_err(|error| error.into_laravel_error())?;
    Ok(())
}
```

Refusals are `FortifyError` values with an HTTP status, defined in `src/error.rs`. The flows return them already converted into framework errors, so `?` in a handler carries the right status. Messages are generic by design, as each section describes: a refusal never confirms whether an account exists. Framework refusals fortify delegates to (the pair-throttle `429`, an invalid two-factor code, a stale password confirmation) keep the framework's own error shape.

The full loop for Ada is: register, verify her email, log in through the framework guard with fortify's distributed budgets in front of it or with a one-time code delivered to her mailbox, enroll framework two-factor behind a password confirmation through fortify's gate, and answer the framework challenge at the next login. The sections below cover each step.

## Registration

Registration lives in `src/registration.rs` as `RegisteredUsers`. It normalizes the name and email, checks the password policy and confirmation, and hashes the password with the framework bcrypt. Your closure stores the prepared registration and returns the new user:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use rupirate::fortify::{CreateUserError, Fortify, PreparedRegistration, RegistrationInput};
use std::future::Future;

async fn register<U, F, Fut>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    form: RegistrationInput,
    create_user: F,
) -> laravel::Result<()>
where
    U: Authenticatable,
    F: FnOnce(PreparedRegistration) -> Fut,
    Fut: Future<Output = Result<U, CreateUserError>>,
{
    let user = fortify.registration().register(&form, create_user).await?;
    auth.login(&user).with_two_factor().await?;
    Ok(())
}
```

Log the new user in with `with_two_factor()`, not a bare `login`, so an account that somehow already has framework credentials is still challenged. `RegistrationInput` carries `name`, `email`, `password`, and `password_confirmation` as submitted. `PreparedRegistration` carries the normalized `name` and `email` and the `password_hash` to store. Your closure inserts the row and returns `CreateUserError::Duplicate` for a taken email or `CreateUserError::Failed` for any other storage failure, logging the real cause itself first.

A duplicate email and any other storage failure produce the same generic refusal, so the response does not confirm the email is taken. If you prefer an explicit uniqueness message, check uniqueness in your handler before calling `register`. Set `FORTIFY_REGISTRATION_ENABLED=false` to close sign-ups without removing routes; existing users still log in.

`prepare(&form)` validates and hashes without storing, when your handler needs the prepared value before it decides. After registering, send a verification link when your application requires one, as described under Email Verification.

## Login and Throttling

Login lives in `src/login.rs` as `Authentication` and `LoginAttempts`. Credential checking, the per-login-and-client-network throttle, timing equalization, session regeneration, remember cookies, and the two-factor challenge are the framework guard's. Fortify checks its distributed budgets first, hands the configured pair limit to the guard, maps a credential failure to one generic refusal, enforces the fail-closed two-factor toggle, and dispatches the audit events.

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use rupirate::fortify::{Fortify, LoginOutcome};

async fn login<U: Authenticatable>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    email: &str,
    password: &Password,
    ip: &str,
) -> laravel::Result<bool> {
    let outcome = fortify
        .authentication()
        .attempt(&auth, email, password, ip, false)
        .await?;
    match outcome {
        // Logged in. Redirect Ada home.
        LoginOutcome::Authenticated(_user) => Ok(true),
        // Password correct, framework challenge pending. Nobody
        // is logged in yet; redirect to the two-factor
        // challenge page.
        LoginOutcome::TwoFactorRequired => Ok(false),
    }
}
```

There is no two-factor loader closure and no session argument any more: the framework reads the account's `two_factor` credentials itself. `LoginOutcome::TwoFactorRequired` carries no user, because the framework does not hand the challenged user back from an attempt; read it in the challenge handler with `TwoFactor::challenged_user()` when the page needs it. When two-factor is disabled in configuration but the account is enrolled, the login is refused with `403`: a config flip never silently drops the second factor. The pending framework challenge is left uncompleted, and fortify's gate refuses to complete it while the toggle is off, so route the challenge handler through the gate (see Two-Factor Authentication).

Throttling is two layers, and they do not double-count. The framework counts each attempt against its pair bucket — `FORTIFY_LOGIN_MAX_ATTEMPTS` per `FORTIFY_LOGIN_DECAY_SECONDS` for one login from one client network (IPv4 address or IPv6 `/64`) — before checking the password, and clears the count when the password matches. Fortify does not count that bucket. On top of it, fortify's distributed budgets count failures per login across every address (at least 20, four times the pair limit) and per address across every login (at least 50, ten times the pair limit) in the same window, so rotating addresses or logins does not mint a fresh budget. A successful credential check clears the account budget; the address budget deliberately stays, so one good login cannot erase a stuffing run's evidence. Counts live in the framework rate limiter under hashed keys, shared across servers through the cache, and the limits apply identically to logins that exist and logins that do not. Pass `request.ip()` — never a forwarded-for header value.

The refusal for an unknown login, a wrong password, and a passwordless account is the same generic `422`. A distributed-budget refusal is fortify's `429` with `retry_after_seconds`; a pair-throttle refusal is the framework's `429` validation error with the wait on the login field. Throttled retries are not counted against the distributed budgets, so they cannot burn the account budget and lock the owner out from elsewhere.

`fortify.login_attempts()` exposes the distributed budgets on their own for a custom login handler, with `ensure_allowed`, `record_failure`, `clear`, `account_key`, `ip_key`, and `pair_limit` (the limit to hand the framework guard). There is no pair `key` any more: that bucket is the framework's, and fortify neither reads nor writes it.

**Warning:** `Authentication::attempt` is the supported credential-check entry point. Calling the framework's `Auth::validate` directly (for example to mint an API token) bypasses fortify's distributed budgets, two-factor toggle, and audit events, though the framework still pair-throttles it. Route credential endpoints through `attempt` and the gated challenge first. For a code check without a browser session, use the gate's `verify`.

### Logging Out

Logout goes through the guard, which invalidates the session — pending challenge and password confirmation included — and rotates the remember token:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use rupirate::fortify::Fortify;

async fn logout<U: Authenticatable>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
) -> laravel::Result<()> {
    fortify.authentication().logout(&auth).await
}
```

## One-Time Login Codes

One-time login codes live in `src/login_code.rs` as `LoginCodes`. Ada can log in with a six-digit code instead of her password: the package generates the code and owns its lifecycle, and your closures do the two things only your application can do, finding the account for a login and delivering the code by email, SMS, or any other channel.

### Requesting a Code

The request handler passes a finder closure and a delivery closure. The finder loads the account for the normalized login, or `None`. The delivery closure receives the account and a `LoginCode`, reads the code with `expose()`, and queues the message that carries it:

```rust
use laravel::auth::Authenticatable;
use laravel::container::Inject;
use rupirate::fortify::{Fortify, LoginCode};
use std::future::Future;

async fn request_code<U, Find, FindFut, Deliver, DeliverFut>(
    fortify: Inject<Fortify>,
    ip: &str,
    find_user: Find,
    deliver: Deliver,
) -> laravel::Result<&'static str>
where
    U: Authenticatable,
    Find: FnOnce(String) -> FindFut,
    FindFut: Future<Output = laravel::Result<Option<U>>>,
    Deliver: FnOnce(U, LoginCode) -> DeliverFut,
    DeliverFut: Future<Output = laravel::Result<()>>,
{
    fortify
        .login_codes()
        .request("ada@example.com", ip, find_user, deliver)
        .await
}
```

The answer is always the same message, `LOGIN_CODE_SENT`, whether or not the login has an account. An unknown login, a malformed login, a throttled request, and a request inside the resend cooldown all send nothing and answer that message. Requests are throttled to five an hour per login and address, and five an hour per login across addresses. A second request inside the cooldown, one minute by default, leaves the issued code valid instead of sending another. A request after the cooldown issues a fresh code, and the previous code stops working.

**Note:** Queue the delivery, as the framework queues reset mail. A delivery closure that waits on a mail or SMS provider makes the response wait too, and its timing then says whether the account exists. If delivery fails, the issued code is deleted and the error is returned, so Ada can ask again right away instead of waiting out the cooldown for a code that never arrived.

The plaintext code exists only in the `LoginCode` your closure receives. Its `Debug` form is redacted and it has no `Display`, so it cannot leak into a log line by accident. Put `code.expose()` in the message, tell Ada it expires in ten minutes by default, and forget it.

### Logging In with a Code

Verification takes the finder closure and answers the same `LoginOutcome` as a password login. There is no session argument and no two-factor loader any more:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use rupirate::fortify::{Fortify, LoginOutcome};
use std::future::Future;

async fn verify_code<U, Find, FindFut>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    code: &str,
    ip: &str,
    find_user: Find,
) -> laravel::Result<bool>
where
    U: Authenticatable,
    Find: FnOnce(String) -> FindFut,
    FindFut: Future<Output = laravel::Result<Option<U>>>,
{
    let outcome = fortify
        .login_codes()
        .verify(&auth, "ada@example.com", code, ip, false, find_user)
        .await?;
    match outcome {
        // Logged in. Redirect Ada home.
        LoginOutcome::Authenticated(_user) => Ok(true),
        // Code correct, framework challenge pending. Nobody is
        // logged in yet; redirect to the two-factor challenge
        // page.
        LoginOutcome::TwoFactorRequired => Ok(false),
    }
}
```

A code proves Ada holds the mailbox or phone, so it does not replace the second factor. The login itself is the framework guard's `login(&user).with_two_factor()`, so an enrolled account stops at the same framework challenge a password login stops at, completed through fortify's gate as described under Two-Factor Authentication. When two-factor is disabled in configuration but the account is enrolled, the login is refused outright, and the code is already spent; Ada asks for a new one once two-factor is back on.

Spaces and hyphens in the typed code are ignored, so `123 456` works. The code is spent before the session login, so it never works twice, and the framework guard regenerates the session ID as it does for a password login. The `remember` argument sets a remember cookie on the completed login, exactly as in `Authentication::attempt`.

### How Codes Are Protected

Issued codes live in the framework cache's default store, as password reset tokens do, under a hashed key that never contains the login. The code itself is never stored. A six-digit code has only a million possibilities, so a fast hash could be enumerated offline from a leaked cache entry in seconds; the stored form is a bcrypt hash, through the framework's password hashing, over the code bound to the login it was issued for. Enumerating it costs a bcrypt per guess, and a code issued for one login never verifies for another. The entry also names the account it was issued to, so a code sent to a previous owner of an email address cannot log in a new account that registered the same address.

A code expires after ten minutes by default and is destroyed after five failed verifications, and wrong guesses never extend its life. Failed verifications count against fortify's distributed login budgets, as failed passwords do, and a successful credential check clears the account budget. They do not count against the framework's pair throttle, which counts password attempts only; code guessing is bounded instead by the per-code attempt limit, a per-account verification budget keyed by user id (so alternating login aliases does not mint fresh guesses), and the request budget. Issuing, spending attempts on, and spending a code are serialized per login through a cache lock, so parallel guesses cannot multiply the attempt budget and two verifications of the same code cannot both succeed.

Every verification refusal is the same `422`: unknown login, no code pending, wrong code, expired code, and exhausted code are indistinguishable, and each costs the same bcrypt work. Set `FORTIFY_LOGIN_CODE_ENABLED=false` to turn the flow off; requests refuse, and codes issued before the flip refuse too.

## Two-Factor Authentication

Two-factor authentication is the framework's. Fortify's part, in `src/two_factor.rs`, is `TwoFactorGate`: the fail-closed `FORTIFY_TWO_FACTOR_ENABLED` toggle and the fortify audit events in front of `laravel::auth::TwoFactor`. Enrollment, QR codes, secret storage, code verification, replay refusal, recovery codes, the per-account code budget, and the challenge lifetime are all framework behavior with framework parameters — eight recovery codes, five code attempts per minute per account for both setup and login, a ten-minute challenge, one 30-second step of clock drift either side, and your application name as the authenticator issuer. None of that is configurable through fortify any more.

Route every enrollment and challenge handler through the gate, not the framework extractor directly. Calling the extractor directly bypasses the toggle: with two-factor turned off, a direct `challenge` call would still complete an enrolled login, which is exactly the silent second-factor drop the toggle exists to prevent.

### Setting Up the Framework Column

Add a nullable text column to your `users` table and the matching field to your user model, as the framework's two-factor guide describes:

```rust
use laravel::auth::{Authenticatable, RememberToken, TwoFactorCredentials};
use laravel::crypt::Encrypted;
use laravel::hash::PasswordHash;
use laravel::model::model;

#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: u64,
    pub name: String,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    #[serde(skip)]
    pub two_factor: Option<Encrypted<TwoFactorCredentials>>,
}
```

The derive recognizes the `two_factor` field, implements `TwoFactorAuthenticatable`, and `user.has_two_factor()` reports enrollment. The framework's model provider (`model::Users`) stores and compare-and-swaps the credentials for you. A custom `UserProvider` must implement `update_two_factor` atomically — replace the credentials only if the password hash and current credentials still match the user it was handed, and store the replacement remember token in the same write on disable — and its user type must return the credentials from `Authenticatable::two_factor()`. Mark the challenge page handler with `#[laravel::auth::page(two_factor_challenge)]`; the application refuses to serve requests when a user type has a two-factor field but no challenge page.

There is no fortify stored form to persist after a challenge, and no updated value to write back: the framework persists spent recovery codes and replay state through the provider itself.

### Enrollment

Protect the settings routes with password confirmation (see Password Confirmation), then start, display, and confirm enrollment through the gate. The framework keeps the pending setup in the session, so refreshing the page shows the same QR code, and nothing is stored on the user until confirmation succeeds:

```rust
use laravel::auth::{TwoFactor, TwoFactorAuthenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use rupirate::fortify::Fortify;

async fn begin_enrollment<U: TwoFactorAuthenticatable>(
    fortify: Inject<Fortify>,
    two_factor: TwoFactor<U>,
) -> laravel::Result<Option<String>> {
    fortify.two_factor().enable(&two_factor).await?;
    let pending = fortify.two_factor().pending(&two_factor)?;
    // Render pending.qr_code_svg()? and pending.secret() for Ada
    // to scan or type into her authenticator app.
    Ok(pending.map(|setup| setup.otpauth_url()))
}

async fn confirm_enrollment<U: TwoFactorAuthenticatable>(
    fortify: Inject<Fortify>,
    two_factor: TwoFactor<U>,
    user: &U,
    code: &Password,
) -> laravel::Result<()> {
    fortify.two_factor().confirm(&two_factor, user, code).await
}
```

After confirmation the framework has generated eight recovery codes, readable through `user.two_factor` on a freshly loaded user (`credentials.recovery_codes()`). Show them once, right after confirmation or when Ada explicitly asks, and have her save them somewhere she can reach without her phone. The confirming code cannot be replayed as a login code. Calling `enable` while two-factor is already on does not generate a new QR code; to pair a new phone, Ada disables first, then enrolls again — and until she confirms the new setup, her password alone signs her in, so keep that window short and behind password confirmation.

### The Login Challenge

A password login and a login-code login both stop at the framework challenge for an enrolled account. The challenge handler takes the framework extractor and completes through the gate:

```rust
use laravel::auth::{TwoFactor, TwoFactorAuthenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use rupirate::fortify::Fortify;

#[laravel::auth::page(two_factor_challenge)]
async fn show_challenge<U: TwoFactorAuthenticatable>(
    two_factor: TwoFactor<U>,
) -> laravel::Result<bool> {
    // False means no live challenge: send Ada back to login.
    Ok(two_factor.challenged_user().await?.is_some())
}

async fn complete_challenge<U: TwoFactorAuthenticatable>(
    fortify: Inject<Fortify>,
    two_factor: TwoFactor<U>,
    code: &Password,
) -> laravel::Result<U> {
    fortify.two_factor().challenge(&two_factor, code).await
}
```

Use a text input for the code so leading zeros and recovery codes paste cleanly, and declare it as a framework `Password` field so it stays out of logs and old input. Each code works once. The framework limits each account to five code attempts per minute across logins, so starting a new password login does not mint fresh guesses, and after ten minutes the pending challenge expires. When a login request expects JSON, the framework answers `{"two_factor": true}` instead of redirecting; an invalid code is a `422` and throttled attempts a `429`, both framework validation errors on the `code` field. Fortify's gate adds the toggle check and dispatches `LoginSucceeded` with `two_factor: true`, plus `RecoveryCodeUsed` when a recovery code was spent.

For a code check without a browser session, such as issuing an API token, the gate's `verify(&two_factor, &user, &code)` runs the same framework budget, replay refusal, and persistence and returns the updated user, without logging a session in.

### Recovery Codes

Regenerate and disable through the gate, behind password confirmation:

```rust
use laravel::auth::{TwoFactor, TwoFactorAuthenticatable};
use laravel::container::Inject;
use rupirate::fortify::Fortify;

async fn regenerate_codes<U: TwoFactorAuthenticatable>(
    fortify: Inject<Fortify>,
    two_factor: TwoFactor<U>,
) -> laravel::Result<()> {
    fortify.two_factor().regenerate_recovery_codes(&two_factor).await
}

async fn disable_two_factor<U: TwoFactorAuthenticatable>(
    fortify: Inject<Fortify>,
    two_factor: TwoFactor<U>,
    user: &U,
) -> laravel::Result<()> {
    fortify.two_factor().disable(&two_factor, user).await
}
```

Regeneration replaces all eight codes immediately; read the new set from a freshly loaded user and show it once. Disabling cancels a pending setup, or removes the credentials and signs out Ada's other browser sessions. Disable is deliberately allowed while `FORTIFY_TWO_FACTOR_ENABLED=false`: behind password confirmation it is the escape hatch that lets an enrolled user remove the second factor instead of being locked out until the toggle returns. Enrollment, confirmation, regeneration, and challenge completion are refused while the toggle is off.

Recovery codes are stored by the framework inside the encrypted `two_factor` column, not as fortify hashes, and they are readable through `recovery_codes()` whenever the user is loaded. Treat any page that displays them as sensitive: password confirmation in front of it, history encryption with Inertia, and no logging.

## Password Confirmation

Password confirmation is the framework's: `Auth::confirm_password` records it in the framework session state, and the `RequirePassword` middleware guards routes with it. Fortify's `PasswordConfirmation`, in `src/password_confirmation.rs`, keeps the two things the framework leaves to the application: a per-account failure budget shared by every current-password check, and the configured timeout handed to the middleware.

Protect sensitive routes with the middleware at the configured timeout, and mark the confirmation page:

```rust
use laravel::routing::Router;
use rupirate::fortify::Fortify;

async fn disable_two_factor() -> laravel::Result<()> {
    Ok(())
}

fn routes(route: &mut Router, fortify: &Fortify) {
    route
        .post("/two-factor/disable", disable_two_factor)
        .middleware(fortify.password_confirmation().require_password());
}
```

`require_password()` is the framework `RequirePassword` at `FORTIFY_CONFIRMATION_TIMEOUT_SECONDS` (three hours by default). Guests go to the login page; a signed-in user whose confirmation is stale is redirected to the handler marked `#[laravel::auth::page(confirm_password)]`, or gets a `423` when the request expects JSON. The framework binds the confirmation to its session and clears it on login. There is no fortify confirmation key, no `is_confirmed` / `ensure_confirmed` handler check, and no fortify middleware: the framework exposes confirmation freshness only through the middleware, so guard the route rather than checking inside the handler.

The confirmation form handler confirms through fortify's gate:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use rupirate::fortify::Fortify;

async fn confirm_password<U: Authenticatable>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    password: &Password,
) -> laravel::Result<()> {
    fortify.password_confirmation().confirm(&auth, password).await
}
```

A guest, a passwordless account, and a wrong password get the same `422` refusal. Each try counts against a per-account budget of five per minute shared with the current-password check in password update, so a hijacked session cannot brute-force the password by alternating endpoints; a success clears the budget. The framework itself does not throttle `confirm_password`, so this budget is the throttle — do not call `auth.confirm_password` directly from a handler, or the budget is bypassed.

## Password Reset

Password reset lives in `src/password_reset.rs` as `PasswordReset`, on the framework `Passwords` primitive. Mark your reset page handler with `#[laravel::auth::page(reset_password)]` as the framework requires. The reset and verification emails render through the framework view engine, so the application needs one registered, such as the framework `minijinja` feature.

```rust
use laravel::auth::{Authenticatable, Passwords};
use laravel::container::Inject;
use laravel::mail::Address;
use rupirate::fortify::Fortify;

async fn request_reset<U: Authenticatable>(
    fortify: Inject<Fortify>,
    passwords: Passwords<U>,
    ip: &str,
) -> laravel::Result<&'static str>
where
    for<'a> &'a U: Into<Address>,
{
    fortify
        .password_reset()
        .request(&passwords, "ada@example.com", ip)
        .await
}
```

The answer is always the same message, `RESET_LINK_SENT`, whether or not the email has an account, and a malformed address gets the same answer with no mail sent. Requests are throttled to five an hour per email and address, and five an hour per email across addresses, on top of the framework per-account resend window, so rotating addresses cannot flood one mailbox. A throttled request sends nothing and answers the same message.

Completion checks the password policy before the single-use token is consumed, so a weak password never burns the link:

```rust
use laravel::auth::{Auth, Authenticatable, Passwords};
use laravel::container::Inject;
use rupirate::fortify::Fortify;

async fn complete_reset<U: Authenticatable>(
    fortify: Inject<Fortify>,
    passwords: Passwords<U>,
    auth: Auth<U>,
    token: &str,
    new_password: &str,
) -> laravel::Result<()> {
    let user = fortify
        .password_reset()
        .reset(&passwords, "ada@example.com", token, new_password, new_password)
        .await?;
    // Log in through the challenge, never straight past it. When
    // the account is enrolled this returns the framework's
    // two-factor-required error and Ada answers the challenge
    // through fortify's gate.
    auth.login(&user).with_two_factor().await
}
```

The framework verifies the token, stores the new hash, deletes the token, and logs the user's other sessions out. Decide in your handler whether to log Ada in at all; if you do, use `with_two_factor()` as above.

## Email Verification

Email verification lives in `src/verification.rs` as `Verification`, on the framework `EmailVerification` primitive. Mark your verify handler with `#[laravel::auth::page(verify_email)]` and protect routes with the framework `RequireVerifiedEmail` middleware where needed.

```rust
use laravel::auth::{EmailVerification, MustVerifyEmail};
use laravel::container::Inject;
use laravel::mail::Address;
use rupirate::fortify::Fortify;

async fn resend_verification<U: MustVerifyEmail>(
    fortify: Inject<Fortify>,
    verification: EmailVerification<U>,
    user: &U,
    ip: &str,
) -> laravel::Result<&'static str>
where
    for<'a> &'a U: Into<Address>,
{
    fortify.verification().resend(&verification, user, ip).await
}
```

Resends are throttled to five an hour per account and address, and five an hour per account across addresses. A throttled resend, and a resend for an already verified user, answer the same message, `VERIFICATION_LINK_SENT`, and send nothing.

Completion is the framework check: a link for another account or a changed address is refused with `403`, and opening a link twice works.

```rust
use laravel::auth::{EmailVerification, MustVerifyEmail};
use laravel::container::Inject;
use rupirate::fortify::Fortify;

async fn verify_email<U: MustVerifyEmail>(
    fortify: Inject<Fortify>,
    verification: EmailVerification<U>,
) -> laravel::Result<U> {
    fortify.verification().verify(&verification).await
}
```

## Profile and Password Update

Profile update lives in `src/profile.rs` as `Profile`. An email change is an account-recovery change, so the route that applies one must sit behind `RequirePassword` (see Password Confirmation); fortify validates the change and reports whether the email changed, and your closure applies it, clears the verified timestamp, and triggers a new verification link. There is no in-handler confirmation check any more — the framework owns that session state and exposes it only through the middleware — so when one handler serves name and email changes, guard the whole route. Confirming for a name change too is the safe side.

```rust
use laravel::container::Inject;
use rupirate::fortify::{Fortify, PreparedProfile};
use std::future::Future;

async fn update_profile<F, Fut>(
    fortify: Inject<Fortify>,
    apply: F,
) -> laravel::Result<bool>
where
    F: FnOnce(PreparedProfile) -> Fut,
    Fut: Future<Output = laravel::Result<()>>,
{
    let prepared = fortify
        .profile()
        .update("ada@example.com", "Ada Lovelace", "ada@new.example.com", apply)
        .await?;
    if prepared.email_changed {
        // Clear email_verified_at, then resend verification.
    }
    Ok(prepared.email_changed)
}
```

Your closure applies `prepared.name` and `prepared.email` to the record. `prepare(current_email, name, email)` validates without applying, when your handler needs the prepared value first.

Password update checks the current password under the same per-account budget as password confirmation, applies the policy, refuses reusing the current password, and lets the framework guard rotate the session and end other sessions:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use rupirate::fortify::Fortify;

async fn update_password<U: Authenticatable>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    current_password: &Password,
    new_password: &str,
) -> laravel::Result<()> {
    fortify
        .profile()
        .update_password(
            &auth,
            current_password,
            new_password,
            new_password,
            Some("ada@example.com"),
            Some("Ada"),
        )
        .await
}
```

## Password Policy

The policy lives in `src/password_policy.rs` as `PasswordPolicy`. Registration, reset, and password update enforce the same rules, so no flow is a weaker way in than another. These are fortify's extras on top of the framework's hashing: the framework checks passwords, it does not set a policy for new ones.

```rust
use rupirate::fortify::PasswordPolicy;

fn check_policy() -> Result<(), rupirate::fortify::FortifyError> {
    let policy = PasswordPolicy::min_length(12)
        .require_mixed_case(true)
        .require_numbers(true);
    assert_eq!(policy.min_length_value(), 12);
    policy.validate("Correct Horse 42", Some("ada@example.com"), Some("Ada"))
}
```

The default minimum is 12 characters, from `FORTIFY_PASSWORD_MIN_LENGTH`. The framework bcrypt ceiling of 72 bytes is always the maximum, and longer passwords are refused rather than truncated. A password containing the email local part or the account name is refused. Mixed case, numbers, and symbols are opt-in through configuration. `validate_confirmed` adds the confirmation match. `normalize_email` and `normalize_name` are public for handlers that need the same normalization.

## Events

The flows dispatch audit events your application can listen to with `with_events`. The event types live in `src/event.rs` and are re-exported at the crate root: `Registered`, `LoginSucceeded`, `LoginFailed`, `LoginCodeSent`, `TwoFactorEnabled`, `TwoFactorDisabled`, `RecoveryCodeUsed`, `PasswordUpdated`, and `PasswordResetEvent`. The reset event is named `PasswordReset` in the `event` module; the root re-export renames it so it does not collide with the `PasswordReset` concept class.

`LoginFailed` fires for unknown logins too, with the login as typed and a `throttled` flag, so credential stuffing is visible. `LoginSucceeded` fires on a completed password or login-code login, and on a gated two-factor challenge with `two_factor: true`; the login value on a challenge event is the account name the framework shows in the authenticator app. `TwoFactorEnabled`, `TwoFactorDisabled`, and `RecoveryCodeUsed` fire from the gate's confirm, disable, and challenge/verify paths. No event carries a password, secret, recovery code, login code, or token. `LoginCodeSent` fires only when a code was actually handed to the delivery closure, never for an unknown login or a throttled or cooling-down request. Every event carries the user's id in JSON form, and the login events also carry the normalized login.

The framework dispatches its own auth events as well (`laravel::auth::events`); fortify's are the audit trail for the flows fortify runs, and the two sets are complementary, not duplicates to merge.

## Errors

Every fortify refusal is a `FortifyError` with a status, converted into a framework error by the flows:

| Variant | Status | Meaning |
|---|---|---|
| `RegistrationDisabled` | 403 | Registration is turned off |
| `TwoFactorDisabled` | 403 | Two-factor is turned off: enrollment, challenge, or an enrolled login refused fail-closed |
| `LoginCodeDisabled` | 403 | One-time login codes are turned off |
| `InvalidInput` | 422 | A name, email, or password broke a rule; the message names the rule |
| `RegistrationFailed` | 422 | The account could not be created, duplicate included, in one generic refusal |
| `InvalidCredentials` | 422 | Unknown login, wrong password, and passwordless account, indistinguishably |
| `TooManyAttempts` | 429 | A fortify budget hit: distributed login budget or current-password budget; carries `retry_after_seconds` |
| `InvalidLoginCode` | 422 | The login code did not match; unknown login, no code pending, wrong, expired, and exhausted codes alike |
| `PasswordConfirmationFailed` | 422 | Wrong password, guest, or passwordless account |

Delegated refusals keep the framework's error shape instead: the pair-throttle `429` and the invalid-credentials validation error inside the guard (fortify maps the latter to `InvalidCredentials`), an invalid or throttled two-factor code (`422`/`429` on the `code` field), a missing or expired challenge, and `RequirePassword`'s redirect or `423`. The old `ChallengeExpired`, `InvalidTwoFactorCode`, and `PasswordConfirmationRequired` variants are gone with the code that produced them.

## Configuration

Configuration lives in `src/config.rs` as `FortifyConfig`. The provider discovers it from the environment; applications override it in `src/config/` like any other section. There is no config file to publish. Every limit fails closed: a value outside its safe range fails the boot with a message naming the setting.

| Env var | Default | Description |
|---|---|---|
| `FORTIFY_REGISTRATION_ENABLED` | `true` | Allow new accounts to register |
| `FORTIFY_TWO_FACTOR_ENABLED` | `true` | Allow two-factor enrollment and challenge through the gate. Turning it off refuses logins for enrolled accounts |
| `FORTIFY_LOGIN_MAX_ATTEMPTS` | `5` | Attempts per login and client network before the framework pair throttle refuses (1 to 100); also seeds the distributed budgets |
| `FORTIFY_LOGIN_DECAY_SECONDS` | `60` | Login throttle window, in seconds (1 to 86400) |
| `FORTIFY_PASSWORD_MIN_LENGTH` | `12` | Shortest new password, in characters (8 to 72) |
| `FORTIFY_PASSWORD_REQUIRE_MIXED_CASE` | `false` | Require upper- and lower-case letters |
| `FORTIFY_PASSWORD_REQUIRE_NUMBERS` | `false` | Require a digit |
| `FORTIFY_PASSWORD_REQUIRE_SYMBOLS` | `false` | Require a symbol |
| `FORTIFY_CONFIRMATION_TIMEOUT_SECONDS` | `10800` | How long a password confirmation stays valid, in seconds (1 to 86400), handed to the framework `RequirePassword` middleware |
| `FORTIFY_LOGIN_CODE_ENABLED` | `true` | Allow one-time login codes to be requested and verified. Turning it off also refuses codes already issued |
| `FORTIFY_LOGIN_CODE_EXPIRES_SECONDS` | `600` | How long a login code stays valid, in seconds (60 to 3600) |
| `FORTIFY_LOGIN_CODE_MAX_ATTEMPTS` | `5` | Failed verifications per issued code before it is destroyed (1 to 20) |
| `FORTIFY_LOGIN_CODE_RESEND_SECONDS` | `60` | Resend cooldown per login, in seconds (0 to 3600). A request inside it sends nothing and leaves the issued code valid; `0` allows an immediate resend, which replaces the issued code |

Removed in 0.4.0, and now ignored: `FORTIFY_ISSUER` (the framework issuer is your application name), `FORTIFY_TWO_FACTOR_WINDOW`, `FORTIFY_RECOVERY_CODE_COUNT`, `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS`, and `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` (framework-fixed parameters). Delete them from your environment so nobody tunes a dead knob.

`Fortify::new(config)` builds the entry point directly in tests or when one application runs several configurations, and `fortify.config()` reads the configuration back. `validate()` is the boot check.

## Upgrading from 0.2

0.4.0 is a breaking shrink. (0.3.0 was a prepared, never-published pin-only wave; the last published release is 0.2.0, and the minor bump from there is what signals the break. This release takes the next minor number rather than reusing 0.3.0, so the shrink is never confused with that pin-only preparation.) Upgrade the framework to Laravel Rust 0.7 first, then work through this list. Nothing here is automatic: two-factor enrollment in particular does not carry over.

**Two-factor: re-enrollment is required.** Fortify's old stored form (`StoredTwoFactor`: an encrypted base32 secret plus SHA-256 recovery-code hashes) cannot be converted into framework credentials — there is no public constructor that builds `TwoFactorCredentials` from an existing secret, and hashed recovery codes cannot be unhashed. Every enrolled user must enroll again:

1. Add the framework `two_factor` column and user field, mark the `two_factor_challenge` and `confirm_password` pages, and route enrollment/challenge handlers through `fortify.two_factor()` (the gate) as described above.
2. Before deploying, tell enrolled users their authenticator entry and recovery codes stop working at the upgrade and they will re-enroll on next sign-in. Old recovery codes are dead the moment the new code serves traffic; do not promise they still work.
3. Deploy with the old fortify two-factor column/JSON left in place but unread, or drop it in the same migration — either way, delete the stored secrets and hashes once re-enrollment is done; do not keep dead credential material around.
4. Until a user re-enrolls, their password alone signs them in. If that window is unacceptable for admin accounts, force re-enrollment at first login after the upgrade (route them to the settings page until `has_two_factor()` is true) rather than letting it drift.

**Removed API.** `TwoFactor` (fortify's), `TotpSecret`, `RecoveryCodes`, `StoredTwoFactor`, `Enrollment`, `PendingTwoFactor`, `PENDING_TWO_FACTOR_KEY`, `Authentication::complete_two_factor` / `pending` / `cancel_two_factor`, `require_password_confirmation`, `Confirmation`, `CONFIRMED_KEY`, `PasswordConfirmation::is_confirmed` / `ensure_confirmed` / `forget`, `LoginAttempts::key`, and the `ChallengeExpired`, `InvalidTwoFactorCode`, and `PasswordConfirmationRequired` error variants are gone. `fortify.two_factor()` now returns `TwoFactorGate`.

**Changed signatures.** `Authentication::attempt(&auth, login, password, ip, remember)` — no session, no two-factor loader closure. `LoginCodes::verify(&auth, login, code, ip, remember, find_user)` — no session, no loader. `LoginOutcome::TwoFactorRequired` carries no user. `Authentication::logout(&auth)` — no session. `PasswordConfirmation::confirm(&auth, password)` — no session; route protection is `password_confirmation().require_password()`. `Profile::update(current_email, name, email, closure)` — no session or user; put the email-change route behind `RequirePassword`.

**Behavior changes to plan for.** The pair login throttle is the framework's: it counts every attempt before checking the password and clears on a correct password, where fortify counted failures only. `FORTIFY_LOGIN_MAX_ATTEMPTS` now actually sets that limit (in the pin-only wave the framework's fixed five capped it). A pair-throttle refusal is the framework's `429` validation error, not `FortifyError::TooManyAttempts`. Failed login-code verifications no longer feed the pair throttle. The challenge lasts ten minutes (was five by default) with five attempts per minute per account. Recovery codes are eight, in the framework's `xxxxx-xxxxx` form, stored inside the encrypted column and readable through `recovery_codes()` — audit any page or log that might now render them. The authenticator issuer is your application name, not `FORTIFY_ISSUER`, so re-enrolled entries show under the app name. Password confirmation freshness is the framework's session state, cleared on login; a confirmation made before the upgrade does not carry over, so users confirm once more after deploying.

**E-store login/2FA notes.** For the rupirate e-store application specifically: its login handler drops the session argument and the stored-enrollment loader closure and matches the unit `TwoFactorRequired` variant, redirecting to its challenge page; the challenge handler takes the framework `TwoFactor<User>` extractor and completes through the gate, and the store must mark that handler `#[laravel::auth::page(two_factor_challenge)]` and add the confirm-password page. The admin/customer user model gains the nullable `two_factor` text column and the `Option<Encrypted<TwoFactorCredentials>>` field; the old fortify enrollment storage on the user record is deleted after re-enrollment. Any store admin already enrolled under fortify 0.2 must re-enroll before their second factor protects the admin panel again, and their old recovery codes will not work — schedule that with the deploy, not after it. Login-code, registration, reset, and verification handlers keep their shape apart from the dropped session/loader arguments on login-code verify. Settings routes that used `require_password_confirmation` move to `fortify.password_confirmation().require_password()`, and the profile email-change route gains that middleware if it relied on the old in-handler check.

## API Reference

### Fortify

| Method | What it does |
|---|---|
| `Fortify::new(config)` | Build from configuration |
| `config()` | The configuration every concept runs under |
| `registration()` | `RegisteredUsers`: `prepare`, `register` |
| `authentication()` | `Authentication`: `attempt`, `logout`, `attempts` |
| `login_attempts()` | `LoginAttempts`: `ensure_allowed`, `record_failure`, `clear`, `account_key`, `ip_key`, `pair_limit` |
| `login_codes()` | `LoginCodes`: `request`, `verify`, `key` |
| `password_reset()` | `PasswordReset`: `request`, `reset` |
| `verification()` | `Verification`: `resend`, `verify` |
| `two_factor()` | `TwoFactorGate`: `ensure_enabled`, `enable`, `pending`, `confirm`, `challenge`, `verify`, `regenerate_recovery_codes`, `disable` |
| `password_confirmation()` | `PasswordConfirmation`: `confirm`, `require_password` |
| `profile()` | `Profile`: `prepare`, `update`, `update_password` |
| `password_policy()` | `PasswordPolicy`: `validate`, `validate_confirmed`, `min_length_value` |

### Concept Classes

| Type | What it carries |
|---|---|
| `RegistrationInput` | `name`, `email`, `password`, `password_confirmation` as submitted |
| `PreparedRegistration` | Normalized `name` and `email`, and the `password_hash` to store |
| `CreateUserError` | `Duplicate` or `Failed`, both one generic refusal to the visitor |
| `LoginOutcome<U>` | `Authenticated(user)` or `TwoFactorRequired` |
| `LoginCode` | A freshly issued code for the delivery closure; read it with `expose()`, `Debug` is redacted |
| `PreparedProfile` | Normalized `name` and `email`, and `email_changed` |
| `TwoFactorGate` | The fail-closed toggle and audit events over `laravel::auth::TwoFactor` |
| `PasswordConfirmation` | The shared current-password budget and the configured `RequirePassword` middleware |

Framework types you now use directly: `laravel::auth::TwoFactor`, `PendingTwoFactor`, `TwoFactorCredentials`, `TwoFactorUpdate`, `RequirePassword`, and `Auth::confirm_password`.

## Limitations

- Headless by design: no routes, views, or user table. Your handlers own URLs and responses, and your closures own storage. The framework two-factor column, challenge page, and confirmation page are yours to add.
- The two-factor toggle holds only if enrollment and challenge handlers go through the gate. Calling the framework extractor directly bypasses it.
- Profile email change is protected by route middleware, not an in-handler check. An email-change route without `RequirePassword` is unprotected; fortify cannot check framework confirmation freshness inside a handler.
- Throttling and issued login codes count and live through the framework cache, so the cache store must be shared across servers in production. Clearing the cache deletes every outstanding login code and resets the distributed budgets.
- Login code delivery is yours: the package hands the code to your closure and never sends mail or SMS itself, and it cannot check that the address or number your closure delivers to belongs to the account. Deliver only to contact details already on the account record, and queue the delivery.
- The login identifier is the email address, normalized to lower case. A username login works through `Authentication` with the username as typed, but registration and reset are email-shaped.
- No passkeys, social login, or API tokens. The framework covers social login and personal access tokens, and rupirate-passport covers OAuth tokens.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/LICENSE).
