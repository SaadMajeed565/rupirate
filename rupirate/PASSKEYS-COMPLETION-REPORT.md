# rupirate-passkeys Completion Report

Date: 2026-12-15. Status: built, not shipped. Nothing published, pushed, or committed. Facade not edited; wiring spec below for coordinator integration.

## Verdict

Necessity PASS. Built as a WebAuthn credential-type layer over framework auth primitives. Version 0.1.0.

## Necessity evidence (installed laravel-rust 0.3.0 source)

- Grep `webauthn|passkey` over all 22 laravel-rust 0.3.0 crates: 0 hits. Framework auth is password, session, and social login only.
- Framework already provides, and passkeys reuses rather than duplicates: the session guard (`Auth::login` regenerating the session ID, `laravel-rust-http/src/auth/guard.rs`), sessions (`Session::put`/`pull`), and the fortify flows around them. A verified passkey returns an account handle; the guard owns the session login. No routes, user table, password flow, or token issuance is reimplemented.
- Separate from fortify per the NEW-PACKAGES-LIST judgment call (credential type vs auth flows, different upstreams); fortify can consume it, for example passkey login plus fortify throttling or password confirmation before registration.

## Crypto choice, with audit status checked

No cryptographic primitive is implemented in this package. Signature verification (ECDSA P-256 ASN.1, Ed25519) and SHA-256 come from ring, the crate rustls builds on; challenge and user-handle entropy from rand's OS-seeded CSPRNG; constant-time comparison from subtle.

The alternative, webauthn-rs (Kanidm), has passed a third-party security audit by SUSE product security, which is the strongest assurance in this space. It was not chosen because the 0.5 line pulls OpenSSL native code and roughly a hundred crates into every application, requires its `danger-allow-state-serialisation` feature for the session-stored ceremony state this design needs, and forces UUID user handles. Instead this package implements the WebAuthn verification steps narrowly (attestation `none` only, ES256 and Ed25519 only, which is what platform passkeys create) around ring primitives, with strict bounded parsing. RustCrypto's p256 was checked and rejected for verification: its README states the elliptic-curve arithmetic has never been independently audited. That trade is a builder default the user can override; swapping the verifier for webauthn-rs later does not change the public API shape.

## API shape

Entry point `Passkeys` (provider `PasskeysServiceProvider`, `PASSKEYS_*` env config, RP ID and origins validated fail-closed at boot; unconfigured boots and fails closed, half-configured fails boot). Concept classes, one per file:

- `Registration` and `Authentication` (`registration.rs`, `authentication.rs`): the two ceremonies, options out and verified result back.
- `RegistrationOptions` and `AuthenticationOptions` plus `PasskeyUser` (`options.rs`): builders producing exact WebAuthn JSON with passkey defaults (discoverable, UV required, attestation none, ES256+Ed25519); a ceremony may strengthen user verification, never weaken configuration.
- `PendingRegistration` and `PendingAuthentication` (`ceremony.rs`): session-bound, expiring, single-use challenge record; taking it from the session consumes it before verification.
- `StoredCredential`, `Credentials`, `UserHandle`, `MemoryCredentials` (`credential.rs`): row shape with re-validation, global uniqueness and capacity rules, opaque random handle, test store. The application owns the tables; unique index on credential ID required.
- `AuthenticatedPasskey`: verified handle plus the updated row (counter, backup state, last use) to persist before `auth.login`.
- Audit events (`event.rs`): registered, authenticated, clone detected. IDs and handles only.

## Hostile coverage

