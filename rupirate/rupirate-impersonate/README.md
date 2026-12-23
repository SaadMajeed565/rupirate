# rupirate-impersonate

[![crates.io](https://img.shields.io/crates/v/rupirate-impersonate.svg)](https://crates.io/crates/rupirate-impersonate)
[![downloads](https://img.shields.io/crates/d/rupirate-impersonate.svg)](https://crates.io/crates/rupirate-impersonate)
[![license](https://img.shields.io/crates/l/rupirate-impersonate.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-impersonate/LICENSE)
[![docs.rs](https://docs.rs/rupirate-impersonate/badge.svg)](https://docs.rs/rupirate-impersonate)

Support work often needs to see what a user sees. This package lets an authorized user take an impersonation of another user and leave it again, built on the framework's session guard: taking logs the target in through `Auth::login`, so the session gets a new ID and no remember cookie is set for the target, and leaving logs the impersonator back in the same way. It is fail-closed: nobody impersonates by default, impersonations do not nest, and every take, leave, and refusal dispatches an audit event.

## Features

- Take and leave impersonation through the framework guard, with session ID regeneration both ways and no remember cookie for the target.
- Permission hooks on your user type: `CanImpersonate` (default `false`, fail-closed) and `CanBeImpersonated` for protected accounts.
- Escalation guards: impersonations do not nest, self-impersonation is refused, and a user who can impersonate cannot be impersonated unless you allow it.
- Audit events for every take, leave, and refusal, ready to write into `rupirate-activitylog` or your own trail. A take whose audit event cannot be dispatched is rolled back.
- `protect_from_impersonation` middleware keeps impersonated sessions out of password, billing, and other sensitive routes.
- `ExpireImpersonation` middleware ends impersonations that run past their TTL (60 minutes by default).
- A kill switch (`IMPERSONATE_ENABLED`) that stops new takes while always letting a running impersonation leave.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["impersonate"] }
```

```bash
# Or with cargo:
cargo add rupirate --features impersonate
```

Or install the crate directly:

```toml
[dependencies]
rupirate-impersonate = "0.2.0"
```

Examples use the facade paths (`rupirate::impersonate::...`). If you installed the crate directly, use `rupirate_impersonate::...` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-impersonate = "0.2.0"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::impersonate::ImpersonateServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(ImpersonateServiceProvider);
});
```

The provider registers one `Impersonation` built from the `IMPERSONATE_*` settings below. It registers no routes and ships no migrations.

## Quick Start

This example is a support desk. An admin impersonates a customer to see what the customer sees, then leaves. Say who may impersonate, on your user type. `User` is your own user model, with an `is_admin` flag:

```rust
use rupirate::impersonate::{CanBeImpersonated, CanImpersonate};

impl CanImpersonate for User {
    fn can_impersonate(&self) -> bool {
        self.is_admin
    }
}

impl CanBeImpersonated for User {
    fn can_be_impersonated(&self) -> bool {
        !self.is_admin
    }
}
```

Take and leave from your own admin routes. `load_user` and `User::find` are your application's own lookups:

```rust
use laravel::auth::Auth;
use laravel::container::Inject;
use laravel::session::Session;
use rupirate::impersonate::Impersonation;

async fn take(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<()> {
    let target = load_user().await?;
    impersonation.take(&auth, &session, &target).await
}

async fn leave(
    impersonation: Inject<Impersonation>,
    auth: Auth<User>,
    session: Session,
) -> laravel::Result<()> {
    impersonation
        .leave_with(&auth, &session, |id| async move { User::find(id).await })
        .await
}
```

**Note:** Register take and leave routes as `POST` (or another state-changing method) behind authentication and CSRF protection, never as `GET` links: a `GET` take route is a cross-site request forgery that impersonates whoever an admin can be tricked into clicking.

Keep sensitive routes closed while impersonating, and expire stale impersonations:

```rust
use rupirate::impersonate::{protect_from_impersonation, ExpireImpersonation};

route.post("/password", update_password)
    .middleware(protect_from_impersonation);
route.middleware(ExpireImpersonation).group(|route| {
    // every web route an impersonated session can reach
});
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `IMPERSONATE_ENABLED` | `true` | Allow new takes; leaving is always allowed |
| `IMPERSONATE_SESSION_KEY` | `impersonate` | Session key the impersonation state is stored under |
| `IMPERSONATE_GUARD` | `web` | Guard name recorded in audit events |
| `IMPERSONATE_ALLOW_IMPERSONATORS` | `false` | Allow impersonating a user who can impersonate |
| `IMPERSONATE_TTL_MINUTES` | `60` | Minutes before `ExpireImpersonation` ends an impersonation; `0` turns expiry off |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-impersonate/DOCUMENTATION.md) for the full guide: permission hooks, taking and leaving, audit events, and the middleware.

## Limitations

- One user type per impersonation. The framework session holds one logged-in user, so impersonating across different user types (a separate admin model into a user model) is not supported; make the admin a user with a role.
- No routes are registered. Which URL takes or leaves an impersonation, and who may reach it, is your application's decision.
- An impersonated session is a real session for that user, and it can leave back into the impersonator, so treat it as being as sensitive as the impersonator's own session. Protect sensitive routes with the middleware, show a banner, and treat the audit trail as part of the feature, not an extra.
- A remember cookie the impersonator already held is not cleared, because the framework cannot clear one without logging out. Do not use remember-me on accounts that may impersonate. Session data other than the impersonation state carries across the take and the leave, as it does across a login.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-impersonate/LICENSE).
