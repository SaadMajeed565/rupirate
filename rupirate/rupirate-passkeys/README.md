# rupirate-passkeys

Passkeys (WebAuthn) for Laravel Rust: registration and passwordless login ceremonies, credential management, and clone detection, composing with the framework session guard instead of duplicating it.

This package is a native Rust port of the idea behind `laravel/passkeys`. It is not affiliated with Laravel. The framework provides the session guard, password flows, and social login, but no WebAuthn; this package is that missing credential type. A verified passkey hands your application an account handle, and the framework guard owns the session login, so `rupirate-fortify` flows compose around it.

## Features

- Registration and authentication ceremonies with passkey defaults: discoverable credentials, user verification required, attestation `none`, ES256 and Ed25519.
- Session-bound, expiring, single-use challenges, so a captured response cannot be replayed.
- Exact origin and RP ID validation, configured fail-closed at boot.
- Credential management rules: global uniqueness, per-account limits, naming, and an opaque user handle that keeps account identity off the authenticator.
- Signature-counter clone detection that refuses the login and raises an audit event shape.
- Strict bounded parsing of hostile attestation CBOR and authenticator data; signature verification by ring, no hand-rolled primitives.
- Audit event types and an in-memory credential store for tests.

## Installation

```toml
[dependencies]
rupirate-passkeys = "0.1"
```

Or through the facade:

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

No migrations ship with the package. Your application owns the user table and the credential table, with a unique index on the credential ID.

## Quick Start

```rust
// Login options: send the JSON to the browser, keep the challenge.
let (options, pending) = passkeys
    .authentication()
    .options(AuthenticationOptions::new())?;
pending.store(&session);

// Finish: load the credential, verify, persist, then log in.
let pending = PendingAuthentication::take(&session)
    .ok_or(PasskeyError::ChallengeExpired)?;
let credential_id = Authentication::credential_id(&response)?;
let stored = credentials.find(&credential_id).await?;
let authenticated = passkeys.authentication().finish(pending, &response, &stored)?;
credentials.update(authenticated.updated_credential.clone()).await?;
let user = users.find_by_handle(&authenticated.user_handle).await?;
auth.login(&user).await?;
```

The full guide, including the browser JavaScript and registration, is in [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passkeys/DOCUMENTATION.md).

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `PASSKEYS_RP_ID` | empty | The domain passkeys bind to, such as `example.com`. |
| `PASSKEYS_RP_NAME` | `Passkeys` | The name authenticators show for your application. |
| `PASSKEYS_ORIGINS` | empty | Comma separated exact origins, such as `https://example.com`. |
| `PASSKEYS_TIMEOUT_MS` | `60000` | Browser ceremony timeout in milliseconds. |
| `PASSKEYS_CHALLENGE_TTL_SECONDS` | `300` | Server-side challenge lifetime in seconds. |
| `PASSKEYS_USER_VERIFICATION` | `required` | `required` or `preferred`. |
| `PASSKEYS_MAX_CREDENTIALS_PER_USER` | `10` | Most credentials one account may register. |

With neither `PASSKEYS_RP_ID` nor `PASSKEYS_ORIGINS` set, the application boots and passkeys fail closed where used. With only one set, the boot fails.

**Note:** HTTPS is required except on `localhost`, and every origin host must be the RP ID or a subdomain of it. Changing the RP ID later orphans every registered credential.

## Limitations

- Attestation is `none` only. Responses claiming packed, TPM, or other attestation are refused rather than trusted, so authenticator model verification is not available.
- ES256 and Ed25519 only. RS256 is never requested, so no credential registered here can use it.
- No routes, views, or user table ship with the package. Your handlers wire the ceremonies to your URLs and storage.
- Android app origins (`android:apk-key-hash:`) are not supported; origins are web origins.

## License

MIT
