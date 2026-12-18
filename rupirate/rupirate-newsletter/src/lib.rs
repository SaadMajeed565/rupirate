//! Newsletter: mailing-list management for Laravel Rust.
//!
//! The framework's mail is transactional only: it sends to
//! addresses you name, and knows nothing about lists, consent, or
//! unsubscribes. This package is that layer, in the shape of
//! spatie/laravel-newsletter rebuilt natively: Mailchimp,
//! MailerLite, Brevo, and Mailcoach as feature-gated drivers of
//! one package, behind one subscription API.
//!
//! One concept per type: [`Newsletter`] is the configured service;
//! [`Lists`] and [`Subscribers`] are its concept classes;
//! [`Mailchimp`], [`MailerLite`], [`Brevo`], and [`Mailcoach`]
//! are the provider drivers; [`SubscribeOptions`] is how one
//! subscribe should happen, double opt-in included;
//! [`NewsletterFake`] is the recording transport for tests.
//!
//! Consent semantics fail closed. A double opt-in subscribe
//! leaves the subscriber pending, never reported subscribed; a
//! provider that cannot do what was asked (tags where there are
//! no tags) returns an error instead of silently dropping it;
//! unsubscribe is idempotent and never deletes. API keys travel
//! in headers only and never appear in errors, logs, or `Debug`
//! output. Provider endpoints are fixed constants (Mailcoach's
//! self-hosted base URL is validated), redirects are never
//! followed, and responses are size-capped.
//!
//! For Mailcoach campaigns, templates, and automations, use
//! `rupirate-mailcoach-sdk` alongside this package: list
//! membership lives here, the rest of Mailcoach lives there.

pub mod address;
pub mod config;
pub mod drivers;
pub mod error;
pub mod newsletter;
pub mod provider;
pub mod secret;
pub mod transport;
pub mod types;

pub use address::{EmailAddress, ListId};
pub use config::NewsletterConfig;
#[cfg(feature = "brevo")]
pub use drivers::Brevo;
#[cfg(feature = "mailchimp")]
pub use drivers::Mailchimp;
#[cfg(feature = "mailcoach")]
pub use drivers::Mailcoach;
#[cfg(feature = "mailerlite")]
pub use drivers::MailerLite;
pub use drivers::{NewsletterDriver, DEFAULT_TIMEOUT};
pub use error::NewsletterError;
pub use newsletter::{Lists, Newsletter, Subscribers};
pub use provider::NewsletterServiceProvider;
pub use secret::ApiKey;
pub use transport::{
    FrameworkTransport, NewsletterFake, NewsletterTransport, ProviderAnswer, ProviderCall,
    MAX_RESPONSE_BYTES,
};
pub use types::{MailingList, SubscribeOptions, Subscriber, SubscriberStatus};
