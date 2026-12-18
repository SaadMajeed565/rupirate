#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! The subscription vocabulary shared by every driver.

use crate::address::{
    validate_merge_key, validate_tags, validate_text, EmailAddress, ListId, MAX_MERGE_FIELDS,
};
use crate::error::NewsletterError;

/// Where a subscriber stands on a list, in provider-neutral terms.
///
/// The variants that matter for correctness are `Subscribed` and
/// `Pending`: a pending (double opt-in, unconfirmed) subscriber
/// must not be mailed as if subscribed, and this package never
/// reports one as the other. A provider status this package does
/// not recognize becomes `Unknown` with the sanitized provider
/// word, never a guessed `Subscribed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscriberStatus {
    Subscribed,
    /// Double opt-in started; confirmation not yet received.
    Pending,
    Unsubscribed,
    /// The provider removed the address after bounces or abuse
    /// complaints (Mailchimp `cleaned`, Brevo blacklisted).
    Cleaned,
    Archived,
    Unknown(String),
}

impl SubscriberStatus {
    /// Whether this subscriber may be sent campaign mail.
    #[must_use]
    pub fn is_subscribed(&self) -> bool {
        matches!(self, Self::Subscribed)
    }
}

/// One subscriber on one list, as the provider reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscriber {
    pub email: EmailAddress,
    pub list_id: ListId,
    pub status: SubscriberStatus,
    /// The provider's own identifier for this subscriber, when it
    /// has one (a Mailcoach UUID, a MailerLite or Brevo id, a
    /// Mailchimp member hash).
    pub provider_id: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    /// Tags on this subscriber, when the provider reports them.
    /// Empty can mean "no tags" or "this driver does not read
    /// tags back"; the documentation says which per provider.
    pub tags: Vec<String>,
}

/// One mailing list (audience, group) at the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailingList {
    pub id: ListId,
    pub name: String,
    /// Member count when the provider reports one.
    pub member_count: Option<u64>,
}

/// How one subscribe should happen.
///
/// Defaults are the safe, explicit-consent shape: single opt-in
/// only because the caller asked to subscribe, update an existing
/// subscriber instead of erroring, no tags, no merge fields. Set
/// [`SubscribeOptions::double_opt_in`] (or call
/// `subscribe_pending`) when the address has not confirmed: the
/// provider then sends its confirmation email and the subscriber
/// stays `Pending` until they click.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubscribeOptions {
    double_opt_in: bool,
    update_existing: bool,
    first_name: Option<String>,
    last_name: Option<String>,
    tags: Vec<String>,
    merge_fields: Vec<(String, String)>,
}

impl SubscribeOptions {
    #[must_use]
    pub fn new() -> Self {
        Self {
            update_existing: true,
            ..Self::default()
        }
    }

    /// Require the provider's confirmation email before the
    /// subscriber counts as subscribed. On a provider that cannot
    /// do this with the given configuration the subscribe fails
    /// closed instead of silently becoming single opt-in.
    #[must_use]
    pub fn double_opt_in(mut self, yes: bool) -> Self {
        self.double_opt_in = yes;
        self
    }

    /// Update an existing subscriber's fields (the default), or
    /// fail if the address is already on the list. Providers that
    /// always upsert refuse `false` as unsupported rather than
    /// pretending they checked.
    #[must_use]
    pub fn update_existing(mut self, yes: bool) -> Self {
        self.update_existing = yes;
        self
    }

    #[must_use]
    pub fn first_name(mut self, name: impl Into<String>) -> Self {
        self.first_name = Some(name.into());
        self
    }

    #[must_use]
    pub fn last_name(mut self, name: impl Into<String>) -> Self {
        self.last_name = Some(name.into());
        self
    }

    /// Tags to apply as part of the subscribe. A provider without
    /// tags refuses the subscribe instead of dropping them.
    #[must_use]
    pub fn tags(mut self, tags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }

    /// One custom field (`FNAME`-style key, text value). Keys and
    /// values are validated before anything is sent.
    #[must_use]
    pub fn merge_field(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.merge_fields.push((key.into(), value.into()));
        self
    }

    pub(crate) fn is_double_opt_in(&self) -> bool {
        self.double_opt_in
    }

    pub(crate) fn updates_existing(&self) -> bool {
        self.update_existing
    }

    /// Validate everything and return the cleaned pieces. Drivers
    /// call this before building any request, so an invalid option
    /// never reaches the network.
    pub(crate) fn validated(&self) -> Result<ValidatedSubscribe, NewsletterError> {
        if self.merge_fields.len() > MAX_MERGE_FIELDS {
            return Err(NewsletterError::InvalidInput("merge field list"));
        }
        let mut merge_fields = Vec::new();
        for (key, value) in &self.merge_fields {
            merge_fields.push((
                validate_merge_key(key)?,
                validate_text(value, "merge field value")?,
            ));
        }
        let first_name = match &self.first_name {
            Some(name) => {
                let name = validate_text(name, "first name")?;
                (!name.is_empty()).then_some(name)
            }
            None => None,
        };
        let last_name = match &self.last_name {
            Some(name) => {
                let name = validate_text(name, "last name")?;
                (!name.is_empty()).then_some(name)
            }
            None => None,
        };
        Ok(ValidatedSubscribe {
            first_name,
            last_name,
            tags: validate_tags(&self.tags)?,
            merge_fields,
        })
    }
}

/// [`SubscribeOptions`] after validation, for drivers.
pub(crate) struct ValidatedSubscribe {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub tags: Vec<String>,
    pub merge_fields: Vec<(String, String)>,
}
