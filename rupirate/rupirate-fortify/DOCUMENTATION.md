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
  - [Enrollment](#enrollment)
  - [The Login Challenge](#the-login-challenge)
  - [Recovery Codes](#recovery-codes)
  - [Storing the Enrollment](#storing-the-enrollment)
- [Password Reset](#password-reset)
- [Email Verification](#email-verification)
- [Password Confirmation](#password-confirmation)
- [Profile and Password Update](#profile-and-password-update)
- [Password Policy](#password-policy)
- [Events](#events)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Fortify](#fortify)
  - [Concept Classes](#concept-classes)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-fortify` is the authentication flows layer for Laravel Rust. The framework provides the session guard, bcrypt hashing, password reset tokens, signed verification links, rate limiting, and encryption. Fortify builds registration, throttled login, one-time login codes, password confirmation, profile update, and two-factor authentication on those primitives, one concept class per flow.

The entry point is `Fortify` in `src/fortify.rs`, with one accessor per concept: `registration()`, `authentication()`, `login_attempts()`, `login_codes()`, `password_reset()`, `verification()`, `two_factor()`, `password_confirmation()`, `profile()`, and `password_policy()`. Each concept lives in its own file, named in its section below.

This guide uses one example throughout: an application whose user is Ada, `ada@example.com`, with a `Users` provider registered as the session guard and handlers under `/register`, `/login`, and `/settings`. Fortify is headless: it ships no routes, views, migrations, or user table. Your handlers own the URLs and responses, and your closures own storage. The examples write handlers generically over your user type `U`, so the storage closure and the guard are the only application-specific pieces.

**Note:** Fortify composes with the token packages instead of competing with them. Fortify logs the browser session in; rupirate-sanctum and rupirate-passport issue API tokens for the same account.

Examples use the facade paths (`rupirate::fortify::`). If you installed the crate directly, swap the prefix for `rupirate_fortify::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["fortify"] }
```

```bash
# Or with cargo:
cargo add rupirate --features fortify
```

Or install the crate directly:

```toml
[dependencies]
rupirate-fortify = "0.2.0"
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

The provider discovers the `FORTIFY_*` configuration and registers one `Fortify` for handlers to inject. A bad setting fails the boot with a clear message. There is nothing to migrate. Two-factor storage is a value your application persists on the user record, described under Two-Factor Authentication.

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

Refusals are `FortifyError` values with an HTTP status, defined in `src/error.rs`. The flows return them already converted into framework errors, so `?` in a handler carries the right status. Messages are generic by design, as each section describes: a refusal never confirms whether an account exists.

The full loop for Ada is: register, verify her email, log in with the throttle in front of the guard or with a one-time code delivered to her mailbox, enroll two-factor behind a password confirmation, and answer the challenge at the next login. The sections below cover each step.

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
    auth.login(&user).await?;
    Ok(())
}
```

`RegistrationInput` carries `name`, `email`, `password`, and `password_confirmation` as submitted. `PreparedRegistration` carries the normalized `name` and `email` and the `password_hash` to store. Your closure inserts the row and returns `CreateUserError::Duplicate` for a taken email or `CreateUserError::Failed` for any other storage failure, logging the real cause itself first.

A duplicate email and any other storage failure produce the same generic refusal, so the response does not confirm the email is taken. If you prefer an explicit uniqueness message, check uniqueness in your handler before calling `register`. Set `FORTIFY_REGISTRATION_ENABLED=false` to close sign-ups without removing routes; existing users still log in.

`prepare(&form)` validates and hashes without storing, when your handler needs the prepared value before it decides. After registering, send a verification link when your application requires one, as described under Email Verification.

## Login and Throttling

Login lives in `src/login.rs` as `Authentication` and `LoginAttempts`. Credential checking, timing equalization, session regeneration, and remember cookies are the framework guard's. Fortify adds the throttle, the generic refusal, the audit events, and the two-factor challenge in front of the actual login.

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use laravel::session::Session;
use rupirate::fortify::{Fortify, LoginOutcome, StoredTwoFactor};
use std::future::Future;

async fn login<U, F, Fut>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    session: Session,
    email: &str,
    password: &Password,
    ip: &str,
    load_two_factor: F,
) -> laravel::Result<bool>
where
    U: Authenticatable,
    F: FnOnce(&U) -> Fut,
    Fut: Future<Output = laravel::Result<Option<StoredTwoFactor>>>,
{
    let outcome = fortify
        .authentication()
        .attempt(&auth, &session, email, password, ip, false, load_two_factor)
        .await?;
    match outcome {
        // Logged in. Redirect Ada home.
        LoginOutcome::Authenticated(_user) => Ok(true),
        // Password correct, challenge pending. Nobody is logged in
        // yet; redirect to the two-factor challenge page.
        LoginOutcome::TwoFactorRequired { user: _user } => Ok(false),
    }
}
```

The closure loads the account's stored two-factor enrollment, or `None`. When it is confirmed, nobody is logged in yet and the outcome asks for the challenge. When two-factor is disabled in configuration but the account has a confirmed enrollment, the login is refused: a config flip never silently drops the second factor.

Failed attempts count per normalized login and client address through the framework rate limiter, so counts are shared across servers through the cache. The limit applies identically to logins that exist and logins that do not, and the refusal for an unknown login, a wrong password, and a passwordless account is the same `422`. A throttled attempt is refused with `429` before bcrypt runs. A successful login clears the count.

`fortify.login_attempts()` exposes the throttle on its own for a custom login handler, with `ensure_allowed`, `record_failure`, and `clear`. The cache key is a hash, so the cache never stores email addresses.

**Note:** `Authentication::attempt` is the only supported credential-check entry point. Since Laravel Rust 0.5, the framework's `Auth::validate` also works on stateless routes without a session — calling it directly (for example to mint an API token) bypasses fortify's throttle, two-factor gate, login codes, and audit events. Do not build a credential endpoint on bare `validate`; route it through `attempt` (and the two-factor challenge) first. Throttle keys group IPv6 addresses by /64 network, matching the framework's rate limits, so pass `request.ip()` — never a forwarded-for header value.

### Logging Out

Logout goes through the guard, which invalidates the session and rotates the remember token. Any pending two-factor challenge is dropped with it:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::session::Session;
use rupirate::fortify::Fortify;

async fn logout<U: Authenticatable>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    session: Session,
) -> laravel::Result<()> {
    fortify.authentication().logout(&auth, &session).await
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

The answer is always the same message, `LOGIN_CODE_SENT`, whether or not the login has an account. An unknown login, a malformed login, a throttled request, and a request inside the resend cooldown all send nothing and answer that message. Requests are throttled to five an hour per login and address, and a second request inside the cooldown, one minute by default, leaves the issued code valid instead of sending another. A request after the cooldown issues a fresh code, and the previous code stops working.

**Note:** Queue the delivery, as the framework queues reset mail. A delivery closure that waits on a mail or SMS provider makes the response wait too, and its timing then says whether the account exists. If delivery fails, the issued code is deleted and the error is returned, so Ada can ask again right away instead of waiting out the cooldown for a code that never arrived.

The plaintext code exists only in the `LoginCode` your closure receives. Its `Debug` form is redacted and it has no `Display`, so it cannot leak into a log line by accident. Put `code.expose()` in the message, tell Ada it expires in ten minutes by default, and forget it.

### Logging In with a Code

Verification takes the same finder closure, plus the two-factor loader the password login takes, and answers the same `LoginOutcome`:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::session::Session;
use rupirate::fortify::{Fortify, LoginOutcome, StoredTwoFactor};
use std::future::Future;

async fn verify_code<U, Find, FindFut, Two, TwoFut>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    session: Session,
    code: &str,
    ip: &str,
    find_user: Find,
    load_two_factor: Two,
) -> laravel::Result<bool>
where
    U: Authenticatable,
    Find: FnOnce(String) -> FindFut,
    FindFut: Future<Output = laravel::Result<Option<U>>>,
    Two: FnOnce(&U) -> TwoFut,
    TwoFut: Future<Output = laravel::Result<Option<StoredTwoFactor>>>,
{
    let outcome = fortify
        .login_codes()
        .verify(
            &auth,
            &session,
            "ada@example.com",
            code,
            ip,
            false,
            find_user,
            load_two_factor,
        )
        .await?;
    match outcome {
        // Logged in. Redirect Ada home.
        LoginOutcome::Authenticated(_user) => Ok(true),
        // Code correct, challenge pending. Nobody is logged in
        // yet; redirect to the two-factor challenge page.
        LoginOutcome::TwoFactorRequired { user: _user } => Ok(false),
    }
}
```

A code proves Ada holds the mailbox or phone, so it does not replace the second factor. An account with confirmed two-factor authentication stops at the same challenge a password login stops at, completed with `complete_two_factor` as described under Two-Factor Authentication. When two-factor is disabled in configuration but the account has a confirmed enrollment, the login is refused outright, and the code is already spent.

Spaces and hyphens in the typed code are ignored, so `123 456` works. The code is spent before the session login, so it never works twice, and the framework guard regenerates the session ID as it does for a password login. The `remember` argument sets a remember cookie on the completed login, exactly as in `Authentication::attempt`.

### How Codes Are Protected

Issued codes live in the framework cache's default store, as password reset tokens do, under a hashed key that never contains the login. The code itself is never stored. A six-digit code has only a million possibilities, so a fast hash could be enumerated offline from a leaked cache entry in seconds; the stored form is a bcrypt hash, through the framework's password hashing, over the code bound to the login it was issued for. Enumerating it costs a bcrypt per guess, and a code issued for one login never verifies for another. The entry also names the account it was issued to, so a code sent to a previous owner of an email address cannot log in a new account that registered the same address.

A code expires after ten minutes by default and is destroyed after five failed verifications, and wrong guesses never extend its life. Failed verifications count against the same login throttle as failed passwords, per login and address, and a successful login clears it, so guessing codes is never a weaker way in than guessing passwords. Issuing, spending attempts on, and spending a code are serialized per login through a cache lock, so parallel guesses cannot multiply the attempt budget and two verifications of the same code cannot both succeed.

Every verification refusal is the same `422`: unknown login, no code pending, wrong code, expired code, and exhausted code are indistinguishable, and each costs the same bcrypt work. Set `FORTIFY_LOGIN_CODE_ENABLED=false` to turn the flow off; requests refuse, and codes issued before the flip refuse too.

## Two-Factor Authentication

Two-factor lives in `src/two_factor.rs` as `TwoFactor`, `TotpSecret`, `RecoveryCodes`, and `StoredTwoFactor`. Codes are RFC 6238 TOTP: SHA-1, six digits, 30-second steps, one step of clock drift either side by default.

### Enrollment

Enrollment is three steps. Begin it behind a password confirmation, persist the stored form, and show the URI and recovery codes once:

```rust
use laravel::container::Inject;
use rupirate::fortify::{Enrollment, Fortify};

async fn begin_enrollment(fortify: Inject<Fortify>) -> laravel::Result<Enrollment> {
    let enrollment = fortify.two_factor().begin("ada@example.com")?;
    // Persist enrollment.stored on Ada's record, render
    // enrollment.otpauth_uri as a QR code, and list
    // enrollment.recovery_codes for her to save. Show them once.
    assert_eq!(enrollment.recovery_codes.len(), 8);
    assert!(!enrollment.stored.confirmed);
    Ok(enrollment)
}
```

The secret inside the stored form is encrypted with the application key. Recovery codes are stored as SHA-256 hashes. The plaintext secret exists only inside the URI, and the plaintext recovery codes only in the enrollment value.

Confirm with a code from Ada's authenticator before the account counts as protected, and persist the returned form:

```rust
use laravel::auth::Authenticatable;
use laravel::container::Inject;
use rupirate::fortify::{Fortify, StoredTwoFactor};

async fn confirm_enrollment<U: Authenticatable>(
    fortify: Inject<Fortify>,
    user: &U,
    stored: &StoredTwoFactor,
    code: &str,
) -> laravel::Result<StoredTwoFactor> {
    let confirmed = fortify.two_factor().confirm(user, stored, code).await?;
    assert!(confirmed.confirmed);
    // Persist `confirmed` on Ada's record.
    Ok(confirmed)
}
```

An unconfirmed enrollment never challenges a login and its recovery codes cannot be spent, so a half-finished enrollment never locks anyone out. The confirming code's counter is recorded, so the same code cannot immediately be replayed as a login.

### The Login Challenge

At login, the challenge accepts a TOTP code or a recovery code. Persist the returned stored form, which records the spent recovery code or the new replay counter:

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::session::Session;
use rupirate::fortify::{Fortify, StoredTwoFactor};

async fn complete_challenge<U: Authenticatable>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    session: Session,
    user: &U,
    stored: &StoredTwoFactor,
    code: &str,
) -> laravel::Result<StoredTwoFactor> {
    let updated = fortify
        .authentication()
        .complete_two_factor(&auth, &session, user, stored, code)
        .await?;
    // Persist `updated` before responding.
    Ok(updated)
}
```

A TOTP code that was already accepted is refused even inside its validity window. The pending login expires after five minutes by default and is destroyed after five failed challenge attempts, so Ada starts again with her password. Offering a different account than the pending login names counts as a failed attempt. `authentication().pending(&session)` reads the pending state, and `cancel_two_factor(&session)` abandons it.

**Warning:** Persist the updated stored form after every successful challenge before responding. If persisting fails, log the user back out rather than leaving a spent recovery code spendable or a TOTP code replayable.

### Recovery Codes

Regenerate recovery codes behind a password confirmation. Every old code stops working:

```rust
use laravel::container::Inject;
use rupirate::fortify::{Fortify, StoredTwoFactor};

async fn regenerate_codes(
    fortify: Inject<Fortify>,
    stored: &StoredTwoFactor,
) -> laravel::Result<Vec<String>> {
    let (codes, updated) = fortify
        .two_factor()
        .regenerate_recovery_codes(stored)
        .map_err(|error| error.into_laravel_error())?;
    // Persist `updated`, show `codes` once.
    let _ = updated;
    Ok(codes)
}
```

To disable two-factor, confirm the password, delete the stored enrollment, and record the audit event with `fortify.two_factor().disabled(&user).await`.

### Storing the Enrollment

Store the enrollment as columns or as one JSON value. `StoredTwoFactor` carries `encrypted_secret`, `recovery_hashes`, `confirmed`, and `last_counter`:

```rust
use rupirate::fortify::StoredTwoFactor;

fn round_trip(stored: &StoredTwoFactor) -> laravel::Result<()> {
    let json = stored.to_json()?;
    let back = StoredTwoFactor::from_json(&json)?;
    assert_eq!(&back, stored);
    Ok(())
}
```

Malformed stored data is an error, never a silent "not enrolled", so corruption cannot drop the second factor.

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

The answer is always the same message, `RESET_LINK_SENT`, whether or not the email has an account, and a malformed address gets the same answer with no mail sent. Requests are throttled per email and address on top of the framework per-account resend window. A throttled request sends nothing and answers the same message.

Completion checks the password policy before the single-use token is consumed, so a weak password never burns the link:

```rust
use laravel::auth::{Authenticatable, Passwords};
use laravel::container::Inject;
use rupirate::fortify::Fortify;

async fn complete_reset<U: Authenticatable>(
    fortify: Inject<Fortify>,
    passwords: Passwords<U>,
    token: &str,
    new_password: &str,
) -> laravel::Result<U> {
    fortify
        .password_reset()
        .reset(&passwords, "ada@example.com", token, new_password, new_password)
        .await
}
```

The framework verifies the token, stores the new hash, deletes the token, and logs the user's other sessions out. Decide in your handler whether to log Ada in. When the account has two-factor authentication, run the challenge instead of logging straight in.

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

Resends are throttled per account and address. A throttled resend, and a resend for an already verified user, answer the same message, `VERIFICATION_LINK_SENT`, and send nothing.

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

## Password Confirmation

Password confirmation lives in `src/password_confirmation.rs` as `PasswordConfirmation`. Confirm before a sensitive action, then check freshness in the handler, on the route, or both.

```rust
use laravel::auth::{Auth, Authenticatable};
use laravel::container::Inject;
use laravel::hash::Password;
use laravel::session::Session;
use rupirate::fortify::Fortify;

async fn confirm_password<U: Authenticatable>(
    fortify: Inject<Fortify>,
    auth: Auth<U>,
    session: Session,
    password: &Password,
    user: &U,
) -> laravel::Result<()> {
    fortify
        .password_confirmation()
        .confirm(&auth, &session, password)
        .await?;
    // At the top of the sensitive handler:
    fortify
        .password_confirmation()
        .ensure_confirmed(&session, user)?;
    Ok(())
}
```

Attach the route middleware as well, behind your authentication middleware:

```rust
use laravel::routing::Router;
use rupirate::fortify::require_password_confirmation;

async fn disable_two_factor() -> laravel::Result<()> {
    // Delete Ada's stored enrollment and record the audit event.
    Ok(())
}

fn routes(route: &mut Router) {
    route
        .post("/two-factor/disable", disable_two_factor)
        .middleware(require_password_confirmation);
}
```

The confirmation is bound to the account that confirmed and expires after three hours by default. `ensure_confirmed` in the handler is the check that binds it to the logged-in user; the middleware checks freshness for the route. A guest, a passwordless account, and a wrong password get the same refusal. `is_confirmed(&session, &user)` is the boolean form, and `forget(&session)` drops a confirmation after the action it was given for.

## Profile and Password Update

Profile update lives in `src/profile.rs` as `Profile`. A name-only change needs no confirmation. An email change is an account-recovery change and always requires a fresh password confirmation, and the prepared result tells you to clear the verified timestamp and send a new verification link.

```rust
use laravel::auth::Authenticatable;
use laravel::container::Inject;
use laravel::session::Session;
use rupirate::fortify::{Fortify, PreparedProfile};
use std::future::Future;

async fn update_profile<U, F, Fut>(
    fortify: Inject<Fortify>,
    session: Session,
    user: &U,
    apply: F,
) -> laravel::Result<bool>
where
    U: Authenticatable,
    F: FnOnce(PreparedProfile) -> Fut,
    Fut: Future<Output = laravel::Result<()>>,
{
    let prepared = fortify
        .profile()
        .update(&session, user, "ada@example.com", "Ada Lovelace", "ada@new.example.com", apply)
        .await?;
    if prepared.email_changed {
        // Clear email_verified_at, then resend verification.
    }
    Ok(prepared.email_changed)
}
```

Your closure applies `prepared.name` and `prepared.email` to the record. `prepare(current_email, name, email)` validates without applying, when your handler needs the prepared value first.

Password update checks the current password, applies the policy, refuses reusing the current password, and lets the framework guard rotate the session and end other sessions:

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

The policy lives in `src/password_policy.rs` as `PasswordPolicy`. Registration, reset, and password update enforce the same rules, so no flow is a weaker way in than another.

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

`LoginFailed` fires for unknown logins too, with the login as typed and a `throttled` flag, so credential stuffing is visible. No event carries a password, secret, recovery code, login code, or token. `LoginCodeSent` fires only when a code was actually handed to the delivery closure, never for an unknown login or a throttled or cooling-down request. Every event carries the user's id in JSON form, and the login events also carry the normalized login.

## Errors

Every refusal is a `FortifyError` with a status, converted into a framework error by the flows:

| Variant | Status | Meaning |
|---|---|---|
| `RegistrationDisabled` | 403 | Registration is turned off |
| `TwoFactorDisabled` | 403 | Two-factor is turned off, or the enrollment is unconfirmed where a confirmed one is required |
| `LoginCodeDisabled` | 403 | One-time login codes are turned off |
| `InvalidInput` | 422 | A name, email, or password broke a rule; the message names the rule |
| `RegistrationFailed` | 422 | The account could not be created, duplicate included, in one generic refusal |
| `InvalidCredentials` | 422 | Unknown login, wrong password, and passwordless account, indistinguishably |
| `TooManyAttempts` | 429 | Login throttle hit, by failed passwords or failed login codes; carries `retry_after_seconds` |
| `ChallengeExpired` | 403 | No two-factor challenge is pending, or it expired or ran out of attempts |
| `InvalidTwoFactorCode` | 422 | The TOTP or recovery code did not match |
| `InvalidLoginCode` | 422 | The login code did not match; unknown login, no code pending, wrong, expired, and exhausted codes alike |
| `PasswordConfirmationFailed` | 422 | Wrong password, guest, or passwordless account |
| `PasswordConfirmationRequired` | 403 | A sensitive action needs a fresh confirmation |

## Configuration

Configuration lives in `src/config.rs` as `FortifyConfig`. The provider discovers it from the environment; applications override it in `src/config/` like any other section. There is no config file to publish. Every limit fails closed: a value outside its safe range fails the boot with a message naming the setting.

| Env var | Default | Description |
|---|---|---|
| `FORTIFY_REGISTRATION_ENABLED` | `true` | Allow new accounts to register |
| `FORTIFY_TWO_FACTOR_ENABLED` | `true` | Allow two-factor enrollment and challenge. Turning it off refuses logins for enrolled accounts |
| `FORTIFY_ISSUER` | _(empty)_ | Name authenticator apps show; empty uses `Fortify`. At most 128 bytes, no control characters |
| `FORTIFY_LOGIN_MAX_ATTEMPTS` | `5` | Failed logins per login and address before refusal (1 to 100) |
| `FORTIFY_LOGIN_DECAY_SECONDS` | `60` | Login throttle window, in seconds (1 to 86400) |
| `FORTIFY_PASSWORD_MIN_LENGTH` | `12` | Shortest new password, in characters (8 to 72) |
| `FORTIFY_PASSWORD_REQUIRE_MIXED_CASE` | `false` | Require upper- and lower-case letters |
| `FORTIFY_PASSWORD_REQUIRE_NUMBERS` | `false` | Require a digit |
| `FORTIFY_PASSWORD_REQUIRE_SYMBOLS` | `false` | Require a symbol |
| `FORTIFY_CONFIRMATION_TIMEOUT_SECONDS` | `10800` | How long a password confirmation stays valid, in seconds (1 to 86400) |
| `FORTIFY_TWO_FACTOR_WINDOW` | `1` | TOTP steps of clock drift allowed either side (0, 1, or 2) |
| `FORTIFY_RECOVERY_CODE_COUNT` | `8` | Recovery codes issued per enrollment (4 to 32) |
| `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS` | `5` | Challenge attempts before the pending login is destroyed (1 to 20) |
| `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` | `300` | How long a pending two-factor login stays valid, in seconds (30 to 3600) |
| `FORTIFY_LOGIN_CODE_ENABLED` | `true` | Allow one-time login codes to be requested and verified. Turning it off also refuses codes already issued |
| `FORTIFY_LOGIN_CODE_EXPIRES_SECONDS` | `600` | How long a login code stays valid, in seconds (60 to 3600) |
| `FORTIFY_LOGIN_CODE_MAX_ATTEMPTS` | `5` | Failed verifications per issued code before it is destroyed (1 to 20) |
| `FORTIFY_LOGIN_CODE_RESEND_SECONDS` | `60` | Resend cooldown per login, in seconds (0 to 3600). A request inside it sends nothing and leaves the issued code valid; `0` allows an immediate resend, which replaces the issued code |

`Fortify::new(config)` builds the entry point directly in tests or when one application runs several configurations, and `fortify.config()` reads the configuration back. `FortifyConfig::issuer_name()` resolves the issuer default, and `validate()` is the boot check.

## API Reference

### Fortify

| Method | What it does |
|---|---|
| `Fortify::new(config)` | Build from configuration |
| `config()` | The configuration every concept runs under |
| `registration()` | `RegisteredUsers`: `prepare`, `register` |
| `authentication()` | `Authentication`: `attempt`, `complete_two_factor`, `pending`, `cancel_two_factor`, `logout`, `attempts` |
| `login_attempts()` | `LoginAttempts`: `ensure_allowed`, `record_failure`, `clear`, `key` |
| `login_codes()` | `LoginCodes`: `request`, `verify`, `key` |
| `password_reset()` | `PasswordReset`: `request`, `reset` |
| `verification()` | `Verification`: `resend`, `verify` |
| `two_factor()` | `TwoFactor`: `begin`, `confirm`, `verify_totp`, `spend_recovery_code`, `regenerate_recovery_codes`, `disabled` |
| `password_confirmation()` | `PasswordConfirmation`: `confirm`, `is_confirmed`, `ensure_confirmed`, `forget` |
| `profile()` | `Profile`: `prepare`, `update`, `update_password` |
| `password_policy()` | `PasswordPolicy`: `validate`, `validate_confirmed`, `min_length_value` |

### Concept Classes

| Type | What it carries |
|---|---|
| `RegistrationInput` | `name`, `email`, `password`, `password_confirmation` as submitted |
| `PreparedRegistration` | Normalized `name` and `email`, and the `password_hash` to store |
| `CreateUserError` | `Duplicate` or `Failed`, both one generic refusal to the visitor |
| `LoginOutcome<U>` | `Authenticated(user)` or `TwoFactorRequired { user }` |
| `PendingTwoFactor` | `user_id`, `login`, `remember`, `expires_at`, `attempts_left` |
| `LoginCode` | A freshly issued code for the delivery closure; read it with `expose()`, `Debug` is redacted |
| `Enrollment` | `otpauth_uri`, plaintext `recovery_codes`, and the `stored` form to persist |
| `StoredTwoFactor` | `encrypted_secret`, `recovery_hashes`, `confirmed`, `last_counter`, plus `to_json` / `from_json` |
| `PreparedProfile` | Normalized `name` and `email`, and `email_changed` |
| `Confirmation` | `user_id` and `confirmed_at`, as stored in the session |
| `TotpSecret` | `generate`, `parse`, `expose`, `code_at`, `code_at_counter`, `verify`, `otpauth_uri` |
| `RecoveryCodes` | `generate`, `hash`, `hash_all`, `spend` |

## Limitations

- Headless by design: no routes, views, or user table. Your handlers own URLs and responses, and your closures own storage.
- Two-factor storage is yours to persist, including the updated form after every challenge.
- Login and request throttling count through the framework cache, so the cache store must be shared across servers in production. Issued login codes live in the same store, hashed, so the `discard` store cannot hold them and clearing the cache deletes every outstanding code.
- Login code delivery is yours: the package hands the code to your closure and never sends mail or SMS itself, and it cannot check that the address or number your closure delivers to belongs to the account. Deliver only to contact details already on the account record, and queue the delivery.
- The login identifier is the email address, normalized to lower case. A username login works through `Authentication` with the username as typed, but registration and reset are email-shaped.
- No passkeys, social login, or API tokens. The framework covers social login, and rupirate-sanctum and rupirate-passport cover tokens.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/LICENSE).
