//! Typed request bodies for creating subscribers and campaigns.
//!
//! Create and update methods also accept plain JSON values or any
//! serializable application struct; these types are the convenient,
//! documented shape.

use serde_json::Value;

/// A typed request body for creating a subscriber.
///
/// ```rust
/// use rupirate_mailcoach_sdk::CreateSubscriber;
///
/// let body = CreateSubscriber::new("john@example.com")
///     .first_name("John")
///     .tag("newsletter")
///     .skip_confirmation(true);
/// ```
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CreateSubscriber {
    /// Subscriber email address (required).
    pub email: String,
    /// First name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    /// Last name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    /// Tags to attach on subscribe.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Custom attributes (sent as `extra_attributes`).
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub extra_attributes: std::collections::HashMap<String, Value>,
    /// Skip the confirmation mail. Only use when you already have the
    /// subscriber's consent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_confirmation: Option<bool>,
    /// Reject the subscribe when the address is already on the list instead
    /// of updating it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

impl CreateSubscriber {
    /// Start a subscriber body with the required email address.
    pub fn new(email: impl Into<String>) -> Self {
        Self {
            email: email.into(),
            ..Self::default()
        }
    }

    /// Set the first name.
    pub fn first_name(mut self, first_name: impl Into<String>) -> Self {
        self.first_name = Some(first_name.into());
        self
    }

    /// Set the last name.
    pub fn last_name(mut self, last_name: impl Into<String>) -> Self {
        self.last_name = Some(last_name.into());
        self
    }

    /// Attach one tag on subscribe.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.push(tag.into());
        self
    }

    /// Attach several tags on subscribe.
    pub fn tags(mut self, tags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    /// Set one custom attribute (sent as `extra_attributes`).
    pub fn extra_attribute(mut self, name: impl Into<String>, value: Value) -> Self {
        self.extra_attributes.insert(name.into(), value);
        self
    }

    /// Skip the confirmation mail (`skip_confirmation`).
    pub fn skip_confirmation(mut self, skip: bool) -> Self {
        self.skip_confirmation = Some(skip);
        self
    }

    /// Reject the subscribe when the address is already on the list.
    pub fn strict(mut self, strict: bool) -> Self {
        self.strict = Some(strict);
        self
    }

    /// Check the required fields before sending: a plausible email,
    /// bounded tags and attributes. The client accepts any serializable
    /// body, so it cannot run this for you; call it when building the
    /// body from untrusted input.
    pub fn validate(&self) -> Result<(), crate::Error> {
        if !self.email.contains('@')
            || self
                .email
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == ',')
        {
            return Err(crate::Error::InvalidIdentifier(self.email.clone()));
        }
        if self.tags.len() > 100 || self.extra_attributes.len() > 100 {
            return Err(crate::Error::InvalidIdentifier(
                "tags and extra_attributes hold at most 100 entries each".to_string(),
            ));
        }
        Ok(())
    }
}

/// A typed request body for creating a campaign draft.
///
/// ```rust
/// use rupirate_mailcoach_sdk::CreateCampaign;
///
/// let draft = CreateCampaign {
///     subject: Some("Newsletter #13".into()),
///     template_uuid: Some("template-uuid".into()),
///     ..CreateCampaign::new("Newsletter #13", "list-uuid")
/// };
/// ```
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CreateCampaign {
    /// Campaign name (required).
    pub name: String,
    /// UUID of the email list to send to (required).
    pub email_list_uuid: String,
    /// Email subject.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Sender email address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_email: Option<String>,
    /// Sender name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_name: Option<String>,
    /// UUID of the template to render, when using a template.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_uuid: Option<String>,
    /// Raw HTML content, when not using a template.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// Template field values (`title`, `content`, ...).
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub fields: std::collections::HashMap<String, Value>,
}

impl CreateCampaign {
    /// Start a campaign body with the required name and list UUID.
    pub fn new(name: impl Into<String>, email_list_uuid: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            email_list_uuid: email_list_uuid.into(),
            ..Self::default()
        }
    }

    /// Set one template field value.
    pub fn field(mut self, name: impl Into<String>, value: Value) -> Self {
        self.fields.insert(name.into(), value);
        self
    }

    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    pub fn from_email(mut self, from_email: impl Into<String>) -> Self {
        self.from_email = Some(from_email.into());
        self
    }

    pub fn from_name(mut self, from_name: impl Into<String>) -> Self {
        self.from_name = Some(from_name.into());
        self
    }

    pub fn template_uuid(mut self, template_uuid: impl Into<String>) -> Self {
        self.template_uuid = Some(template_uuid.into());
        self
    }

    pub fn html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }

    /// Check the required fields before sending. See
    /// [`CreateSubscriber::validate`] for why this is yours to call.
    pub fn validate(&self) -> Result<(), crate::Error> {
        if self.name.trim().is_empty() || self.email_list_uuid.trim().is_empty() {
            return Err(crate::Error::InvalidIdentifier(
                "campaign name and email_list_uuid are required".to_string(),
            ));
        }
        if self.fields.len() > 100 {
            return Err(crate::Error::InvalidIdentifier(
                "fields hold at most 100 entries".to_string(),
            ));
        }
        Ok(())
    }
}
