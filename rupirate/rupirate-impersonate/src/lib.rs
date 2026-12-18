//! Impersonate — admin "log in as user" for Laravel Rust.
//!
//! Support and admin work often needs to see what a user sees.
//! This package lets an authorized user take an impersonation of
//! another user and leave it again, in the shape of
//! `lab404/laravel-impersonate` rebuilt natively and fail-closed:
//! nobody impersonates by default, impersonations do not nest, an
//! admin cannot become another admin by impersonating them, and
//! every take, leave, and refusal dispatches an audit event.
//!
//! It is built on the framework's session guard, never around it.
//! Taking logs the target in with `Auth::login`, so the session
//! gets a new ID and no remember cookie is set for the target;
//! leaving logs the impersonator back in the same way. One concept
//! per type: [`Impersonation`] takes, leaves, and inspects;
//! [`CanImpersonate`] and [`CanBeImpersonated`] are the permission
//! hooks; [`protect_from_impersonation`] keeps impersonated
//! sessions out of sensitive routes, [`ExpireImpersonation`]
//! ends impersonations that run past their TTL, and the events
//! in [`event`] are the audit trail.

pub mod config;
pub mod error;
pub mod event;
pub mod impersonation;
pub mod middleware;
pub mod policy;
pub mod provider;

pub use config::ImpersonateConfig;
pub use error::ImpersonateError;
pub use event::{ImpersonationDenied, ImpersonationLeft, ImpersonationStarted};
pub use impersonation::{Impersonation, ImpersonationState};
pub use middleware::{protect_from_impersonation, ExpireImpersonation};
pub use policy::{CanBeImpersonated, CanImpersonate};
pub use provider::ImpersonateServiceProvider;
