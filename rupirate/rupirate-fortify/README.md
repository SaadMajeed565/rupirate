# rupirate-fortify

[![crates.io](https://img.shields.io/crates/v/rupirate-fortify.svg)](https://crates.io/crates/rupirate-fortify)
[![downloads](https://img.shields.io/crates/d/rupirate-fortify.svg)](https://crates.io/crates/rupirate-fortify)
[![license](https://img.shields.io/crates/l/rupirate-fortify.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/LICENSE)
[![docs.rs](https://docs.rs/rupirate-fortify/badge.svg)](https://docs.rs/rupirate-fortify)

Headless authentication flows Laravel Rust does not ship: registration, one-time login codes, enumeration-safe password reset and email verification, distributed login budgets, password policy, and profile update — plus fail-closed gates over the framework's own two-factor authentication and password confirmation. Since Laravel Rust 0.6/0.7 the framework provides login throttling, TOTP two-factor with recovery codes, and `RequirePassword`; fortify 0.4.0 delegates to all of it and owns no TOTP code, no credential storage, and no duplicate throttle bucket.

## Features

- Registration with normalized email, a shared password policy, and a generic duplicate refusal that does not confirm an email is taken.
- Login through the framework guard with its pair throttle at your configured limit, plus fortify's distributed budgets — per login across addresses, per address across logins — so rotating addresses or logins does not mint a fresh budget. One generic refusal for unknown logins and wrong passwords alike.
- One-time login codes for passwordless login: the package generates and hashes the code, your closure delivers it by email, SMS, or any other channel. Single-use, expiring, attempt-limited, and still behind the framework two-factor challenge for enrolled accounts.
- Password reset and email verification on the framework token and link primitives, with request throttling and enumeration-safe responses.
- A fail-closed gate over framework two-factor authentication: the `FORTIFY_TWO_FACTOR_ENABLED` toggle refuses enrollment, challenge, and enrolled logins while off instead of silently dropping the second factor, and fortify audit events fire on enable, disable, and recovery-code spend. Enrollment, QR codes, secret storage, and recovery codes are the framework's.
- Password confirmation delegated to `Auth::confirm_password` and the `RequirePassword` middleware, with a per-account failure budget shared by confirmation and password update that the framework does not provide.
- Profile and password update, where an email change sits behind `RequirePassword` and a password change ends other sessions.
- Audit events for registration, login success and failure, login codes, two-factor changes, and password changes. No event carries a credential.
- Headless by design: no routes, views, migrations, or user table. Your handlers own URLs and your closures own storage.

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

Examples use the facade paths (`rupirate::fortify::`). If you installed the crate directly, use `rupirate_fortify::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-fortify = "0.4.0"
```

Register the provider, and register your session guard with the framework as usual. `Users` here is your application's user provider type:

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

The provider discovers the `FORTIFY_*` configuration and registers one `Fortify` service for handlers to inject. A bad setting fails the boot with a clear message. For two-factor, add the framework's nullable `two_factor` column and user field and mark the challenge and confirmation pages, as the full guide describes.

## Quick Start

Each handler is a few lines over one concept class. Registration validates, normalizes, and hashes. Your closure stores the prepared registration and returns the new user, and then the framework guard logs her in through the two-factor challenge:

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

In your application the closure inserts the user row from `prepared.name`, `prepared.email`, and `prepared.password_hash`, returning `CreateUserError::Duplicate` when the email is taken. Login is `fortify.authentication().attempt(&auth, email, password, ip, remember)`, answering `LoginOutcome::Authenticated(user)` or `LoginOutcome::TwoFactorRequired` when the framework challenge is pending. See the full guide for the login, challenge, reset, verification, and enrollment handlers.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `FORTIFY_REGISTRATION_ENABLED` | `true` | Allow new accounts to register |
| `FORTIFY_TWO_FACTOR_ENABLED` | `true` | Allow two-factor enrollment and challenge through the gate; off refuses enrolled logins |
| `FORTIFY_LOGIN_MAX_ATTEMPTS` | `5` | Attempts per login and client network before the framework pair throttle refuses; also seeds the distributed budgets |
| `FORTIFY_LOGIN_DECAY_SECONDS` | `60` | Login throttle window, in seconds |
| `FORTIFY_PASSWORD_MIN_LENGTH` | `12` | Shortest new password, in characters |
| `FORTIFY_PASSWORD_REQUIRE_MIXED_CASE` | `false` | Require upper- and lower-case letters |
| `FORTIFY_PASSWORD_REQUIRE_NUMBERS` | `false` | Require a digit |
| `FORTIFY_PASSWORD_REQUIRE_SYMBOLS` | `false` | Require a symbol |
| `FORTIFY_CONFIRMATION_TIMEOUT_SECONDS` | `10800` | How long a password confirmation stays valid, in seconds, handed to `RequirePassword` |
| `FORTIFY_LOGIN_CODE_ENABLED` | `true` | Allow one-time login codes to be requested and verified |
| `FORTIFY_LOGIN_CODE_EXPIRES_SECONDS` | `600` | How long a login code stays valid, in seconds |
| `FORTIFY_LOGIN_CODE_MAX_ATTEMPTS` | `5` | Failed verifications per issued code before it is destroyed |
| `FORTIFY_LOGIN_CODE_RESEND_SECONDS` | `60` | Resend cooldown per login, in seconds; a request inside it sends nothing |

The old `FORTIFY_ISSUER`, `FORTIFY_TWO_FACTOR_WINDOW`, `FORTIFY_RECOVERY_CODE_COUNT`, `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS`, and `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` variables are removed and ignored: two-factor parameters are framework-fixed now.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/DOCUMENTATION.md) for the full guide: every flow with its handler, the framework two-factor setup, events, the configuration and API references, and the 0.2 upgrade path — including why enrolled users must re-enroll and old recovery codes stop working.

## Limitations

- Headless by design: no routes, views, or user table. Your handlers own URLs and responses, and your closure owns storage. The framework two-factor column and challenge/confirmation pages are yours to add.
- The two-factor toggle holds only if enrollment and challenge handlers go through `fortify.two_factor()`. Calling the framework extractor directly bypasses it.
- Profile email change is protected by route middleware, not an in-handler check. An email-change route without `RequirePassword` is unprotected.
- Throttling counts through the framework cache, so the cache store must be shared across servers in production, as the framework rate limiter requires. Issued login codes live in the same store, hashed, and clearing the cache deletes every outstanding code.
- Login code delivery is yours: the package hands the code to your closure and never sends mail or SMS itself. Queue the delivery so the response does not wait on a provider.
- No passkeys, social login, or API tokens. The framework covers social login and personal access tokens, and rupirate-passport covers OAuth tokens for the same account.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/LICENSE).
