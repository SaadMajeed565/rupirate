//! Mailcoach Mailer — transactional mail through Mailcoach.
//!
//! A `mailcoach` mail transport that posts rendered email to Mailcoach's
//! `POST /api/transactional-mails/send` endpoint, in the shape of
//! Spatie's Mailcoach Mailer (and Spatie's official Rust mailer).
//! Mailables can name a saved Mailcoach template with
//! [`MailcoachOptions`], fill its placeholders with `replacements`,
//! and attach files, which are base64-encoded into the request.
//!
//! There are no transport-level retries and no idempotency key: the
//! Mailcoach API docs say not to retry a send after a timeout, because
//! it may already have been accepted.

pub mod commands;
pub mod config;
pub mod provider;
pub mod transport;

pub use config::MailcoachMailerConfig;
pub use provider::MailcoachMailerServiceProvider;
pub use transport::{
    build_payload, format_address, MailcoachOptions, MailcoachTransport, DEFAULT_TIMEOUT,
    MAX_ATTACHMENTS_BYTES,
};
