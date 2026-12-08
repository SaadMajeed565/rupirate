//! Resources returned by the Mailcoach API: email lists, subscribers,
//! campaigns, templates, automation mails, transactional mails, and
//! campaign statistics. Unknown fields are kept in `extra` so the API can
//! grow without breaking the client.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// An email list in Mailcoach.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmailList {
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub active_subscribers_count: u32,
    #[serde(default)]
    pub campaigns_feed_enabled: bool,
    #[serde(default)]
    pub default_from_email: Option<String>,
    #[serde(default)]
    pub default_from_name: Option<String>,
    #[serde(default)]
    pub default_reply_to_mail: Option<String>,
    #[serde(default)]
    pub allow_form_subscriptions: bool,
    #[serde(default)]
    pub honeypot_field: Option<String>,
    #[serde(default)]
    pub redirect_after_subscribed: Option<String>,
    #[serde(default)]
    pub redirect_after_already_subscribed: Option<String>,
    #[serde(default)]
    pub redirect_after_subscription_pending: Option<String>,
    #[serde(default)]
    pub redirect_after_unsubscribed: Option<String>,
    #[serde(default)]
    pub requires_confirmation: bool,
    #[serde(default)]
    pub confirmation_mail_subject: Option<String>,
    #[serde(default)]
    pub confirmation_mail_content: Option<String>,
    #[serde(default)]
    pub confirmation_mailable_class: Option<String>,
    #[serde(default)]
    pub campaign_mailer: Option<String>,
    #[serde(default)]
    pub automation_mailer: Option<String>,
    #[serde(default)]
    pub transactional_mailer: Option<String>,
    #[serde(default)]
    pub report_recipients: Option<String>,
    #[serde(default)]
    pub report_campaign_sent: bool,
    #[serde(default)]
    pub report_campaign_summary: bool,
    #[serde(default)]
    pub report_email_list_summary: bool,
    #[serde(default)]
    pub email_list_summary_sent_at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// A subscriber of an email list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Subscriber {
    pub uuid: String,
    #[serde(default)]
    pub email_list_uuid: Option<String>,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    /// `subscribed`, `unsubscribed`, `unconfirmed`, ...
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Custom attributes sent as `extra_attributes`.
    #[serde(default)]
    pub extra_attributes: HashMap<String, Value>,
    /// When the subscriber confirmed, if ever.
    #[serde(default)]
    pub subscribed_at: Option<String>,
    /// When the subscriber unsubscribed, if ever.
    #[serde(default)]
    pub unsubscribed_at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

impl Subscriber {
    /// Whether the subscriber is currently subscribed: confirmed and not
    /// unsubscribed.
    pub fn is_subscribed(&self) -> bool {
        self.subscribed_at.is_some() && self.unsubscribed_at.is_none()
    }

    /// Whether the subscriber is still waiting for confirmation.
    pub fn is_unconfirmed(&self) -> bool {
        self.subscribed_at.is_none() && self.unsubscribed_at.is_none()
    }
}

/// A campaign (one email message sent to a list or segment).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Campaign {
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub subject: Option<String>,
    /// `draft`, `sending`, `sent`, ...
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub email_list_uuid: Option<String>,
    #[serde(default)]
    pub from_email: Option<String>,
    #[serde(default)]
    pub from_name: Option<String>,
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub mailable_class: Option<String>,
    #[serde(default)]
    pub utm_tags: bool,
    #[serde(default)]
    pub sent_to_number_of_subscribers: u32,
    #[serde(default)]
    pub segment_class: Option<String>,
    #[serde(default)]
    pub segment_description: Option<String>,
    #[serde(default)]
    pub open_count: u32,
    #[serde(default)]
    pub unique_open_count: u32,
    #[serde(default)]
    pub open_rate: f64,
    #[serde(default)]
    pub click_count: u32,
    #[serde(default)]
    pub unique_click_count: u32,
    #[serde(default)]
    pub click_rate: f64,
    #[serde(default)]
    pub unsubscribe_count: u32,
    #[serde(default)]
    pub unsubscribe_rate: f64,
    #[serde(default)]
    pub bounce_count: u32,
    #[serde(default)]
    pub bounce_rate: f64,
    #[serde(default)]
    pub sent_at: Option<String>,
    #[serde(default)]
    pub statistics_calculated_at: Option<String>,
    #[serde(default)]
    pub scheduled_at: Option<String>,
    #[serde(default)]
    pub last_modified_at: Option<String>,
    #[serde(default)]
    pub summary_mail_sent_at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub structured_html: Option<String>,
    #[serde(default)]
    pub email_html: Option<String>,
    #[serde(default)]
    pub webview_html: Option<String>,
    #[serde(default)]
    pub template_uuid: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// A tag on an email list. Tags are created on a list, then attached to
