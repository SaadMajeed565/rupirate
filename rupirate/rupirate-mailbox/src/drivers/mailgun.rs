//! The Mailgun driver: routes posting to your webhook as
//! `multipart/form-data`.
//!
//! Verification is Mailgun's documented scheme: an HMAC-SHA256
//! hex signature over `timestamp` + `token`, keyed with the
//! webhook signing key, plus a freshness window on the
//! timestamp. The token doubles as the deduplication key, so a
//! replay inside the window is also caught.

use crate::drivers::{
    check_freshness, enforce_limits, verify_hmac_hex, DriverFuture, MailboxDriver,
};
use crate::email::{
    sanitize_headers, sanitize_text, Attachment, AuthVerdict, AuthenticationResults, InboundEmail,
    MailAddress, MAX_SUBJECT_BYTES,
};
use crate::error::MailboxError;
use crate::request::{Limits, WebhookRequest};
use crate::secret::Secret;

/// Mailgun inbound routes.
///
/// Build it with the webhook signing key from the Mailgun
/// dashboard (not the API key). The built-in endpoint accepts
/// form-encoded deliveries; Mailgun posts multipart, so extract
/// the fields and files in your own handler and pass a
/// [`WebhookRequest::form`] to `Mailbox::receive`, as the
/// documentation shows. Verification runs over the same fields
/// either way.
pub struct Mailgun {
    signing_key: Secret,
    tolerance_seconds: i64,
}

impl std::fmt::Debug for Mailgun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mailgun")
            .field("signing_key", &self.signing_key)
            .finish()
    }
}

impl Mailgun {
    /// # Errors
    ///
    /// [`MailboxError::Configuration`] for an empty or malformed
    /// signing key. There is no unverified mode.
    pub fn new(signing_key: &str) -> Result<Self, MailboxError> {
        Ok(Self {
            signing_key: Secret::new(signing_key)?,
            tolerance_seconds: 15 * 60,
        })
    }

    /// Set the timestamp freshness window in seconds (clamped to
    /// 60 seconds to 24 hours). The default is 15 minutes.
    #[must_use]
    pub fn with_tolerance_seconds(mut self, seconds: i64) -> Self {
        self.tolerance_seconds = seconds.clamp(60, 86_400);
        self
    }
}

impl MailboxDriver for Mailgun {
    fn name(&self) -> &'static str {
        "mailgun"
    }

    fn parse<'a>(&'a self, request: &'a WebhookRequest, limits: &'a Limits) -> DriverFuture<'a> {
        Box::pin(async move {
            // Verify before parsing anything else.
            let timestamp = request
                .field("timestamp")
                .ok_or(MailboxError::VerificationFailed)?;
            let token = request
                .field("token")
                .ok_or(MailboxError::VerificationFailed)?;
            let signature = request
                .field("signature")
                .ok_or(MailboxError::VerificationFailed)?;
            if token.is_empty() || token.len() > 256 {
                return Err(MailboxError::VerificationFailed);
            }
            if !verify_hmac_hex(
                self.signing_key.expose_bytes(),
                &[timestamp.as_bytes(), token.as_bytes()],
                signature,
            ) {
                return Err(MailboxError::VerificationFailed);
            }
            let timestamp_seconds: i64 = timestamp
                .trim()
                .parse()
                .map_err(|_| MailboxError::VerificationFailed)?;
            check_freshness(timestamp_seconds, self.tolerance_seconds)?;

            let from_raw = request
                .field("sender")
                .or_else(|| request.field("from"))
                .ok_or(MailboxError::MalformedPayload("missing sender"))?;
            let from = MailAddress::parse(from_raw)
                .ok_or(MailboxError::MalformedPayload("sender is not an address"))?;
            let mut to = Vec::new();
            if let Some(recipient) = request.field("recipient") {
                to.extend(MailAddress::parse_list(recipient));
            }
            if let Some(to_field) = request.field("To").or_else(|| request.field("to")) {
                for address in MailAddress::parse_list(to_field) {
                    if !to.contains(&address) {
                        to.push(address);
                    }
                }
            }
            if to.is_empty() {
                return Err(MailboxError::MalformedPayload("missing recipient"));
            }
            let headers = parse_message_headers(request.field("message-headers"));
            let reply_to = headers
                .iter()
                .find(|(name, _)| name == "reply-to")
                .and_then(|(_, value)| MailAddress::parse(value));
            let cc = request
                .field("Cc")
                .or_else(|| request.field("cc"))
                .map(MailAddress::parse_list)
                .unwrap_or_default();
            let mut attachments = Vec::new();
            for file in request.files() {
                if file.field.starts_with("attachment") {
                    attachments.push(Attachment::new(
                        &file.filename,
                        &file.content_type,
                        file.content.clone(),
                    ));
                }
            }
            let email = InboundEmail {
                id: Some(format!("mailgun-token:{token}")),
                provider: "mailgun",
                from,
                to,
                cc,
                reply_to,
                subject: sanitize_text(
                    request.field("subject").unwrap_or_default(),
                    MAX_SUBJECT_BYTES,
                ),
                text_body: request.field("body-plain").map(|body| body.to_string()),
                html_body: request.field("body-html").map(|body| body.to_string()),
                headers,
                attachments,
                authentication: AuthenticationResults {
                    spf: request.field("X-Mailgun-Spf").and_then(|value| {
                        AuthVerdict::parse(value.split_whitespace().next().unwrap_or_default())
                    }),
                    dkim: None,
                    dmarc: None,
                },
                spam_score: request
                    .field("X-Mailgun-Sscore")
                    .and_then(|value| value.trim().parse().ok()),
            };
            enforce_limits(&email, limits)?;
            Ok(email)
        })
    }
}

/// Mailgun sends the original headers as a JSON array of
/// `[name, value]` pairs in `message-headers`.
fn parse_message_headers(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(pairs) = value.as_array() else {
        return Vec::new();
    };
    sanitize_headers(pairs.iter().filter_map(|pair| {
        let pair = pair.as_array()?;
        let name = pair.first()?.as_str()?;
        let value = pair.get(1)?.as_str()?;
        Some((name.to_string(), value.to_string()))
    }))
}
