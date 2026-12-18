# rupirate-impersonate

Admin impersonation (log in as user) with leave-impersonation, permission hooks, and audit events for Laravel Rust.

Support work often needs to see what a user sees. This package lets an authorized user take an impersonation of another user and leave it again, built on the framework's session guard: taking logs the target in through `Auth::login`, so the session gets a new ID and no remember cookie is set for the target, and leaving logs the impersonator back in the same way. It is a port of `lab404/laravel-impersonate` for Laravel PHP, rebuilt natively in Rust and fail-closed. It is not affiliated with Lab404 or Laravel.

## Features

- Take and leave impersonation through the framework guard, with session ID regeneration both ways and no remember cookie for the target.
- Permission hooks on your user type: `CanImpersonate` (default `false`, fail-closed) and `CanBeImpersonated` for protected accounts.
- Escalation guards: impersonations do not nest, self-impersonation is refused, and a user who can impersonate cannot be impersonated unless you allow it.
- Audit events for every take, leave, and refusal, ready to write into `rupirate-activitylog` or your own trail. A take whose audit event cannot be dispatched is rolled back.
- `protect_from_impersonation` middleware keeps impersonated sessions out of password, billing, and other sensitive routes.
- `ExpireImpersonation` middleware ends impersonations that run past their TTL (60 minutes by default).
- A kill switch (`IMPERSONATE_ENABLED`) that stops new takes while always letting a running impersonation leave.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["impersonate"] }
```

```bash
# Or with cargo:
cargo add rupirate --features impersonate
```

Examples use the facade paths (`rupirate::impersonate::`). If you installed the crate directly, use `rupirate_impersonate::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-impersonate = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-impersonate = { path = "../rupirate-impersonate" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::impersonate::ImpersonateServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

Say who may impersonate, on your user type:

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

Take and leave from your own admin routes:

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

MIT
