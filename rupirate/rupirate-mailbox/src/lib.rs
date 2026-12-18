//! Mailbox: inbound email for Laravel Rust.
//!
//! The framework's mail is send-only. This package is the
//! receiving half, in the shape of beyondcode/laravel-mailbox
//! rebuilt natively: Mailgun, Postmark, SendGrid, Amazon SES,
//! and Resend as feature-gated drivers of one package. Each
//! driver verifies the provider's webhook (signature or
//! credentials, fail-closed, empty secrets refused), parses the
//! delivery into an [`InboundEmail`] under shared size limits,
//! and the [`Mailbox`] routes it by recipient, sender, or
//! subject to your handlers, deduplicated against provider
//! retries. Your own endpoint hands the framework request to
//! `Mailbox::receive_request`, which reads the exact raw body
//! and headers itself for JSON and form-encoded deliveries;
//! multipart providers (Mailgun, SendGrid) go through
//! [`WebhookRequest::form`] into `Mailbox::receive`.
//!
//! One concept per type: [`Mailbox`] is routing and
//! deduplication; [`InboundEmail`] and [`Attachment`] are the
//! message; the driver classes ([`Mailgun`], [`Postmark`],
//! [`SendGrid`], [`Ses`], [`Resend`]) are verification and
//! parsing per provider; [`DedupStore`] is where seen deliveries
//! live.
//!
//! Two honesty rules run through the package. A verified
//! webhook proves the provider sent the delivery, not that the
//! named sender sent the email: the `From` address is forgeable,
//! and [`AuthenticationResults`] carries the provider's
//! SPF/DKIM/DMARC verdicts for the cases that matter. And the
//! HTML body is untrusted markup from a stranger: rendering it
//! without a sanitizer is stored XSS, so the docs and the type
//! say so where you will see it.
//!
//! Replies go through the framework's mail
//! (`laravel::mail::to(..).send(..)`), with
//! [`InboundEmail::reply_recipient`] and
//! [`InboundEmail::reply_subject`] to address them. This package
//! receives; the framework sends.

pub mod config;
pub mod dedup;
pub mod drivers;
pub mod email;
pub mod error;
pub mod http;
pub mod mailbox;
#[cfg(feature = "ses")]
mod mime;
pub mod provider;
pub mod request;
pub mod secret;

pub use config::MailboxConfig;
pub use dedup::{DedupStore, InMemoryDedup};
pub use drivers::MailboxDriver;
#[cfg(feature = "mailgun")]
pub use drivers::Mailgun;
#[cfg(feature = "postmark")]
pub use drivers::Postmark;
#[cfg(feature = "resend")]
pub use drivers::Resend;
#[cfg(feature = "sendgrid")]
pub use drivers::SendGrid;
#[cfg(feature = "ses")]
pub use drivers::{CertFetcher, Ses};
pub use email::{Attachment, AuthVerdict, AuthenticationResults, InboundEmail, MailAddress};
pub use error::MailboxError;
pub use mailbox::{HandlerResult, MailHandler, Mailbox, Receipt};
pub use provider::MailboxServiceProvider;
pub use request::{Limits, RawFile, WebhookRequest, HARD_MAX_PAYLOAD_BYTES};
pub use secret::Secret;
