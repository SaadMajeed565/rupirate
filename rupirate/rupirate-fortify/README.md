# rupirate-fortify

Headless authentication flows for Laravel Rust: registration, throttled login, password reset, email verification, password confirmation, profile update, and TOTP two-factor authentication.

The framework gives you the session guard, bcrypt hashing, reset tokens, and verification links. This package is the flows on top that every application otherwise hand-wires, in the shape of laravel/fortify rebuilt natively in Rust. It is not affiliated with Laravel.

## Features

- Registration with normalized email, a shared password policy, and a generic duplicate refusal that does not confirm an email is taken.
- Login throttling per login and address through the framework rate limiter, with one generic refusal for unknown logins and wrong passwords alike.
- Password reset and email verification on the framework token and link primitives, with request throttling and enumeration-safe responses.
- TOTP two-factor authentication: encrypted secrets, confirmation before activation, replay refusal, and hashed single-use recovery codes.
- Password confirmation with route middleware for sensitive actions.
- Profile and password update, where an email change requires confirmation and a password change ends other sessions.
- Audit events for registration, login success and failure, two-factor changes, and password changes. No event carries a credential.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["fortify"] }
```

```bash
# Or with cargo:
cargo add rupirate --features fortify
```

Examples use the facade paths (`rupirate::fortify::`). If you installed the crate directly, use `rupirate_fortify::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-fortify = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-fortify = { path = "../rupirate-fortify" }
```

Register the provider, and register your session guard with the framework as usual. Fortify ships no migrations and no routes: your application owns its user table and its URLs.

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(rupirate::fortify::FortifyServiceProvider);
    })
    .with_auth(|auth, _| {
        auth.session::<Users>();
    })
```

## Quick Start

Each handler is a few lines over one concept class. Registration validates and hashes; your closure stores:

```rust
use laravel::auth::Auth;
use laravel::container::Inject;
use rupirate::fortify::{CreateUserError, Fortify, RegistrationInput};

async fn register(
    fortify: Inject<Fortify>,
    auth: Auth<User>,
    form: RegistrationInput,
) -> laravel::Result<()> {
    let user = fortify
        .registration()
        .register(&form, |prepared| async move {
            User::create(prepared)
                .await
                .map_err(|_| CreateUserError::Duplicate)
        })
        .await?;
    auth.login(&user).await?;
    Ok(())
}
```

Login adds the throttle and the two-factor challenge in front of the framework guard. See the full guide for the login, reset, verification, and two-factor handlers.

## Configuration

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
| `FORTIFY_TWO_FACTOR_WINDOW` | `1` | TOTP steps of clock drift allowed either side |
| `FORTIFY_RECOVERY_CODE_COUNT` | `8` | Recovery codes issued per enrollment |
| `FORTIFY_TWO_FACTOR_MAX_ATTEMPTS` | `5` | Challenge attempts before the pending login is destroyed |
| `FORTIFY_TWO_FACTOR_CHALLENGE_SECONDS` | `300` | How long a pending two-factor login stays valid |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-fortify/DOCUMENTATION.md) for the full guide: every flow with its handler, two-factor storage, events, and security behavior.

## Limitations

- Headless by design: no routes, views, or user table. Your handlers own URLs and responses, and your closure owns storage.
- Two-factor storage is yours to persist. The package gives you the stored form and the updated form after every spend; persist it in the same write as the login.
- Login throttling counts through the framework cache, so the cache store must be shared across servers in production, as the framework rate limiter requires.
- No passkeys, social login, or API tokens. The framework covers social login, and rupirate-sanctum and rupirate-passport cover tokens for the same account.

## License

MIT
