//! Honeypot — spam protection for forms.
//!
//! A `Honeypot` service renders a hidden field (that bots fill in) plus
//! a signed timestamp into a form; the `validate_honeypot` middleware
//! rejects submissions that fill the field, submit impossibly fast, or
//! carry a tampered/stale token. In the shape of Spatie Honeypot.

pub mod config;
pub mod event;
pub mod honeypot;
pub mod middleware;
pub mod provider;
pub mod responder;
pub mod rule;

pub use config::HoneypotConfig;
pub use event::SpamDetectedEvent;
pub use honeypot::{Fields, Honeypot, HoneypotError};
pub use middleware::{protect_against_spam, validate_honeypot};
pub use provider::HoneypotServiceProvider;
pub use responder::{BlankPageResponder, RedirectBackResponder, RejectSpam, SpamResponder};
pub use rule::HoneypotRule;
