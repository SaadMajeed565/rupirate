# rupirate-fortify

[![crates.io](https://img.shields.io/crates/v/rupirate-fortify.svg)](https://crates.io/crates/rupirate-fortify)
[![downloads](https://img.shields.io/crates/d/rupirate-fortify.svg)](https://crates.io/crates/rupirate-fortify)
[![license](https://img.shields.io/crates/l/rupirate-fortify.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/LICENSE)
[![docs.rs](https://docs.rs/rupirate-fortify/badge.svg)](https://docs.rs/rupirate-fortify)

Headless authentication flows for Laravel Rust: registration, throttled login, one-time login codes, password reset, email verification, password confirmation, profile update, and TOTP two-factor authentication. The framework gives you the session guard, bcrypt hashing, reset tokens, and verification links. This package is the flows on top that every application otherwise hand-wires, one concept class per flow, on the framework primitives and never around them.

## Features

- Registration with normalized email, a shared password policy, and a generic duplicate refusal that does not confirm an email is taken.
- Login throttling per login and address through the framework rate limiter, with one generic refusal for unknown logins and wrong passwords alike.
- One-time login codes for passwordless login: the package generates and hashes the code, your closure delivers it by email, SMS, or any other channel. Single-use, expiring, attempt-limited, and still behind the two-factor challenge for enrolled accounts.
- Password reset and email verification on the framework token and link primitives, with request throttling and enumeration-safe responses.
- TOTP two-factor authentication: encrypted secrets, confirmation before activation, replay refusal, and hashed single-use recovery codes.
- Password confirmation with route middleware for sensitive actions.
- Profile and password update, where an email change requires confirmation and a password change ends other sessions.
- Audit events for registration, login success and failure, two-factor changes, and password changes. No event carries a credential.
- Headless by design: no routes, views, migrations, or user table. Your handlers own URLs and your closures own storage.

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

Examples use the facade paths (`rupirate::fortify::`). If you installed the crate directly, use `rupirate_fortify::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-fortify = "0.2.0"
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

The provider discovers the `FORTIFY_*` configuration and registers one `Fortify` service for handlers to inject. A bad setting fails the boot with a clear message. There is nothing to migrate.

## Quick Start

Each handler is a few lines over one concept class. Registration validates, normalizes, and hashes. Your closure stores the prepared registration and returns the new user, and then the framework guard logs her in:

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

In your application the closure inserts the user row from `prepared.name`, `prepared.email`, and `prepared.password_hash`, returning `CreateUserError::Duplicate` when the email is taken. Login adds the throttle and the two-factor challenge in front of the framework guard. See the full guide for the login, reset, verification, and two-factor handlers.

## Configuration

| Env var | Default | Description |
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
| `FORTIFY_CONFIRMATION_TIMEOUT_SECONDS` | `10800` | How long a password confirmation stays valid, in seconds |
| `FORTIFY_TWO_FACTOR_WINDOW` | `1` | TOTP steps of clock drift allowed either side |
| `FORTIFY_RECOVERY_CODE_COUNT` | `8` | Recovery codes issued per enrollment |
| `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS` | `5` | Challenge attempts before the pending login is destroyed |
| `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` | `300` | How long a pending two-factor login stays valid, in seconds |
| `FORTIFY_LOGIN_CODE_ENABLED` | `true` | Allow one-time login codes to be requested and verified |
| `FORTIFY_LOGIN_CODE_EXPIRES_SECONDS` | `600` | How long a login code stays valid, in seconds |
| `FORTIFY_LOGIN_CODE_MAX_ATTEMPTS` | `5` | Failed verifications per issued code before it is destroyed |
| `FORTIFY_LOGIN_CODE_RESEND_SECONDS` | `60` | Resend cooldown per login, in seconds; a request inside it sends nothing |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/DOCUMENTATION.md) for the full guide: every flow with its handler, two-factor storage, events, and the configuration and API references.

## Limitations

- Headless by design: no routes, views, or user table. Your handlers own URLs and responses, and your closure owns storage.
- Two-factor storage is yours to persist. The package gives you the stored form and the updated form after every spend; persist it in the same write as the login.
- Login throttling counts through the framework cache, so the cache store must be shared across servers in production, as the framework rate limiter requires. Issued login codes live in the same store, hashed, and clearing the cache deletes every outstanding code.
- Login code delivery is yours: the package hands the code to your closure and never sends mail or SMS itself. Queue the delivery so the response does not wait on a provider.
- No passkeys, social login, or API tokens. The framework covers social login, and rupirate-sanctum and rupirate-passport cover tokens for the same account.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/LICENSE).
