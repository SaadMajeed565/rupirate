# rupirate-fortify Documentation

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Registration](#registration)
- [Login and Throttling](#login-and-throttling)
- [Two-Factor Authentication](#two-factor-authentication)
- [Password Reset](#password-reset)
- [Email Verification](#email-verification)
- [Password Confirmation](#password-confirmation)
- [Profile and Password Update](#profile-and-password-update)
- [Password Policy](#password-policy)
- [Events](#events)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Fortify is the authentication flows layer for Laravel Rust. The framework provides the session guard, bcrypt hashing, password reset tokens, signed verification links, rate limiting, and encryption. Fortify builds registration, throttled login, password confirmation, profile update, and two-factor authentication on those primitives, one concept class per flow.

The running example is an application with a `User` model, a `Users` provider registered as the session guard, and handlers under `/register`, `/login`, and `/settings`. Fortify is headless: it ships no routes, views, migrations, or user table. Your handlers own the URLs and responses, and your closures own storage.

> [!NOTE]
> Fortify composes with the token packages instead of competing with them. Fortify logs the browser session in; rupirate-sanctum and rupirate-passport issue API tokens for the same account.

## Installation

```toml
# Recommended - quick setup through the rupirate facade:
rupirate = { version = "0.4", features = ["fortify"] }
```

Examples use the facade paths (`rupirate::fortify::`). If you installed the crate directly with `rupirate-fortify = "0.1.0"`, use `rupirate_fortify::` instead.

Register the provider and your session guard:

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(rupirate::fortify::FortifyServiceProvider);
    })
    .with_auth(|auth, _| {
        auth.session::<Users>();
    })
```

There is nothing to migrate. Two-factor storage is a value your application persists on the user record, described under [Two-Factor Authentication](#two-factor-authentication).

## Getting Started

Resolve `Fortify` from the container and take the concept you need. Each concept is its own type: `registration()`, `authentication()`, `password_reset()`, `verification()`, `two_factor()`, `password_confirmation()`, `profile()`, and `password_policy()`.

```rust
use laravel::container::Inject;
use rupirate::fortify::Fortify;

async fn handler(fortify: Inject<Fortify>) -> laravel::Result<()> {
    let policy = fortify.password_policy();
    policy.validate("correct horse battery", Some("ada@example.com"), None)?;
    Ok(())
}
```

Refusals are `FortifyError` values with an HTTP status, converted into framework errors automatically when you return them with `?`. Messages are generic by design, as each section describes.

## Registration

`src/registration.rs` holds `RegisteredUsers`. It normalizes the name and email, checks the password policy and confirmation, and hashes the password with the framework bcrypt. Your closure stores the prepared registration and returns the new user.

```rust
let user = fortify
    .registration()
    .register(&form, |prepared| async move {
        User::create(prepared)
            .await
            .map_err(|_| CreateUserError::Duplicate)
    })
    .await?;
auth.login(&user).await?;
```

A duplicate email and any other storage failure produce the same generic refusal, so the response does not confirm the email is taken. If you prefer an explicit uniqueness message, check uniqueness in your handler before calling `register`. Set `FORTIFY_REGISTRATION_ENABLED=false` to close sign-ups without removing routes.

After registering, send a verification link when your application requires one, as described under [Email Verification](#email-verification).

## Login and Throttling

`src/login.rs` holds `Authentication` and `LoginAttempts`. Credential checking, timing equalization, session regeneration, and remember cookies are the framework guard's. Fortify adds the throttle, the generic refusal, the audit events, and the two-factor challenge.

```rust
let outcome = fortify
    .authentication()
    .attempt(&auth, &session, &form.email, &form.password, &ip, form.remember,
        |user| async move { Ok(user.two_factor.clone()) })
    .await?;

match outcome {
    LoginOutcome::Authenticated(user) => redirect_home(user),
    LoginOutcome::TwoFactorRequired { .. } => redirect_challenge(),
}
```

The closure loads the account's stored two-factor enrollment, or `None`. When it is confirmed, nobody is logged in yet and the outcome asks for the challenge. When two-factor is disabled in configuration but the account has a confirmed enrollment, the login is refused: a config flip never silently drops the second factor.

Failed attempts count per normalized login and client address through the framework rate limiter, so counts are shared across servers through the cache. The limit applies identically to logins that exist and logins that do not, and the refusal for an unknown login, a wrong password, and a passwordless account is the same `422`. A throttled attempt is refused with `429` before bcrypt runs. A successful login clears the count.

`fortify.login_attempts()` exposes the throttle on its own for a custom login handler, with `ensure_allowed`, `record_failure`, and `clear`. The cache key is a hash, so the cache never stores email addresses.

Logout goes through the guard, which invalidates the session and rotates the remember token:

```rust
fortify.authentication().logout(&auth, &session).await?;
```

## Two-Factor Authentication

`src/two_factor.rs` holds `TwoFactor`, `TotpSecret`, `RecoveryCodes`, and `StoredTwoFactor`. Codes are RFC 6238 TOTP: SHA-1, six digits, 30-second steps, one step of clock drift either side by default.

Enrollment is three steps. Begin it behind a password confirmation, persist the stored form, and show the URI and recovery codes once:

```rust
let enrollment = fortify.two_factor().begin(&user.email)?;
user.store_two_factor(&enrollment.stored).await?;
// Render enrollment.otpauth_uri as a QR code and list
// enrollment.recovery_codes for the user to save.
```

The secret inside the stored form is encrypted with the application key. Recovery codes are stored as SHA-256 hashes. The plaintext secret exists only inside the URI, and the plaintext recovery codes only in the enrollment value.

Confirm with a code from the user's authenticator before the account counts as protected:

```rust
let confirmed = fortify.two_factor().confirm(&user, &stored, &form.code).await?;
user.store_two_factor(&confirmed).await?;
```

An unconfirmed enrollment never challenges a login and its recovery codes cannot be spent, so a half-finished enrollment never locks anyone out.

At login, the challenge accepts a TOTP code or a recovery code. Persist the returned stored form, which records the spent recovery code or the new replay counter:

```rust
let updated = fortify
    .authentication()
    .complete_two_factor(&auth, &session, &user, &stored, &form.code)
    .await?;
user.store_two_factor(&updated).await?;
```

A TOTP code that was already accepted is refused even inside its validity window. The pending login expires after five minutes by default and is destroyed after five failed challenge attempts, so the user starts again with their password. Offering a different account than the pending login names counts as a failed attempt.

Regenerate recovery codes behind a password confirmation. Every old code stops working:

```rust
let (codes, stored) = fortify.two_factor().regenerate_recovery_codes(&stored)?;
user.store_two_factor(&stored).await?;
```

To disable two-factor, confirm the password, delete the stored enrollment, and record the audit event with `fortify.two_factor().disabled(&user).await`.

> [!WARNING]
> Persist the updated stored form after every successful challenge before responding. If persisting fails, log the user back out rather than leaving a spent recovery code spendable or a TOTP code replayable.

Store the enrollment as columns or as one JSON value with `StoredTwoFactor::to_json` and `from_json`. Malformed stored data is an error, never a silent "not enrolled", so corruption cannot drop the second factor.

## Password Reset

`src/password_reset.rs` holds `PasswordReset`, on the framework `Passwords` primitive. Mark your reset page handler with `#[laravel::auth::page(reset_password)]` as the framework requires. The reset and verification emails render through the framework view engine, so the application needs one registered, such as the framework `minijinja` feature.

```rust
let message = fortify
    .password_reset()
    .request(&passwords, &form.email, &ip)
    .await?;
```

The answer is always the same message, whether or not the email has an account, and a malformed address gets the same answer with no mail sent. Requests are throttled per email and address on top of the framework per-account resend window. A throttled request sends nothing and answers the same message.

Completion checks the password policy before the single-use token is consumed, so a weak password never burns the link:

```rust
let user = fortify
    .password_reset()
    .reset(&passwords, &form.email, &form.token, &form.password, &form.password_confirmation)
    .await?;
```

The framework verifies the token, stores the new hash, deletes the token, and logs the user's other sessions out. Decide in your handler whether to log the user in; when the account has two-factor authentication, run the challenge instead of logging straight in.

## Email Verification

`src/verification.rs` holds `Verification`, on the framework `EmailVerification` primitive. Mark your verify handler with `#[laravel::auth::page(verify_email)]` and protect routes with the framework `RequireVerifiedEmail` middleware where needed.

```rust
let message = fortify.verification().resend(&verification, &user, &ip).await?;
```

Resends are throttled per account and address. A throttled resend, and a resend for an already verified user, answer the same message and send nothing. Completion is the framework check: a link for another account or a changed address is refused with `403`, and opening a link twice works.

```rust
let user = fortify.verification().verify(&verification).await?;
```

## Password Confirmation

`src/password_confirmation.rs` holds `PasswordConfirmation`. Confirm before a sensitive action, then check freshness in the handler, on the route, or both.

```rust
fortify
    .password_confirmation()
    .confirm(&auth, &session, &form.password)
    .await?;
```

```rust
route
    .post("/two-factor/disable", disable)
    .middleware(require_password_confirmation);
```

The confirmation is bound to the account that confirmed and expires after three hours by default. `ensure_confirmed` in the handler is the check that binds it to the logged-in user; the middleware checks freshness for the route. A guest, a passwordless account, and a wrong password get the same refusal.

## Profile and Password Update

`src/profile.rs` holds `Profile`. A name-only change needs no confirmation. An email change is an account-recovery change and always requires a fresh password confirmation, and the prepared result tells you to clear the verified timestamp and send a new verification link.

```rust
let prepared = fortify
    .profile()
    .update(&session, &user, &user.email, &form.name, &form.email,
        |prepared| async move { user.apply(prepared).await })
    .await?;
if prepared.email_changed {
    // Clear email_verified_at, then resend verification.
}
```

Password update checks the current password, applies the policy, refuses reusing the current password, and lets the framework guard rotate the session and end other sessions:

```rust
fortify
    .profile()
    .update_password(&auth, &form.current_password, &form.password,
        &form.password_confirmation, Some(&user.email), Some(&user.name))
    .await?;
```

## Password Policy

`src/password_policy.rs` holds `PasswordPolicy`. Registration, reset, and password update enforce the same rules, so no flow is a weaker way in than another. The default minimum is 12 characters. The framework bcrypt ceiling of 72 bytes is always the maximum, and longer passwords are refused rather than truncated. A password containing the email local part or the account name is refused. Mixed case, numbers, and symbols are opt-in through configuration.

## Events

The flows dispatch audit events your application can listen to with `with_events`: `Registered`, `LoginSucceeded`, `LoginFailed`, `TwoFactorEnabled`, `TwoFactorDisabled`, `RecoveryCodeUsed`, `PasswordUpdated`, and `PasswordResetEvent`. `LoginFailed` fires for unknown logins too, with the login as typed, so credential stuffing is visible. No event carries a password, secret, recovery code, or token.

```rust
Application::configure().with_events(|events, _| {
    events.listen(|event: Event<LoginFailed>| async move {
        tracing::warn!(login = %event.login, throttled = event.throttled, "login failed");
    });
});
```

## Configuration

Every limit fails closed: a value outside its safe range fails the boot with a message naming the setting.

| Env | Default | Meaning |
|---|---|---|
| `FORTIFY_REGISTRATION_ENABLED` | `true` | Allow new accounts to register |
| `FORTIFY_TWO_FACTOR_ENABLED` | `true` | Allow two-factor enrollment and challenge |
| `FORTIFY_ISSUER` | _(empty)_ | Name authenticator apps show; empty uses `Fortify` |
| `FORTIFY_LOGIN_MAX_ATTEMPTS` | `5` | Failed logins per login and address before refusal |
| `FORTIFY_LOGIN_DECAY_SECONDS` | `60` | Login throttle window, in seconds |
| `FORTIFY_PASSWORD_MIN_LENGTH` | `12` | Shortest new password, in characters |
| `FORTIFY_PASSWORD_REQUIRE_MIXED_CASE` | `false` | Require upper- and lower-case letters |
| `FORTIFY_PASSWORD_REQUIRE_NUMBERS` | `false` | Require a digit |
| `FORTIFY_PASSWORD_REQUIRE_SYMBOLS` | `false` | Require a symbol |
| `FORTIFY_CONFIRMATION_TIMEOUT_SECONDS` | `10800` | How long a password confirmation stays valid |
| `FORTIFY_TWO_FACTOR_WINDOW` | `1` | TOTP steps of clock drift allowed either side, at most 2 |
| `FORTIFY_RECOVERY_CODE_COUNT` | `8` | Recovery codes issued per enrollment |
| `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS` | `5` | Challenge attempts before the pending login is destroyed |
| `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` | `300` | How long a pending two-factor login stays valid |

## Limitations

- Headless by design: no routes, views, or user table. Your handlers own URLs and responses, and your closures own storage.
- Two-factor storage is yours to persist, including the updated form after every challenge.
- Login and request throttling count through the framework cache, so the cache store must be shared across servers in production.
- The login identifier is the email address, normalized to lower case. A username login works through `Authentication` with the username as typed, but registration and reset are email-shaped.
- No passkeys, social login, or API tokens. The framework covers social login, and rupirate-sanctum and rupirate-passport cover tokens.

## License

MIT
