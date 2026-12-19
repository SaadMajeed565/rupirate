# rupirate-passkeys

- [Introduction](#introduction)
- [Installation](#installation)
  - [Storage you provide](#storage-you-provide)
- [Getting Started](#getting-started)
- [Registering a Passkey](#registering-a-passkey)
  - [Registration options](#registration-options)
- [Logging In With a Passkey](#logging-in-with-a-passkey)
  - [Restricting login to one account](#restricting-login-to-one-account)
  - [Clone detection](#clone-detection)
- [Credential Management](#credential-management)
  - [The stored credential](#the-stored-credential)
  - [Management rules](#management-rules)
  - [Audit events](#audit-events)
- [Browser Code](#browser-code)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Passkeys](#passkeys)
  - [Ceremonies](#ceremonies)
  - [Options builders](#options-builders)
  - [Pending ceremonies](#pending-ceremonies)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Passkeys let your users register a credential on their device and log in with a fingerprint, face, or PIN instead of a password. This package runs the server half of both WebAuthn ceremonies. It builds the options your browser code hands to the authenticator, and it verifies the response that comes back.

The core pieces are:

- **`Passkeys`** (`src/passkeys.rs`) is the entry point. It holds the validated relying party and hands out one accessor per concept.
- **`Registration`** and **`Authentication`** (`src/registration.rs`, `src/authentication.rs`) are the two ceremonies: options out to the browser, verified result back.
- **`RegistrationOptions`** and **`AuthenticationOptions`** (`src/options.rs`) build the exact WebAuthn JSON the browser consumes. Configuration can strengthen user verification. A ceremony cannot weaken it.
- **`PendingRegistration`** and **`PendingAuthentication`** (`src/ceremony.rs`) are the server-side challenge record: session-bound, expiring, and single-use, so a captured response cannot be replayed.
- **`StoredCredential`**, **`Credentials`**, and **`UserHandle`** (`src/credential.rs`) cover the credential row shape, the uniqueness and capacity rules, and the opaque handle that keeps account identity off the authenticator.
- **`PasskeysConfig`** (`src/config.rs`) is the relying party identity, validated fail-closed at boot. The audit event types live in `src/event.rs`.

This package proves who holds a passkey. It does not log the session in, own a user table, or register routes. Your handlers wire the ceremonies to your URLs and storage, and the framework guard owns the session. Password and two-factor flows compose around passkeys instead of competing with them.

The verifier scope is narrow on purpose, and it is stated here so you can judge the fit. Attestation is `none` only. Only ES256 and Ed25519 are requested or accepted. Signature verification and SHA-256 come from the `ring` crate, challenge entropy comes from the operating system, and no cryptographic primitive is implemented in this package. The WebAuthn verification steps around those primitives are implemented here, with strict bounded parsing of the hostile CBOR and authenticator data. If you need attestation verification, RS256, or a general-purpose WebAuthn relying party library, this package is not that.

This guide uses one running example: an account for Ada, `ada@example.com`, on `example.com`. She registers a passkey while signed in, then logs in with it on her next visit.

```mermaid
sequenceDiagram
    participant Browser
    participant App as Your handlers
    participant Passkeys
    participant DB as Your credential table
    Browser->>App: GET /passkeys/login/options
    App->>Passkeys: authentication().options(...)
    Passkeys-->>App: options JSON, PendingAuthentication
    App-->>Browser: options JSON (pending kept in session)
    Browser->>Browser: navigator.credentials.get()
    Browser->>App: POST /passkeys/login (response)
    App->>DB: load StoredCredential by credential ID
    App->>Passkeys: authentication().finish(pending, response, stored)
    Passkeys-->>App: AuthenticatedPasskey
    App->>DB: persist updated_credential
    App-->>Browser: session login via framework guard
```

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["passkeys"] }
```

```bash
cargo add rupirate --features passkeys
```

Or install the crate directly:

```toml
[dependencies]
rupirate-passkeys = "0.1.1"
```

Examples use the facade paths (`rupirate::passkeys::`). If you installed the crate directly, use `rupirate_passkeys::` instead.

Register the provider. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::passkeys::PasskeysServiceProvider);
});
```

Set the relying party in your environment:

```text
PASSKEYS_RP_ID=example.com
PASSKEYS_RP_NAME=Example
PASSKEYS_ORIGINS=https://example.com,https://www.example.com
```

The relying party ID is the domain passkeys bind to, with no scheme and no port. Every origin must be HTTPS, with plain HTTP accepted only on `localhost`, and its host must be the relying party ID or a subdomain of it. A half-configured or unsafe relying party fails the boot with a message naming the setting. With nothing set, the application boots, no `Passkeys` service is registered, and passkey routes fail closed instead of running unbound.

**Warning:** Choose the relying party ID once. Changing it later orphans every registered credential, because authenticators bind each passkey to the relying party ID it was created for.

There is no config file to publish. Every setting comes from an environment variable and has a default. See [Configuration](#configuration).

### Storage you provide

No migrations ship with the package. Add two things to your own schema:

- A `passkey_user_handle` column on your users table, holding Ada's opaque `UserHandle` value.
- A credentials table holding one `StoredCredential` per row, with a unique index on the credential ID.

Serialize a `StoredCredential` into one JSON column or one column per field. The field list is in [The stored credential](#the-stored-credential). The unique index matters: it is the concurrent backstop for the rule that a credential belongs to exactly one account.

## Getting Started

This section walks Ada through the whole flow once. The feature sections after it cover each step in depth.

First, generate one opaque user handle per account and store it with the user:

```rust
use rupirate::passkeys::UserHandle;

let handle = UserHandle::generate();
let stored_value = handle.as_str().to_owned();
// Save `stored_value` in Ada's passkey_user_handle column.
println!("Ada's handle is {stored_value}");
```

The handle is 32 random bytes, base64url-encoded. Never derive it from an email address or a user ID. The handle lives on the authenticator and comes back during login, so it must reveal nothing about the account. Read a stored value back with `UserHandle::from_stored`, which accepts base64url of 16 to 64 bytes and refuses anything else.

Resolve `Passkeys` from the container in your handlers, then take the concept you need:

```rust
use laravel::container::Inject;
use laravel::session::Session;
use rupirate::passkeys::{AuthenticationOptions, Passkeys};

async fn login_options(
    passkeys: Inject<Passkeys>,
    session: Session,
) -> laravel::Result<String> {
    let (options, pending) = passkeys
        .authentication()
        .options(AuthenticationOptions::new())?;
    pending.store(&session);
    // Return `options` as JSON to the browser.
    Ok(options.to_string())
}
```

Every ceremony follows the same rhythm. Your options handler builds the WebAuthn JSON and stores the pending ceremony in the session. The browser runs the authenticator prompt. Your finish handler takes the pending ceremony back out of the session and verifies the response against it. Taking the ceremony removes it, so each challenge is accepted exactly once, even when verification fails.

If you keep ceremonies somewhere other than the session, `pending.to_json()` serializes the record and `PendingAuthentication::from_json` or `PendingRegistration::from_json` reads it back. The serialized value is a bearer secret for the ceremony window. Keep it server-side, never in a cookie the client can replay.

## Registering a Passkey

Registration runs for an account that has already authenticated some other way, with a password or an existing passkey. Build the options with Ada's existing credentials excluded, so the same device does not create a duplicate:

```rust
use rupirate::passkeys::{PasskeyUser, RegistrationOptions, UserHandle};

let handle = UserHandle::from_stored(ada.passkey_user_handle.clone())?;
let user = PasskeyUser::new(handle.clone(), "ada@example.com", "Ada")?;
let existing = credentials.for_user(&handle).await?;
let (options, pending) = passkeys.registration().options(
    RegistrationOptions::new(user).exclude_existing(&existing),
)?;
pending.store(&session);
// Return `options` as JSON to the browser.
```

`PasskeyUser::new` takes the handle, the name shown in the passkey picker (usually the email or username), and the display name. Each name must be 1 to 128 bytes with no control characters. Neither name is a secret, and neither is the handle.

Send `options` to the browser and run `navigator.credentials.create()` with it. [Browser Code](#browser-code) shows the conversion. When the response comes back, finish the ceremony:

```rust
use rupirate::passkeys::{PasskeyError, PendingRegistration};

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

Here `credentials` and `response` are yours: your credential store, and the JSON body your browser code posted. `finish` verifies the challenge, the origin, the relying party ID hash, user presence and verification, and the credential shape. It then checks the new credential ID against every ID you pass, and Ada's account against the configured limit. Pass every existing credential ID across all accounts, not just Ada's. A credential belongs to exactly one account, and your unique index is the concurrent backstop for the same rule. The last argument is the label Ada gave this passkey, 1 to 64 bytes after trimming, with no control characters.

The result is the `StoredCredential` to persist. Registration does not log anyone in. Ada was already signed in, and she stays signed in.

**Note:** Consider requiring a password confirmation before registration on sensitive accounts. Whoever holds a signed-in session can otherwise attach their own passkey to the account.

### Registration options

The defaults are the passkey defaults. The credential is discoverable, so login needs no username. User verification comes from configuration and defaults to required. Attestation is `none`, and only ES256 and Ed25519 are offered. The builder in `src/options.rs` can narrow the ceremony:

```rust
use rupirate::passkeys::{PasskeyUser, RegistrationOptions, UserVerification};

let options = RegistrationOptions::new(user)
    .platform_only()
    .timeout_ms(120_000)
    .user_verification(UserVerification::Required);
```

| Method | Effect |
|---|---|
| `exclude_existing(&[StoredCredential])` | Lists Ada's existing credentials so the authenticator refuses a duplicate on the same device. At most 100. |
| `timeout_ms(u64)` | Overrides the ceremony timeout for this registration. |
| `resident_key_preferred()` | Allows a non-discoverable credential. Only for second-factor credentials next to a password. |
| `user_verification(UserVerification)` | Asks for a specific level. It may strengthen the configured level, never weaken it. |
| `platform_only()` | Only platform authenticators, such as this device's passkeys. |
| `cross_platform_only()` | Only roaming authenticators, such as security keys. |

Asking for `UserVerification::Preferred` while configuration requires verification is an error when the options are built, not a silent downgrade.

## Logging In With a Passkey

The default login is discoverable. The browser offers Ada's passkeys for your site, and the credential that answers identifies the account. No username field is needed:

```rust
use rupirate::passkeys::AuthenticationOptions;

let (options, pending) = passkeys
    .authentication()
    .options(AuthenticationOptions::new())?;
pending.store(&session);
// Return `options` as JSON to the browser.
```

When the response arrives, load the stored credential it claims, verify, persist the updated row, and only then log in:

```rust
use rupirate::passkeys::{Authentication, PasskeyError, PendingAuthentication};

let pending = PendingAuthentication::take(&session)
    .ok_or(PasskeyError::ChallengeExpired)?;
let credential_id = Authentication::credential_id(&response)?;
let stored = credentials
    .find(&credential_id)
    .await?
    .ok_or(PasskeyError::UnknownCredential)?;
let authenticated = passkeys
    .authentication()
    .finish(pending, &response, &stored)?;
credentials
    .update(authenticated.updated_credential.clone())
    .await?;
let user = users.find_by_handle(&authenticated.user_handle).await?;
auth.login(&user).await?;
```

`Authentication::credential_id` only reads the ID the response claims, so you can load the row to verify against. It is a lookup key, not proof of anything. `finish` does the proving: single-use unexpired challenge, exact origin, relying party ID hash, user presence and, when required, user verification, the signature over the authenticator data and client data hash, user-handle agreement, and a signature counter that never goes backwards.

Persisting before logging in matters. `authenticated.updated_credential` carries the new signature counter, backup state, and last-used time, and that counter is how a cloned authenticator is detected on the next login. If the update fails, refuse the login rather than skipping the counter. Look the account up by `authenticated.user_handle`, never by anything the browser sent. `authenticated.user_verified` tells you whether the authenticator verified Ada with a PIN or biometric, rather than merely noting her presence.

### Restricting login to one account

When the account is already known, such as a second-factor step after a password, restrict the ceremony to that account's credentials:

```rust
use rupirate::passkeys::AuthenticationOptions;

let options = AuthenticationOptions::new()
    .allow_credentials(&existing)
    .timeout_ms(120_000);
let (options, pending) = passkeys.authentication().options(options)?;
pending.store(&session);
```

An answer from any other credential is refused, even a valid one. The stored transports for each credential are sent as hints, so the browser prompts the right authenticator. At most 100 credentials may be allowed. `pending.is_discoverable()` reports whether a pending ceremony has no allowed list.

### Clone detection

If the signature counter goes backwards, or fails to move forward once it has ever moved, `finish` returns `PasskeyError::CloneDetected` with the credential ID, and the login is refused. Alert on it, notify the account owner, and consider revoking the credential. It is not a retryable failure.

Synced passkeys report a counter of zero forever and are exempt by necessity. A credential whose counter has never moved cannot be clone-checked this way, which is one more reason user verification stays required by default.

## Credential Management

### The stored credential

`StoredCredential` is the row shape. Serialize it into one JSON column or one column per field:

| Field | Meaning |
|---|---|
| `id` | Credential ID, base64url, globally unique. |
| `user_handle` | The account's opaque handle. |
| `algorithm` | `Algorithm::Es256` or `Algorithm::EdDsa`, serialized as `ES256` or `EdDSA`. |
| `public_key` | Base64url public key material. |
| `sign_count` | Last signature counter reported. |
| `transports` | Hints such as `internal` and `hybrid`. |
| `backup_eligible`, `backup_state` | Whether the passkey may sync, and whether it has. |
| `name` | The label the user gave it. |
| `created_at`, `last_used_at` | Unix timestamps in seconds. `last_used_at` is `None` until the first login. |

Every finish re-validates the stored row with `StoredCredential::validate`, so a tampered or half-written row fails closed instead of verifying against attacker-chosen key material. The check covers the ID and public key encodings and lengths, the known transports, the backup flags, and the name.

### Management rules

The `Credentials` concept holds the management rules for your own handlers. Take it from `passkeys.credentials()`:

```rust
let rules = passkeys.credentials();
rules.ensure_unique(&new_id, all_ids.iter().map(String::as_str))?;
rules.ensure_capacity(existing.len())?;
rules.rename(&mut stored, "Ada's laptop")?;
// Persist `stored` with the new name.
```

`ensure_unique` refuses a credential ID that already exists anywhere. `ensure_capacity` refuses once Ada holds the configured maximum. `rename` validates the new label, 1 to 64 bytes after trimming with no control characters, and stores the trimmed value. The free function `validate_credential_name` applies the same label rule on its own.

Listing and revoking are your queries. Check ownership before you revoke, and require a password confirmation for revocation on sensitive accounts.

`MemoryCredentials` is an in-memory store with the same uniqueness rule, for tests and demos:

```rust
use rupirate::passkeys::MemoryCredentials;

let store = MemoryCredentials::new();
store.insert(stored.clone())?;
let loaded = store.get(&stored.id);
let adas = store.for_user(&handle);
store.update(updated)?;
let removed = store.remove(&stored.id);
```

It loses everything on restart and shares nothing between processes, so it is not production storage.

### Audit events

Audit events are plain structs you log or dispatch. This package emits nothing on its own:

```rust
use rupirate::passkeys::{PasskeyAuthenticated, PasskeyRegistered};

let registered = PasskeyRegistered::from(&stored);
let authenticated_event = PasskeyAuthenticated::from(&authenticated);
```

`PasskeyRegistered` carries the credential ID, user handle, and name. `PasskeyAuthenticated` carries the credential ID, user handle, and whether the user was verified. `PasskeyCloneDetected` carries the credential ID and user handle. They carry IDs and handles only, never key material or challenges.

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

Every refusal is a `PasskeyError` (`src/error.rs`) with an HTTP status from `status()` and a browser-safe message from `public_message()`:

| Variant | Status | Meaning |
|---|---|---|
| `NotConfigured` | 500 | No relying party is configured, so ceremonies fail closed. |
| `InvalidConfiguration(String)` | 500 | The configuration is unsafe or inconsistent. The message names the setting. |
| `InvalidInput(String)` | 422 | Caller input failed validation: a user name, a credential name, a user handle. |
| `ChallengeExpired` | 403 | No ceremony is pending, it expired, or it was already consumed. Start again. |
| `VerificationFailed(&str)` | 422 | The response did not verify. The reason code is for your logs. |
| `UnsupportedAlgorithm` | 422 | The credential uses an algorithm other than ES256 or Ed25519. |
| `CredentialAlreadyRegistered` | 422 | This credential ID already exists, on this account or another. |
| `CredentialLimitReached` | 422 | The account holds the configured maximum. |
| `UnknownCredential` | 422 | The credential is unknown, or not one this ceremony allowed. |
| `CloneDetected { credential_id }` | 403 | The signature counter regressed. Alert on this. |

**Warning:** Never return the `VerificationFailed` reason code to the browser. Which check failed is exactly what an attacker probing the endpoint wants to learn. Answer with `public_message()`, which is identical for every verification failure.

```rust
use rupirate::passkeys::PasskeyError;

fn refusal(error: &PasskeyError) -> (u16, &'static str) {
    // Log the full error, reason code included, on the server side.
    eprintln!("passkey ceremony refused: {error}");
    (error.status(), error.public_message())
}
```

`ChallengeExpired` always has the same fix: start the ceremony again. `CloneDetected` is the one error to alert on rather than merely log.

## Configuration

Every setting comes from an environment variable. There is no config file to publish.

| Env var | Default | Description |
|---|---|---|
| `PASSKEYS_RP_ID` | `` (empty) | The domain passkeys bind to, such as `example.com` or `localhost`. No scheme, port, path, or IP address. Internationalized names use punycode. |
| `PASSKEYS_RP_NAME` | `` (empty) | The name authenticators show. Empty uses `Passkeys`. At most 128 bytes, no control characters. |
| `PASSKEYS_ORIGINS` | `` (empty) | Comma-separated exact origins, at most 16. HTTPS only, except `http://localhost`. Each host is the relying party ID or a subdomain of it, with no path, query, or credentials. |
| `PASSKEYS_TIMEOUT_MS` | `60000` | Browser ceremony timeout in milliseconds, 5000 to 600000. |
| `PASSKEYS_CHALLENGE_TTL_SECONDS` | `300` | Server-side challenge lifetime in seconds, 30 to 3600. Challenges are single-use regardless of this window. |
| `PASSKEYS_USER_VERIFICATION` | `required` | `required` or `preferred`. |
| `PASSKEYS_MAX_CREDENTIALS_PER_USER` | `10` | Per-account credential limit, 1 to 100. |

With neither `PASSKEYS_RP_ID` nor `PASSKEYS_ORIGINS` set, the application boots and passkeys fail closed where used. With only one set, the boot fails, because a half-configured relying party is a mistake, not a mode. Values outside the safe ranges fail the boot instead of weakening a ceremony at runtime.

`preferred` accepts user presence without verification. Use it only when the passkey is a second factor next to a password. For passwordless login, presence alone proves someone holds the device, not that it is the owner.

You can also build the service without the provider. `Passkeys::new(&config)` validates a `PasskeysConfig` and returns `PasskeyError::NotConfigured` when no relying party is set. `Passkeys::from_config(&config)` returns `Ok(None)` in that case instead, which is what the provider uses. `PasskeysConfig::is_configured` reports whether either half is set.

## API Reference

### Passkeys

| Method | Returns |
|---|---|
| `Passkeys::new(&PasskeysConfig)` | `Result<Passkeys, PasskeyError>` |
| `Passkeys::from_config(&PasskeysConfig)` | `Result<Option<Passkeys>, PasskeyError>` |
| `passkeys.rp_id()` | `&str`, the relying party ID credentials are bound to |
| `passkeys.registration()` | `Registration` |
| `passkeys.authentication()` | `Authentication` |
| `passkeys.credentials()` | `Credentials`, the management rules |

### Ceremonies

| Method | Returns |
|---|---|
| `registration.options(RegistrationOptions)` | `Result<(Value, PendingRegistration), PasskeyError>` |
| `registration.finish(pending, &response, existing_ids, current_count, name)` | `Result<StoredCredential, PasskeyError>` |
| `authentication.options(AuthenticationOptions)` | `Result<(Value, PendingAuthentication), PasskeyError>` |
| `Authentication::credential_id(&response)` | `Result<String, PasskeyError>` |
| `authentication.finish(pending, &response, &stored)` | `Result<AuthenticatedPasskey, PasskeyError>` |

`Value` is `serde_json::Value`, the options JSON for the browser. `AuthenticatedPasskey` carries `credential_id`, `user_handle`, `user_verified`, and `updated_credential`.

### Options builders

| Type | Methods |
|---|---|
| `PasskeyUser::new(handle, name, display_name)` | `Result<PasskeyUser, PasskeyError>`, plus `handle()` |
| `RegistrationOptions::new(user)` | `exclude_existing`, `timeout_ms`, `resident_key_preferred`, `user_verification`, `platform_only`, `cross_platform_only` |
| `AuthenticationOptions::new()` | `allow_credentials`, `timeout_ms`, `user_verification` |

### Pending ceremonies

| Method | Effect |
|---|---|
| `pending.store(&session)` | Keeps the ceremony in the session under `SESSION_KEY`. |
| `PendingRegistration::take(&session)` / `PendingAuthentication::take(&session)` | Removes and returns the ceremony, if any. Removal makes the challenge single-use. |
| `pending.to_json()` | Serializes the ceremony for a store of your own. |
| `PendingRegistration::from_json(&str)` / `PendingAuthentication::from_json(&str)` | Reads it back. Anything malformed or expired is `ChallengeExpired`. |
| `pending.is_discoverable()` | Authentication only. True when no credential list restricts the ceremony. |

The session keys are `passkeys.registration` and `passkeys.authentication`.

## Limitations

- The verifier is narrow by design. Attestation is `none` only. A response claiming packed, TPM, or other attestation is refused rather than trusted, so you cannot verify which authenticator model created a credential, and there is no attestation statement verification of any kind.
- ES256 and Ed25519 only. RS256 is never requested, so no credential registered here can use it. Platform passkeys create ES256.
- Origins are web origins. Android app origins (`android:apk-key-hash:`) are not accepted.
- No routes, views, user table, or credential table ship with the package. Your handlers, storage, and session login are yours.
- Registration with attestation `none` does not prove possession of the private key. The first successful login does.
- Synced passkeys report a signature counter of zero, so clone detection cannot cover them. The counter check applies only once a counter has moved.
- The test suite exercises the ceremonies with locally generated credentials. It does not run against a browser or a hardware authenticator, so do a real-device pass in your own application before launch.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passkeys/LICENSE).
