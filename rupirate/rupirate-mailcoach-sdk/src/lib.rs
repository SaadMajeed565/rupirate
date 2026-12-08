//! Mailcoach SDK — a Mailcoach API client for Laravel Rust.
//!
//! A port of Spatie's `mailcoach-sdk-php` (and of Spatie's official Rust
//! SDK): manage email lists, subscribers, campaigns, templates, automation
//! mails, and transactional mail through Mailcoach's REST API (both
//! Mailcoach Cloud and self-hosted Mailcoach v6+).

pub mod client;
pub mod config;
pub mod error;
pub mod options;
pub mod provider;
pub mod requests;
pub mod resources;

pub use client::Mailcoach;
pub use config::MailcoachSdkConfig;
pub use error::{ApiError, ApiErrorKind, ConfigError, DecodeError, Error, RetryAfter};
pub use options::ListOptions;
pub use provider::MailcoachSdkServiceProvider;
pub use requests::{CreateCampaign, CreateSubscriber};
pub use resources::{
    AutomationMail, Campaign, CampaignBounce, CampaignClick, CampaignOpen, CampaignUnsubscribe,
    EmailList, Links, Meta, Paginated, Single, Subscriber, Tag, Template, TransactionalMail,
    TransactionalMailTemplate,
};
