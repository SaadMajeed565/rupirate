//! CSP — Content-Security-Policy headers for Laravel Rust.
//!
//! The framework's security middleware sends `X-Frame-Options` and
//! `X-Content-Type-Options`, and its view layer can carry a CSP
//! nonce, but nothing emits a `Content-Security-Policy` header.
//! This package builds one: a [`CspPolicy`] of [`Directive`]s and
//! [`Source`]s, a fresh [`Nonce`] per request handed to the
//! framework's own nonce storage, report-only mode, and violation
//! reporting through `report-uri` and `report-to`.
//!
//! Attach [`add_csp_headers`] for the configured policy (the
//! [`CspPolicy::basic`] preset by default), or build a policy in
//! code and attach it with [`add_csp_policy`]. In the shape of
//! Spatie's `laravel-csp`, rebuilt natively: directives and keywords
//! are enums, and every string that reaches the header is validated
//! when it is constructed, so a value from user input cannot break
//! out of its directive.

pub mod config;
pub mod directive;
pub mod middleware;
pub mod nonce;
pub mod policy;
pub mod provider;
pub mod source;

pub use config::CspConfig;
pub use directive::{Directive, SandboxToken};
pub use middleware::{add_csp_headers, add_csp_policy};
pub use nonce::{Nonce, NONCE_LENGTH};
pub use policy::CspPolicy;
pub use provider::CspServiceProvider;
pub use source::{HashAlgorithm, Keyword, Source};