- Challenge: 32 CSPRNG bytes, session-bound, expiring (default 300s), single-use by construction (session pull before verify), constant-time compare. Replay against a fresh ceremony and expired or garbage pending state are tested refusals.
- Origin and RP ID: exact origin match against the configured set, RP ID hash constant-time compare, crossOrigin refused, ceremony type checked. Config validation refuses origins outside the RP ID, plain HTTP off localhost, IP or scheme-bearing RP IDs, paths and credentials in origins.
- Attestation and assertion parsing: own bounded CBOR decoder refusing indefinite lengths, tags, floats, duplicate keys, non-minimal integers, deep nesting, oversized strings, and trailing bytes. Only `fmt: none` with empty attestation statement is accepted; packed or other attestation is refused, never trusted. Authenticator data parsing refuses reserved flag bits, inconsistent backup flags, missing presence or required verification, attested data in assertions, and trailing bytes; extensions are one bounded CBOR map.
- COSE keys: only ES256 P-256 and Ed25519 shapes, exact coordinate lengths, coordinates inside the field, unknown labels refused, RS256 refused as unsupported. Point-on-curve is enforced by ring at verification; an off-curve point can only be registered against the registrant's own account and can never verify (documented).
- Signature: ring verification over authenticator data plus client-data hash; tampered counter or signature tested refused. Credential ID in attested data must equal the response ID; rawId must agree.
- Counter and clone detection: a counter that ever moved must keep moving forward; regression is a distinct `CloneDetected` error with an audit event shape. Synced passkeys reporting zero are exempt by necessity.
- Uniqueness and limits: registration checks the new ID against every existing ID the application passes (global, not per-account) and the per-account cap; the documented unique index is the concurrent backstop.
- User-handle privacy: 32 random bytes generated by the package; handles derived from emails or small IDs are refused on read-back; a response user handle that disagrees with the stored credential is refused, and account lookup is by the stored handle only.
- Error oracle: verification failures carry a reason code for logs and one identical public message for the browser; oversized fields are capped before decoding; base64url decoding is strict and canonical, one spelling per byte string.
- Stored rows re-validate on every finish, so a tampered row fails closed.

## Verification

Run 2026-12-15 in the shared workspace (an isolated copy build hit disk quota under parallel builders; the workspace target cache was reused), `-j 2`, offline after dependency fetch:

- `cargo test -p rupirate-passkeys`: 19 passed (7 package, 12 red-team), 0 failed. Doc tests: 3 ignored (examples are `ignore`d, API names checked against source).
- `cargo clippy -p rupirate-passkeys --all-targets -- -D warnings`: clean.
- `cargo fmt -p rupirate-passkeys -- --check`: clean (2026-12-15).
- `cargo package --list --allow-dirty`: 22 files, complete include list. `cargo publish --dry-run --allow-dirty`: passed, packaged and verified (203.9KiB, 54.0KiB compressed), upload aborted as dry run.

The software authenticator in tests uses real ring ES256 and Ed25519 keys, real CBOR attestation objects, and real signatures. That proves the verification steps against genuine cryptographic material. It does not prove any physical authenticator, platform passkey provider, or browser behaves; no real authenticator or browser proof is possible in this environment, and none is claimed.

## Facade wiring spec (coordinator)

In `rupirate/Cargo.toml` dependencies:

```toml
rupirate-passkeys = { version = "0.1", path = "../rupirate-passkeys", optional = true }
```

In `rupirate/Cargo.toml` features (alphabetically after `passport`, before `pdf`):

```toml
passkeys = ["dep:rupirate-passkeys"]
```

In `rupirate/src/lib.rs` (same position):

```rust
#[cfg(feature = "passkeys")]
pub use rupirate_passkeys as passkeys;
```

User install: `rupirate = { version = "0.3", features = ["passkeys"] }`. Provider path: `rupirate::passkeys::PasskeysServiceProvider`.

## Caveats

- Own audit, not independent. No real-app run, no real authenticator or browser proof (see Verification).
- The narrow-verifier trade against SUSE-audited webauthn-rs is a builder default, recorded above with reasons; the user can override it.
- Attestation `none` only: no authenticator-model verification. ES256 and Ed25519 only; RS256 never requested. Android app origins not supported.
- Registration with attestation `none` does not prove private-key possession; the first login does.
- The application owns user and credential storage, must persist the updated credential before logging in, and should gate registration and revocation behind password confirmation on sensitive accounts.
- Design defaults chosen by builder: user verification required, discoverable credentials required, challenge TTL 300s, ceremony timeout 60s, at most 10 credentials per account, generic public error message.

## Needs from user

- Approve ship (publish 0.1.0, facade wiring, push) when ready. Nothing shipped yet.
- Confirm the narrow-verifier choice over webauthn-rs, and the design defaults above.
- A real-device smoke test (one platform passkey registration and login) before calling it production-proven.
