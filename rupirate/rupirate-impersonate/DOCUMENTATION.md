# rupirate-impersonate

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Permission Hooks](#permission-hooks)
- [Taking an Impersonation](#taking-an-impersonation)
- [Leaving an Impersonation](#leaving-an-impersonation)
- [Inspecting the Session](#inspecting-the-session)
- [Protecting Sensitive Routes](#protecting-sensitive-routes)
- [Expiring an Impersonation](#expiring-an-impersonation)
- [Audit Events](#audit-events)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Impersonation](#impersonation)
  - [Hooks, middleware, and events](#hooks-middleware-and-events)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-impersonate` lets an authorized user log in as another user and leave again. It is built on the framework's session guard, never around it: taking logs the target in through `Auth::login`, so the session gets a new ID and no remember cookie is set for the target, and leaving logs the impersonator back in the same way.

The package is split by concept. `Impersonation` (`src/impersonation.rs`) takes, leaves, expires, and inspects. `CanImpersonate` and `CanBeImpersonated` (`src/policy.rs`) are the permission hooks. The events in `src/event.rs` are the audit trail. `protect_from_impersonation` and `ExpireImpersonation` (`src/middleware.rs`) keep impersonated sessions out of sensitive routes and end stale ones. `ImpersonateError` (`src/error.rs`) names every refusal and its HTTP status.

The running example is a support desk. The admin is a user with `is_admin` set, the customer is an ordinary user, and the admin impersonates the customer to see what the customer sees, then leaves. Both are the same `User` type, which carries an `is_admin` flag.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["impersonate"] }
```

```bash
# Or with cargo:
cargo add rupirate --features impersonate
```

Or install the crate directly:

```toml
[dependencies]
rupirate-impersonate = "0.3.0"
```

Examples use the facade paths (`rupirate::impersonate::...`). If you installed the crate directly, use `rupirate_impersonate::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::impersonate::ImpersonateServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(ImpersonateServiceProvider);
});
```

The provider registers one `Impersonation` built from the `IMPERSONATE_*` settings. It registers no routes: which URL takes or leaves an impersonation, and who may reach it, is your application's decision, as it should be for a feature this powerful.

**Warning:** Register take, leave, and force-leave routes as `POST` (or another state-changing method) behind authentication and CSRF protection, never as `GET` links. A `GET` take route is a cross-site request forgery: an admin who can be tricked into clicking a link impersonates whoever the link names. This package registers no routes, so that choice stays yours, and the safe choice is `POST`.

You also need the framework session guard for your user type, registered with `with_auth` as usual. Impersonation works within that one user type.

## Getting Started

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

Take an impersonation from an admin route. `load_user` and `User::find` below are your application's own lookups:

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
```

Afterwards the session acts as the target. Leave from any route:

```rust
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

The session acts as the admin again, and both transitions are on the audit trail.

## Permission Hooks

`CanImpersonate` answers who may impersonate. Its default is `false`, fail-closed: implementing the trait grants nothing until you say who may, answering from your own authorization such as a role or a permission. The hooks receive only the user, so tenant boundaries belong in them or in the handler that loads the target: when admins are scoped to a tenant, `can_impersonate` and the target lookup together must refuse a target outside the impersonator's tenant, because the package cannot know your tenants. Load the target fresh in the handler, so the hooks answer for the account as it is now, not as a stale copy remembers it.

`CanBeImpersonated` answers who may be impersonated. Its default is `true`: ordinary users can be impersonated by whoever `CanImpersonate` allows. Override it to protect accounts that must never be entered.

Even without an override, a target who can impersonate others is refused unless `IMPERSONATE_ALLOW_IMPERSONATORS` is on. One admin becoming another admin by impersonation is the privilege-escalation path, and it stays closed unless you open it on purpose.

## Taking an Impersonation

`take` checks every rule before anything changes. A refusal leaves the session exactly as it was and dispatches `ImpersonationDenied`:

| Rule | Error |
|---|---|
| Impersonation is enabled | `ImpersonateError::Disabled` |
| Somebody is logged in | `ImpersonateError::NotAuthenticated` |
| No impersonation is already running | `ImpersonateError::AlreadyImpersonating` |
| Target is not the impersonator | `ImpersonateError::SameUser` |
| Impersonator may impersonate | `ImpersonateError::CannotImpersonate` |
| Target may be impersonated | `ImpersonateError::CannotBeImpersonated` |
| Target cannot impersonate, unless allowed | `ImpersonateError::TargetCanImpersonate` |
| Both user IDs are plain string or integer IDs | `ImpersonateError::InvalidState` |

Impersonations do not nest. A chain of impersonations would lose track of who is really acting, so leave the current one first.

When the checks pass, `take` logs the target in through the framework guard. The session gets a new ID and a new CSRF token, so the impersonator's old session ID cannot be fixated or replayed, and no remember cookie is set for the target, so the impersonation cannot outlive the session that started it. The impersonator's ID, the target's ID, the guard name, the user type, and the start time are stored in the session under the configured key, and read back to prove they landed. No credential is stored.

If the `ImpersonationStarted` audit event cannot be dispatched, the take is rolled back: the impersonator is logged back in, the state is cleared, and the dispatch error is returned. An impersonation never runs unaudited because a listener failed. A refusal's `ImpersonationDenied` event is best effort instead, because the refusal itself is already fail-closed.

Refusals carry HTTP statuses, so a refusal shown to a browser is never a `500`: `401` when nobody is logged in, `409` for nesting or leaving when nothing runs, and `403` for every other rule. `ImpersonateError::status` names the mapping.

**Warning:** A remember cookie the impersonator already held is not cleared, because the framework cannot clear one without logging out. If the session expires while the cookie remains, the next request signs the impersonator back in through it and the impersonation ends without a leave. Do not use remember-me on accounts that may impersonate.

## Leaving an Impersonation

`leave_with` resolves the impersonator by the ID recorded at take time and logs them back in through the guard, with a new session ID again:

```rust
impersonation
    .leave_with(&auth, &session, |id| async move { User::find(id).await })
    .await?;
```

`leave` takes the impersonator directly when you already hold them. The offered user must be the recorded impersonator, the session must still be acting as the recorded impersonated user, and the state must belong to this guard and user type. Offering a different user is refused with `ImpersonatorMismatch`, leaving from a guest session or a session that has since logged in as somebody else with `ImpersonatedMismatch`, and leaving through another guard with `GuardMismatch`. In every case the impersonation keeps running: leaving never hands the session to an account that did not start it, and leftover or planted state in a guest session cannot become the impersonator's login. Each refused leave dispatches `ImpersonationDenied`, as a refused take does.

When the resolver finds nobody, the impersonator account is gone. The impersonation keeps running and `ImpersonatorGone` is returned, so you can decide what happens next instead of the session silently becoming somebody else.

`force_leave` is the escape hatch. It ends the session outright through the framework logout and clears the impersonation state. It works on corrupt state too, because ending the session is always the safe direction:

```rust
impersonation.force_leave(&auth, &session).await?;
```

Use it when the impersonator no longer exists, the state is corrupt, or a session is suspected compromised.

**Warning:** `force_leave` logs out the user the session currently acts as, the target, and rotates their remember token, ending their remember cookies on every device. That is the right answer for a compromised session and a heavy one for routine use; prefer `leave`.

Leaving is always allowed, even when impersonation has been disabled since the take or the TTL has passed. The kill switch stops new takes; it never traps anybody inside a running impersonation.

**Warning:** Do not log out while impersonating as a way to leave. Logout acts on the user the session currently is, the target, and rotates their remember token. Leave first, then log out as yourself.

## Inspecting the Session

Ask the session whether it is impersonating, for a banner in your layout or a check in a handler:

```rust
if impersonation.is_impersonating(&session) {
    let impersonator = impersonation.impersonator_id::<User>(&session);
    let impersonated = impersonation.impersonated_id::<User>(&session);
}
```

`current` returns the whole `ImpersonationState`, including the guard name and start time, when the state parses. `is_impersonating` counts any value under the session key, parseable or not: corrupt state fails closed, blocking nesting and sensitive routes, and `force_leave` clears it. Tampered or stale state grants nothing, but it also opens nothing.

Show the banner. An impersonated session that looks like an ordinary one is how accidents happen:

```rust
let banner = impersonation.current(&session).map(|state| {
    format!(
        "Impersonating user {} as user {}",
        state.impersonated_id_text(),
        state.impersonator_id_text()
    )
});
```

## Protecting Sensitive Routes

An impersonated session is a real session for that user. Keep it out of routes an impersonator must never use as somebody else: password and email changes, billing, API tokens, account deletion.

```rust
use rupirate::impersonate::protect_from_impersonation;

route.post("/password", update_password)
    .middleware(protect_from_impersonation);
```

The middleware refuses with `403` while an impersonation is running, including when the state is corrupt. A request with no session is refused too: a route that needs this protection needs a session to prove nobody is impersonating, and failing closed beats guessing.

## Expiring an Impersonation

An impersonated session can leave back into the impersonator, so it is as sensitive as the impersonator's own session and must not live forever. Attach `ExpireImpersonation` to every route an impersonated session can reach:

```rust
use rupirate::impersonate::ExpireImpersonation;

route.middleware(ExpireImpersonation).group(|route| {
    // every web route
});
```

After `IMPERSONATE_TTL_MINUTES` (60 by default, `0` turns expiry off), the middleware invalidates the session, dispatches `ImpersonationLeft` with `forced` set, and refuses the request with `403` rather than running it as a guest or as the impersonator. The next request is an ordinary guest request. Expiry does not rotate the impersonated user's remember token, so it does not sign them out of their own devices. State with a start time in the future, or state that does not parse, counts as expired.

Without the middleware the TTL only reports: `is_expired` tells you, and `expire` ends an expired impersonation from your own handler. Nothing ends a stale impersonation on routes the middleware does not cover.

## Audit Events

Every take, leave, expiry, and refusal dispatches an event. A take whose started event cannot be dispatched is rolled back, so an impersonation never runs unaudited because a listener failed. Listen with `with_events` and write the trail wherever your application keeps one:

```rust
use laravel::event::Event;
use rupirate::impersonate::{
    ImpersonationDenied, ImpersonationLeft, ImpersonationStarted,
};

async fn started(event: Event<ImpersonationStarted>) {
    log::info!(
        "user {} started impersonating user {} on guard {}",
        event.impersonator_id, event.impersonated_id, event.guard
    );
}
```

With `rupirate-activitylog` installed, a listener is the whole integration: write each event into the activity log from the listener. This package does not reimplement an audit store.

| Event | When |
|---|---|
| `ImpersonationStarted` | After a take: impersonator, impersonated, guard |
| `ImpersonationLeft` | After a leave, with `forced` set for `force_leave` |
| `ImpersonationDenied` | A take or leave was refused: who tried, who they tried to become or return to, and which rule stopped them |

IDs are carried as text, so one event type serves every user type. Events carry no session ID, no remember token, and nothing else worth stealing. A trail of refusals is how probing for an escalation path becomes visible, so log those too.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `IMPERSONATE_ENABLED` | `true` | Allow new takes; leaving is always allowed |
| `IMPERSONATE_SESSION_KEY` | `impersonate` | Session key the impersonation state is stored under |
| `IMPERSONATE_GUARD` | `web` | Guard name recorded in audit events |
| `IMPERSONATE_ALLOW_IMPERSONATORS` | `false` | Allow impersonating a user who can impersonate |
| `IMPERSONATE_TTL_MINUTES` | `60` | Minutes before `ExpireImpersonation` ends an impersonation; `0` turns expiry off, at most one week |

The session key and guard name must be plain names (letters, digits, `-`, `_`, starting with a letter), and the TTL at most one week. Anything else fails the boot with a clear message: a dotted session key writes nested session paths, a key such as `_auth.web` or `_token` would overwrite the framework auth record or CSRF token, and a guard name with whitespace or control characters would land in your audit logs. Each guard and user type needs its own session key and its own `Impersonation`; leaving refuses state recorded under a different guard name or user type.

## API Reference

### Impersonation

| Method | What it does |
|---|---|
| `take(&auth, &session, &target)` | Start impersonating the target, after every rule check. |
| `leave(&auth, &session, &impersonator)` | Leave, offering the impersonator you already hold. |
| `leave_with(&auth, &session, resolver)` | Leave, resolving the impersonator by recorded id. |
| `force_leave(&auth, &session)` | End the session outright and clear the state. |
| `current(&session)` | The whole `ImpersonationState`, when it parses. |
| `is_impersonating(&session)` | Whether any impersonation state is present, parseable or not. |
| `is_expired(&session)` / `expire(&session)` | Report, or end, an impersonation past its TTL. |
| `impersonator_id::<U>(&session)` / `impersonated_id::<U>(&session)` | The recorded ids, typed as `U::Id`. |
| `new(config)` / `config()` | Build one yourself from an `ImpersonateConfig`, or read its config. |

### Hooks, middleware, and events

| Type | What it is |
|---|---|
| `CanImpersonate` | Who may impersonate. Default `false`. |
| `CanBeImpersonated` | Who may be impersonated. Default `true`. |
| `protect_from_impersonation` | Middleware refusing impersonated sessions with `403`. |
| `ExpireImpersonation` | Middleware ending impersonations past the TTL. |
| `ImpersonationStarted` / `ImpersonationLeft` / `ImpersonationDenied` | The audit events. |
| `ImpersonateError` | Every refusal, with `status()` naming its HTTP status. |
| `ImpersonateConfig` | The `IMPERSONATE_*` section, with `validate()` run at boot. |

## Limitations

- One user type per impersonation. The framework session holds one logged-in user, so impersonating across different user types (a separate admin model into a user model) is not supported. Make the admin a user with a role, which is also how the permission hooks stay honest.
- No routes are registered. Which URL takes or leaves an impersonation, and who may reach it, is your application's decision.
- The guard setting is a name for the audit trail. The framework session guard is per user type; when an application runs several, build one `Impersonation` per guard from its own configuration and inject the right one.
- An impersonated session is a real session for that user, and anyone holding it can leave back into the impersonator. Treat it as being as sensitive as the impersonator's own session: protect sensitive routes with the middleware, show the banner, expire it, and treat the audit trail as part of the feature, not an extra.
- Session data other than the impersonation state carries across the take and the leave, as it does across a login, because the framework regenerates the session ID and keeps its data. Clear keys that must not cross accounts, such as a tenant or team selection, in your take and leave handlers. Framework password confirmations (the layer `rupirate-fortify` gates) are bound to the user who confirmed, so they do not carry.
- With the framework `cookie` session driver, a copy of an earlier session cookie still works until it expires, because nothing is stored on the server to destroy. Session ID rotation at the take and leave cannot revoke copies under that driver; use a server-side driver where impersonation matters.
- The recorded user type is the Rust type name at take time. Renaming or moving the user type in a deploy makes running impersonations refuse to leave with `GuardMismatch`; `force_leave` and expiry still end them.
- Two concurrent requests on one session race as framework sessions do: the request that finishes last overwrites the other's session changes. A take racing a leave can therefore lose one of the two state changes; the audit trail records both, and `force_leave` ends any session left in a doubtful state.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-impersonate/LICENSE).
