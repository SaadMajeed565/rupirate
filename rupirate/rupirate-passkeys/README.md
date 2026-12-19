# rupirate-passkeys

[![crates.io](https://img.shields.io/crates/v/rupirate-passkeys.svg)](https://crates.io/crates/rupirate-passkeys)
[![downloads](https://img.shields.io/crates/d/rupirate-passkeys.svg)](https://crates.io/crates/rupirate-passkeys)
[![license](https://img.shields.io/crates/l/rupirate-passkeys.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passkeys/LICENSE)
[![docs.rs](https://docs.rs/rupirate-passkeys/badge.svg)](https://docs.rs/rupirate-passkeys)

Passkeys gives your Laravel Rust application WebAuthn registration and passwordless login. Your users register a credential on their device and sign in with a fingerprint, face, or PIN instead of a password. The package runs the server half of both ceremonies, verifies every response fail-closed, and hands your application the authenticated account handle. Your framework session guard owns the actual session login.

## Features

- Registration and authentication ceremonies with passkey defaults: discoverable credentials, user verification required, attestation `none`, ES256 and Ed25519.
- Session-bound, expiring, single-use challenges, so a captured response cannot be replayed.
- Exact origin and relying party ID validation, checked fail-closed at boot.
- Credential management rules: global uniqueness, a per-account limit, naming, and an opaque user handle that keeps account identity off the authenticator.
- Signature-counter clone detection that refuses the login.
- Strict, bounded parsing of hostile attestation and authenticator data. Signature verification uses the `ring` crate. No cryptographic primitive is implemented in this package.
- Audit event types for registration, authentication, and clone detection.
- An in-memory credential store for tests and demos.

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

Register the provider:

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

No migrations ship with the package. Your application owns the user table and the credential table. Add a user-handle column to your users table and a credentials table holding one `StoredCredential` per row, with a unique index on the credential ID.

**Note:** HTTPS is required except on `localhost`, and every origin host must be the relying party ID or a subdomain of it. With neither `PASSKEYS_RP_ID` nor `PASSKEYS_ORIGINS` set, the application boots and passkeys fail closed where used. With only one set, the boot fails.

## Quick Start

Build the `Passkeys` service from configuration, then start a discoverable login ceremony. The options JSON goes to the browser. The pending ceremony stays server-side, in the session or in a store of your own:

```rust
use rupirate::passkeys::{
    AuthenticationOptions, PasskeyError, Passkeys, PasskeysConfig,
};

fn main() -> Result<(), PasskeyError> {
    let config = PasskeysConfig {
        rp_id: "example.com".to_owned(),
        rp_name: "Example".to_owned(),
        origins: "https://example.com".to_owned(),
        timeout_ms: 60_000,
        challenge_ttl_seconds: 300,
        user_verification: "required".to_owned(),
        max_credentials_per_user: 10,
    };
    let passkeys = Passkeys::new(&config)?;

    let (options, pending) = passkeys
        .authentication()
        .options(AuthenticationOptions::new())?;

    // Send `options` to the browser for navigator.credentials.get().
    // Keep `pending` server-side until the response comes back:
    let pending_json = pending.to_json()?;
    println!("{options}");
    println!("stored {} bytes of pending ceremony", pending_json.len());
    Ok(())
}
```

In a running application you do not build the config by hand. The provider reads the `PASSKEYS_*` environment variables and registers `Passkeys` for your handlers to inject. Your finish handler takes the pending ceremony back, loads the stored credential the response claims, verifies it, persists the updated credential row, and only then logs the account in with the framework guard. The full guide shows registration, login, and the browser JavaScript end to end.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PASSKEYS_RP_ID` | `` (empty) | The domain passkeys bind to, such as `example.com`. No scheme, no port. |
| `PASSKEYS_RP_NAME` | `` (empty) | The name authenticators show for your application. Empty uses `Passkeys`. |
| `PASSKEYS_ORIGINS` | `` (empty) | Comma-separated exact origins, such as `https://example.com`. |
| `PASSKEYS_TIMEOUT_MS` | `60000` | Browser ceremony timeout in milliseconds. |
| `PASSKEYS_CHALLENGE_TTL_SECONDS` | `300` | Server-side challenge lifetime in seconds. |
| `PASSKEYS_USER_VERIFICATION` | `required` | `required` or `preferred`. |
| `PASSKEYS_MAX_CREDENTIALS_PER_USER` | `10` | Most credentials one account may register. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passkeys/DOCUMENTATION.md) for the full guide: registration, login, credential management, browser code, errors, and configuration.

## Limitations

- The verifier is deliberately narrow. Attestation is `none` only, and only ES256 and Ed25519 credentials are requested or accepted. A response claiming packed, TPM, or other attestation is refused rather than trusted, so you cannot verify which authenticator model created a credential.
- Origins are web origins. Android app origins (`android:apk-key-hash:`) are not accepted.
- No routes, views, user table, or credential table ship with the package. Your handlers wire the ceremonies to your URLs and storage, and your guard owns the session login.
- Registration with attestation `none` does not prove possession of the private key. The first successful login does.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-passkeys/LICENSE).
