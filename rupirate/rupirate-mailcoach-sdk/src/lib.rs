//! Mailcoach — a Mailcoach API client for Laravel Rust, with an
//! optional framework mail transport.
//!
//! Manage email lists, subscribers, campaigns, templates, automation
//! mails, and transactional mail through Mailcoach's REST API (both
//! Mailcoach Cloud and self-hosted Mailcoach v6+), in the shape of
//! Spatie's `mailcoach-sdk-php` and Spatie's official Rust SDK.
//! Resource operations live behind concept accessors
//! (`mailcoach.lists_api()`, `mailcoach.campaigns_api()`, ...): one
//! name for every operation.
//!
//! With the non-default `mailer` feature, the crate also provides the
//! `mailcoach` mail transport (formerly the separate
//! `rupirate-mailcoach-mailer` crate): rendered email is posted to
//! `POST /api/transactional-mails/send`, saved templates are named with
//! `MailcoachOptions`, and attachments are base64-encoded into the
//! request. The API client and the transport share one configuration
//! section, one provider, and one HTTP core.
//!
//! There are no transport-level retries and no idempotency key: the
//! Mailcoach API docs say not to retry a send after a timeout, because
//! it may already have been accepted.

pub mod client;
pub mod concepts;
pub mod config;
pub mod error;
#[cfg(feature = "mailer")]
pub mod mailer;
pub mod options;
pub mod provider;
pub mod requests;
pub mod resources;

pub use client::{Mailcoach, MAX_TIMEOUT};
pub use concepts::{
    AutomationMails, Automations, Campaigns, Lists, Subscribers, Templates, Transactional,
};
#[allow(deprecated)]
pub use config::{MailcoachConfig, MailcoachSdkConfig};
pub use error::{
    ApiError, ApiErrorKind, ConfigError, DecodeError, Error, RetryAfter, DEFAULT_TIMEOUT,
};
#[cfg(feature = "mailer")]
pub use mailer::{
    build_payload_from, format_address, MailcoachOptions, MailcoachTransport, PayloadParts,
    MAX_ADDRESSES, MAX_ATTACHMENTS_BYTES, MAX_REPLACEMENTS, MAX_REPLACEMENTS_BYTES,
};
pub use options::ListOptions;
#[allow(deprecated)]
pub use provider::{MailcoachSdkServiceProvider, MailcoachServiceProvider};
pub use requests::{CreateCampaign, CreateSubscriber};
pub use resources::{
    AutomationMail, Campaign, CampaignBounce, CampaignClick, CampaignOpen, CampaignUnsubscribe,
    EmailList, Links, Meta, Paginated, Single, Subscriber, Tag, Template, TransactionalMail,
    TransactionalMailTemplate,
};
