//! Passkeys: WebAuthn registration and passwordless authentication
//! for Laravel Rust.
//!
//! The framework provides the session guard, password flows, and
//! social login; it has no WebAuthn. This package is that missing
//! credential type, in the shape of `laravel/passkeys` rebuilt
//! natively, one concept per type:
//!
//! - [`Passkeys`] is the entry point, one accessor per concept.
//! - [`Registration`] and [`Authentication`] are the two ceremonies:
//!   options out to the browser, verified result back.
//! - [`RegistrationOptions`] and [`AuthenticationOptions`] build
//!   the exact WebAuthn JSON the browser consumes, with passkey
//!   defaults that configuration can strengthen but a ceremony
//!   cannot weaken.
//! - [`PendingRegistration`] and [`PendingAuthentication`] are the
//!   server-side challenge record: session-bound, expiring, and
//!   single-use, so a captured response cannot be replayed.
//! - [`StoredCredential`], [`Credentials`], and [`UserHandle`] are
//!   credential management: the row shape, uniqueness and capacity
//!   rules, and the opaque handle that keeps account identity off
//!   the authenticator.
//! - [`PasskeysConfig`] is the relying party identity, validated
//!   fail-closed at boot, and the audit events live in [`event`].
//!
//! It composes rather than duplicates: a verified
//! [`AuthenticatedPasskey`] hands the application an account handle,
//! and the framework guard (with `rupirate-fortify` flows around it)
//! owns the session login. No routes, no user table, no password
//! flow is reimplemented here.
//!
//! Fail closed throughout: challenges are 32 random bytes, accepted
//! once; origin and RP ID must match exactly; user verification is
//! required by default; attestation is `none` and anything else is
//! refused rather than trusted; only ES256 and Ed25519 are accepted;
//! a signature counter that goes backwards is a clone alarm, not a
//! retry. Signature verification is ring's; no cryptographic
//! primitive is implemented in this package.

pub mod authentication;
pub mod ceremony;
pub mod config;
pub mod credential;
pub mod error;
pub mod event;
pub mod options;
pub mod passkeys;
pub mod provider;
pub mod registration;

mod cbor;
mod encoding;
mod verify;

pub use authentication::{AuthenticatedPasskey, Authentication};
pub use ceremony::{PendingAuthentication, PendingRegistration};
pub use config::{PasskeysConfig, UserVerification};
pub use credential::{
    validate_credential_name, Algorithm, Credentials, MemoryCredentials, StoredCredential,
    UserHandle,
};
pub use error::PasskeyError;
pub use event::{PasskeyAuthenticated, PasskeyCloneDetected, PasskeyRegistered};
pub use options::{AuthenticationOptions, PasskeyUser, RegistrationOptions};
pub use passkeys::Passkeys;
pub use provider::PasskeysServiceProvider;
pub use registration::Registration;
