# Passkeys

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Registering a Passkey](#registering-a-passkey)
- [Logging In With a Passkey](#logging-in-with-a-passkey)
- [Credential Management](#credential-management)
- [Browser Code](#browser-code)
- [Errors](#errors)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Passkeys let your users register a credential on their device and log in with a fingerprint, face, or PIN instead of a password. This package runs the server half of both WebAuthn ceremonies: it builds the options your browser code hands to the authenticator, and it verifies the response that comes back.

The pieces are separate types, one per concept. `Registration` and `Authentication` are the ceremonies. `RegistrationOptions` and `AuthenticationOptions` build the WebAuthn JSON. `PendingRegistration` and `PendingAuthentication` are the server-side challenge record. `StoredCredential`, `Credentials`, and `UserHandle` cover credential storage and its rules.

This package proves who holds a passkey. It does not log the session in, own a user table, or register routes. Your handlers wire the ceremonies to your URLs and storage, and the framework guard owns the session, so password and two-factor flows from `rupirate-fortify` compose around passkeys instead of competing with them.

The running example is an account for Ada, `ada@example.com`, on `example.com`. She registers a passkey while signed in, then logs in with it on her next visit.

## Installation

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
rupirate-passkeys = "0.1"
```

Or install it through the facade:

```toml
[dependencies]
rupirate = { version = "0.4", features = ["passkeys"] }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::passkeys::PasskeysServiceProvider);
})
```

Set the relying party in your environment:

```text
PASSKEYS_RP_ID=example.com
PASSKEYS_RP_NAME=Example
PASSKEYS_ORIGINS=https://example.com,https://www.example.com
```

The RP ID is the domain passkeys bind to, with no scheme and no port. Every origin must be HTTPS (plain HTTP is accepted only on `localhost`) and its host must be the RP ID or a subdomain of it. A half-configured or unsafe relying party fails the boot; with nothing set, the application boots and passkeys fail closed where used.

> [!WARNING]
> Choose the RP ID once. Changing it later orphans every registered credential, because authenticators bind each passkey to the RP ID it was created for.

No migrations ship with the package. Add two things to your own schema: a `passkey_user_handle` column on your users table, and a credentials table holding one `StoredCredential` per row, with a unique index on the credential ID.

## Getting Started

Generate one opaque user handle per account and store it with the user:

```rust
let handle = UserHandle::generate();
users.set_passkey_handle(user.id, handle.as_str()).await?;
```

The handle is 32 random bytes. Never derive it from an email address or a user ID: the handle lives on the authenticator and comes back during login, so it must reveal nothing about the account.

Resolve `Passkeys` from the container in your handlers, then take the concept you need:

```rust
use laravel::container::Inject;
use rupirate::passkeys::Passkeys;

async fn login_options(passkeys: Inject<Passkeys>, session: Session) -> laravel::Result<()> {
    let (options, pending) = passkeys
        .authentication()
        .options(AuthenticationOptions::new())?;
    pending.store(&session);
    // Return `options` as JSON to the browser.
    Ok(())
}
```

Every ceremony follows the same rhythm. Your options handler builds the WebAuthn JSON and stores the pending ceremony in the session. The browser runs the authenticator prompt. Your finish handler takes the pending ceremony back out of the session and verifies the response against it. Taking the ceremony removes it, so each challenge is accepted exactly once, even when verification fails.

## Registering a Passkey

Registration runs for an account that has already authenticated some other way. Build the options with the account's existing credentials excluded, so the same device does not create a duplicate:

```rust
let user = PasskeyUser::new(handle, "ada@example.com", "Ada")?;
let existing = credentials.for_user(&handle).await?;
let (options, pending) = passkeys.registration().options(
    RegistrationOptions::new(user).exclude_existing(&existing),
)?;
pending.store(&session);
```

Send `options` to the browser and run `navigator.credentials.create()` with it. The browser code section below shows the conversion. When the response comes back, finish the ceremony:

```rust
let pending = PendingRegistration::take(&session)
    .ok_or(PasskeyError::ChallengeExpired)?;
let all_ids = credentials.all_ids().await?;
let stored = passkeys.registration().finish(
    pending,
    &response,
    all_ids.iter().map(String::as_str),
    existing.len(),
    "Ada's iPhone",
)?;
credentials.insert(stored).await?;
```

`finish` verifies the challenge, origin, RP ID, user presence and verification, and the credential shape, then checks the new credential ID against every ID you pass and the account against the configured limit. Pass every existing credential ID across all accounts, not just Ada's: a credential belongs to exactly one account, and your unique index is the concurrent backstop for the same rule.

The defaults are the passkey defaults. The credential is discoverable, so login needs no username. User verification is required. Attestation is `none`, and only ES256 and Ed25519 are offered. The options builder can restrict the ceremony to platform or cross-platform authenticators, or allow a non-discoverable credential for second-factor use:

```rust
RegistrationOptions::new(user)
    .platform_only()
    .timeout_ms(120_000)
```

A ceremony may strengthen user verification, never weaken it. Asking for `preferred` while configuration requires verification is an error when the options are built.

> [!NOTE]
> Consider requiring a password confirmation before registration on sensitive accounts. Whoever holds a signed-in session can otherwise attach their own passkey to the account.

## Logging In With a Passkey

The default login is discoverable: the browser offers Ada's passkeys for your site, and the credential that answers identifies the account.

```rust
let (options, pending) = passkeys
    .authentication()
    .options(AuthenticationOptions::new())?;
pending.store(&session);
```

When the response arrives, load the stored credential it claims, verify, persist the updated row, and only then log in:

```rust
let pending = PendingAuthentication::take(&session)
    .ok_or(PasskeyError::ChallengeExpired)?;
let credential_id = Authentication::credential_id(&response)?;
let stored = credentials.find(&credential_id).await?
    .ok_or(PasskeyError::UnknownCredential)?;
let authenticated = passkeys
    .authentication()
    .finish(pending, &response, &stored)?;
credentials.update(authenticated.updated_credential.clone()).await?;
let user = users.find_by_handle(&authenticated.user_handle).await?;
auth.login(&user).await?;
```

Persisting before logging in matters. The updated row carries the new signature counter, and that counter is how a cloned authenticator is detected on the next login. If the update fails, refuse the login rather than skipping the counter.

When the account is already known, such as a second-factor step after a password, restrict the ceremony to that account's credentials:

```rust
let options = AuthenticationOptions::new().allow_credentials(&existing);
```

An answer from any other credential is refused, even a valid one. The user handle in the response, when the authenticator sends one, must match the stored credential's account. Look the account up by `authenticated.user_handle`, never by anything the browser sent.

If the signature counter goes backwards, `finish` returns `PasskeyError::CloneDetected` and the login is refused. Alert on it, notify the account owner, and consider revoking the credential. Synced passkeys report a counter of zero forever and are exempt by necessity.

## Credential Management

`StoredCredential` is the row shape. Serialize it into one JSON column or one column per field:

| Field | Meaning |
| --- | --- |
| `id` | Credential ID, base64url, globally unique. |
| `user_handle` | The account's opaque handle. |
| `algorithm` | `ES256` or `EdDSA`. |
| `public_key` | Base64url public key material. |
| `sign_count` | Last signature counter reported. |
| `transports` | Hints such as `internal` and `hybrid`. |
| `backup_eligible`, `backup_state` | Whether the passkey may sync, and whether it has. |
| `name` | The label the user gave it. |
| `created_at`, `last_used_at` | Unix timestamps. |

Every finish re-validates the stored row, so a tampered or half-written row fails closed instead of verifying against attacker-chosen key material.

The `Credentials` concept holds the management rules for your own handlers: `ensure_unique`, `ensure_capacity`, and `rename` with label validation. Listing and revoking are your queries; check ownership before you revoke, and require a password confirmation for revocation on sensitive accounts.

`MemoryCredentials` is an in-memory store with the same uniqueness rule, for tests and demos. It loses everything on restart and shares nothing between processes, so it is not production storage.

Audit events are plain structs you log or dispatch: `PasskeyRegistered`, `PasskeyAuthenticated`, and `PasskeyCloneDetected`. They carry IDs and handles only, never key material or challenges.

## Browser Code

The options JSON uses base64url strings where the WebAuthn API wants `ArrayBuffer`s. Convert on the way in, and convert the response back on the way out:

```js
const fromB64 = (s) =>
  Uint8Array.from(atob(s.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
const toB64 = (buf) =>
  btoa(String.fromCharCode(...new Uint8Array(buf)))
    .replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");

async function registerPasskey() {
  const options = await (await fetch("/passkeys/register/options")).json();
  options.challenge = fromB64(options.challenge);
  options.user.id = fromB64(options.user.id);
  options.excludeCredentials = options.excludeCredentials.map((c) => ({
    ...c,
    id: fromB64(c.id),
  }));
  const credential = await navigator.credentials.create({ publicKey: options });
  await fetch("/passkeys/register", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      id: credential.id,
      rawId: toB64(credential.rawId),
      type: credential.type,
      response: {
        clientDataJSON: toB64(credential.response.clientDataJSON),
        attestationObject: toB64(credential.response.attestationObject),
        transports: credential.response.getTransports?.() ?? [],
      },
    }),
  });
}

async function loginWithPasskey() {
  const options = await (await fetch("/passkeys/login/options")).json();
  options.challenge = fromB64(options.challenge);
  options.allowCredentials = options.allowCredentials.map((c) => ({
    ...c,
    id: fromB64(c.id),
  }));
  const credential = await navigator.credentials.get({ publicKey: options });
  await fetch("/passkeys/login", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      id: credential.id,
      rawId: toB64(credential.rawId),
      type: credential.type,
      response: {
        clientDataJSON: toB64(credential.response.clientDataJSON),
        authenticatorData: toB64(credential.response.authenticatorData),
        signature: toB64(credential.response.signature),
        userHandle: credential.response.userHandle
          ? toB64(credential.response.userHandle)
          : null,
      },
    }),
  });
}
```

Serve the options and finish endpoints over HTTPS with your usual CSRF protection. The ceremony endpoints change authentication state, so treat them like your login endpoint.

## Errors

Every refusal is a `PasskeyError` with an HTTP status from `status()`. Verification failures carry a short reason code for your logs, such as `origin_mismatch` or `signature_invalid`.

> [!WARNING]
> Never return the reason code to the browser. Which check failed is exactly what an attacker probing the endpoint wants to learn. Answer with `public_message()`, which is identical for every verification failure.

```rust
match result {
    Ok(authenticated) => { /* persist, then log in */ }
    Err(error) => {
        tracing::warn!(%error, "passkey login refused");
        return json_error(error.status(), error.public_message());
    }
}
```

`ChallengeExpired` means no ceremony was pending, it expired, or it was already consumed. The fix is always the same: start the ceremony again. `CloneDetected` is the one error to alert on rather than merely log.

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `PASSKEYS_RP_ID` | empty | The domain passkeys bind to. |
| `PASSKEYS_RP_NAME` | `Passkeys` | The name authenticators show. |
| `PASSKEYS_ORIGINS` | empty | Comma separated exact origins. |
| `PASSKEYS_TIMEOUT_MS` | `60000` | Browser ceremony timeout, 5000 to 600000. |
| `PASSKEYS_CHALLENGE_TTL_SECONDS` | `300` | Challenge lifetime, 30 to 3600. |
| `PASSKEYS_USER_VERIFICATION` | `required` | `required` or `preferred`. |
| `PASSKEYS_MAX_CREDENTIALS_PER_USER` | `10` | Per-account credential limit, 1 to 100. |

`preferred` accepts user presence without verification. Use it only when the passkey is a second factor next to a password; for passwordless login, presence alone proves someone holds the device, not that it is the owner.

Applications override the section in `src/config/` like any other section. Values outside the safe ranges fail the boot instead of weakening a ceremony at runtime.

## Limitations

- Attestation is `none` only. A response claiming packed, TPM, or other attestation is refused rather than trusted, so you cannot verify which authenticator model created a credential.
- ES256 and Ed25519 only. RS256 is never requested, so no credential registered here can use it. Platform passkeys create ES256.
- Origins are web origins. Android app origins (`android:apk-key-hash:`) are not accepted.
- No routes, views, user table, or credential table ship with the package.
- Registration with attestation `none` does not prove possession of the private key. The first successful login does.

## License

MIT
