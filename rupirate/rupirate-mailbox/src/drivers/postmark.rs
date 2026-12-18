//! The Postmark driver: an inbound stream posting JSON to your
//! webhook.
//!
//! Postmark authenticates inbound webhooks with basic-auth
//! credentials in the webhook URL you configure. This driver
//! requires them: a delivery without the exact credentials is
//! refused before parsing. There is no unverified mode.

use crate::drivers::{
    decode_attachment, enforce_limits, json_object, json_text, verify_basic_auth, DriverFuture,
    MailboxDriver,
};
use crate::email::{
    sanitize_headers, sanitize_text, AuthenticationResults, InboundEmail, MailAddress,
    MAX_SUBJECT_BYTES,
};
use crate::error::MailboxError;
use crate::request::{Limits, WebhookRequest};
use crate::secret::Secret;

/// Postmark inbound streams.
pub struct Postmark {
    username: String,
    password: Secret,
}

impl std::fmt::Debug for Postmark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Postmark")
            .field("username", &self.username)
            .field("password", &self.password)
            .finish()
    }
}

impl Postmark {
    /// Build the driver with the basic-auth credentials from
    /// your Postmark webhook URL
    /// (`https://username:password@your-app.example/mailbox/inbound`).
    ///
    /// # Errors
    ///
    /// [`MailboxError::Configuration`] for an empty username or
    /// password.
    pub fn new(username: &str, password: &str) -> Result<Self, MailboxError> {
        let username = username.trim();
        if username.is_empty()
            || username.len() > 256
            || username.chars().any(|c| c.is_control() || c == ':')
        {
            return Err(MailboxError::Configuration(
                "postmark webhook username is empty or malformed",
            ));
        }
        Ok(Self {
            username: username.to_string(),
            password: Secret::new(password)?,
        })
    }
}

fn address_list(
    object: &serde_json::Map<String, serde_json::Value>,
    field: &str,
) -> Vec<MailAddress> {
    let Some(entries) = object.get(field).and_then(|value| value.as_array()) else {
        return Vec::new();
    };
    entries
        .iter()
        .take(100)
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            let email = json_text(entry, "Email")?;
            let name = json_text(entry, "Name").unwrap_or_default();
            if name.trim().is_empty() {
                MailAddress::parse(email)
            } else {
                MailAddress::parse(&format!("{name} <{email}>"))
            }
        })
        .collect()
}

impl MailboxDriver for Postmark {
    fn name(&self) -> &'static str {
        "postmark"
    }

    fn parse<'a>(&'a self, request: &'a WebhookRequest, limits: &'a Limits) -> DriverFuture<'a> {
        Box::pin(async move {
            verify_basic_auth(request, &self.username, &self.password)?;
            let object = json_object(request.body())?;

            let from = object
                .get("FromFull")
                .and_then(|value| value.as_object())
                .and_then(|full| {
                    let email = json_text(full, "Email")?;
                    let name = json_text(full, "Name").unwrap_or_default();
                    if name.trim().is_empty() {
                        MailAddress::parse(email)
                    } else {
                        MailAddress::parse(&format!("{name} <{email}>"))
                    }
                })
                .or_else(|| json_text(&object, "From").and_then(MailAddress::parse))
                .ok_or(MailboxError::MalformedPayload("missing sender"))?;
            let mut to = address_list(&object, "ToFull");
            if to.is_empty() {
                if let Some(raw) = json_text(&object, "To") {
                    to = MailAddress::parse_list(raw);
                }
            }
            if let Some(original) = json_text(&object, "OriginalRecipient") {
                if let Some(address) = MailAddress::parse(original) {
                    if !to.contains(&address) {
                        to.push(address);
                    }
                }
            }
            if to.is_empty() {
                return Err(MailboxError::MalformedPayload("missing recipient"));
            }
            let headers = sanitize_headers(
                object
                    .get("Headers")
                    .and_then(|value| value.as_array())
                    .map(|headers| {
                        headers
                            .iter()
                            .filter_map(|header| {
                                let header = header.as_object()?;
                                Some((
                                    json_text(header, "Name")?.to_string(),
                                    json_text(header, "Value")?.to_string(),
                                ))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            );
            let reply_to = headers
                .iter()
                .find(|(name, _)| name == "reply-to")
                .and_then(|(_, value)| MailAddress::parse(value));
            let mut attachments = Vec::new();
            if let Some(entries) = object.get("Attachments").and_then(|value| value.as_array()) {
                if entries.len() > limits.max_attachments {
                    return Err(MailboxError::TooLarge("attachment count"));
                }
                for entry in entries {
                    let entry = entry
                        .as_object()
                        .ok_or(MailboxError::MalformedPayload("attachment shape"))?;
                    let filename = json_text(entry, "Name").unwrap_or("attachment");
                    let content_type = json_text(entry, "ContentType").unwrap_or_default();
                    let content = json_text(entry, "Content").unwrap_or_default();
                    attachments.push(decode_attachment(filename, content_type, content, limits)?);
                }
            }
            let email = InboundEmail {
                id: json_text(&object, "MessageID")
                    .map(|id| sanitize_text(id, 256))
                    .filter(|id| !id.is_empty()),
                provider: "postmark",
                from,
                to,
                cc: address_list(&object, "CcFull"),
                reply_to,
                subject: sanitize_text(
                    json_text(&object, "Subject").unwrap_or_default(),
                    MAX_SUBJECT_BYTES,
                ),
                text_body: json_text(&object, "TextBody").map(str::to_string),
                html_body: json_text(&object, "HtmlBody").map(str::to_string),
                headers,
                attachments,
                // Postmark does not report SPF/DKIM verdicts in
                // the inbound payload. None means not checked.
                authentication: AuthenticationResults::default(),
                spam_score: None,
            };
            enforce_limits(&email, limits)?;
            Ok(email)
        })
    }
}