/// subscribers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tag {
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub email_list_uuid: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// A template: reusable campaign content.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Template {
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub structured_html: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// An automation mail: one email step inside an automation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AutomationMail {
    pub uuid: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub template_uuid: Option<String>,
    #[serde(default)]
    pub from_email: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub structured_html: Option<String>,
    #[serde(default)]
    pub email_html: Option<String>,
    #[serde(default)]
    pub webview_html: Option<String>,
    #[serde(default)]
    pub fields: HashMap<String, Value>,
    #[serde(default)]
    pub mailable_class: Option<String>,
    #[serde(default)]
    pub utm_tags: bool,
    #[serde(default)]
    pub add_subscriber_tags: bool,
    #[serde(default)]
    pub add_subscriber_link_tags: bool,
    #[serde(default)]
    pub sent_to_number_of_subscribers: u32,
    #[serde(default)]
    pub open_count: u32,
    #[serde(default)]
    pub unique_open_count: u32,
    #[serde(default)]
    pub open_rate: f64,
    #[serde(default)]
    pub click_count: u32,
    #[serde(default)]
    pub unique_click_count: u32,
    #[serde(default)]
    pub click_rate: f64,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// A sent transactional mail (log item).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransactionalMail {
    pub uuid: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub from: String,
    /// One address, or several.
    #[serde(default)]
    pub to: Value,
    #[serde(default)]
    pub cc: Value,
    #[serde(default)]
    pub bcc: Value,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// A transactional mail template: a named template with fixed recipients.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransactionalMailTemplate {
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    /// One address, or several.
    #[serde(default)]
    pub to: Value,
    #[serde(default)]
    pub cc: Value,
    #[serde(default)]
    pub bcc: Value,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub store_mail: bool,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// One open of a campaign, grouped per subscriber.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CampaignOpen {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub subscriber_email_list_uuid: String,
    #[serde(default)]
    pub subscriber_uuid: String,
    #[serde(default)]
    pub subscriber_email: String,
    #[serde(default)]
    pub open_count: u32,
    #[serde(default)]
    pub first_opened_at: String,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// One clicked link of a campaign, grouped per URL.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CampaignClick {
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub unique_click_count: u32,
    #[serde(default)]
    pub click_count: u32,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// One unsubscribe caused by a campaign.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CampaignUnsubscribe {
    #[serde(default)]
    pub campaign_uuid: String,
    #[serde(default)]
    pub subscriber_uuid: String,
    #[serde(default)]
    pub subscriber_email: String,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// One bounce caused by a campaign.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CampaignBounce {
    #[serde(default)]
    pub subscriber_uuid: String,
    #[serde(default)]
    pub subscriber_email_list_uuid: String,
    #[serde(default)]
    pub subscriber_email: String,
    #[serde(default)]
    pub bounce_count: u32,
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default, flatten)]
    pub extra: HashMap<String, Value>,
}

/// A paginated list response from the Mailcoach API, in the shape the
/// API returns (`data` + `links.next` + `meta`).
///
/// The explicit `bound` keeps the derived `Deserialize` from demanding
/// `T: Default` (an imperfect-derive artifact of the `#[serde(default)]`
/// fields); only `T: Deserialize` is needed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Paginated<T> {
    #[serde(default)]
    pub data: Vec<T>,
    #[serde(default)]
    pub links: Links,
    #[serde(default)]
    pub meta: Meta,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Links {
    #[serde(default)]
    pub first: Option<String>,
    #[serde(default)]
    pub last: Option<String>,
    #[serde(default)]
    pub prev: Option<String>,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub current_page: u32,
    #[serde(default)]
    pub last_page: u32,
    #[serde(default)]
    pub per_page: u32,
    #[serde(default)]
    pub total: u32,
}

impl<T> Paginated<T> {
    /// The URL of the next page, if the API reports one.
    pub fn next_url(&self) -> Option<&str> {
        self.links.next.as_deref()
    }

    /// The URL of the previous page, if the API reports one.
    pub fn prev_url(&self) -> Option<&str> {
        self.links.prev.as_deref()
    }

    /// The current page number.
    pub fn current_page(&self) -> u32 {
        self.meta.current_page
    }

    /// The total number of results across all pages.
    pub fn total(&self) -> u32 {
        self.meta.total
    }
}

/// A single resource response from the Mailcoach API (`{ "data": ... }`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Single<T> {
    pub data: T,
}
