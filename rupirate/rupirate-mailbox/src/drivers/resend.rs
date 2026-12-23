//! The Resend driver: `email.received` webhooks signed with
//! Svix.
//!
//! Verification is the Svix scheme Resend uses: an HMAC-SHA256
//! base64 signature over `{svix-id}.{svix-timestamp}.{body}`,
//! keyed with the base64-decoded `whsec_` secret, plus a
//! freshness window. The `svix-id` is the deduplication key.
//!
//! Resend's received-email webhook carries metadata (sender,
//! recipients, subject, attachment names), not bodies. The
//! parsed email therefore has no text or HTML body; fetch the
//! full message from Resend's receiving API with the
//! `provider_id` in [`InboundEmail::id`] when you need it. That
//! is the escape hatch, stated plainly instead of faked.

use base64::Engine;

use crate::drivers::{
    check_freshness, enforce_limits, json_object, json_text, verify_hmac_base64, DriverFuture,
    MailboxDriver,
};
use crate::email::{
    sanitize_text, AuthenticationResults, InboundEmail, MailAddress, MAX_SUBJECT_BYTES,
};
use crate::error::MailboxError;
use crate::request::{Limits, WebhookRequest};
use crate::secret::Secret;

/// Resend inbound email (`email.received`).
pub struct Resend {
    secret: Secret,
    key: Vec<u8>,
    tolerance_seconds: i64,
}

impl std::fmt::Debug for Resend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resend")
            .field("secret", &self.secret)
            .finish()
    }
}

impl Resend {
    /// Build the driver with the webhook signing secret
    /// (`whsec_...` from the Resend dashboard).
    ///
    /// # Errors
    ///
    /// [`MailboxError::Configuration`] for an empty secret or a
    /// `whsec_` value that is not base64.
    pub fn new(signing_secret: &str) -> Result<Self, MailboxError> {
        let secret = Secret::new(signing_secret)?;
        let key = match secret.expose().strip_prefix("whsec_") {
            Some(encoded) => base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|_| {
                    MailboxError::Configuration("resend signing secret is not valid base64")
                })?,
            None => secret.expose_bytes().to_vec(),
        };
        if key.len() < 16 {
            return Err(MailboxError::Configuration(
                "resend signing secret is too short",
            ));
        }
        Ok(Self {
            secret,
            key,
            tolerance_seconds: 5 * 60,
        })
    }
}

impl MailboxDriver for Resend {
    fn name(&self) -> &'static str {
        "resend"
    }

    fn parse<'a>(&'a self, request: &'a WebhookRequest, limits: &'a Limits) -> DriverFuture<'a> {
        Box::pin(async move {
            // Verify before parsing: Svix signs the raw body.
            let id = request
                .header("svix-id")
                .ok_or(MailboxError::VerificationFailed)?;
            let timestamp = request
                .header("svix-timestamp")
                .ok_or(MailboxError::VerificationFailed)?;
            let signatures = request
                .header("svix-signature")
                .ok_or(MailboxError::VerificationFailed)?;
            if id.is_empty() || id.len() > 256 {
                return Err(MailboxError::VerificationFailed);
            }
            // The header carries space-separated `v1,<signature>`
            // entries (key rotation); any one may match. The
            // entry count is capped first: each candidate costs
            // an HMAC over the body, so an unbounded header is a
            // CPU amplifier.
            if signatures.len() > 1024 || signatures.split_whitespace().count() > 4 {
                return Err(MailboxError::VerificationFailed);
            }
            let verified = signatures.split_whitespace().any(|entry| {
                entry.strip_prefix("v1,").is_some_and(|signature| {
                    verify_hmac_base64(
                        &self.key,
                        &[
                            id.as_bytes(),
                            b".",
                            timestamp.as_bytes(),
                            b".",
                            request.body(),
                        ],
                        signature,
                    )
                })
            });
            if !verified {
                return Err(MailboxError::VerificationFailed);
            }
            let timestamp_seconds: i64 = timestamp
                .trim()
                .parse()
                .map_err(|_| MailboxError::VerificationFailed)?;
            check_freshness(timestamp_seconds, self.tolerance_seconds)?;

            let object = json_object(request.body())?;
            let event_type = json_text(&object, "type").unwrap_or_default();
            if event_type != "email.received" {
                return Err(MailboxError::Ignored("not an email.received event"));
            }
            let data = object
                .get("data")
                .and_then(|value| value.as_object())
                .ok_or(MailboxError::MalformedPayload("missing data"))?;
            let from = json_text(data, "from")
                .and_then(MailAddress::parse)
                .ok_or(MailboxError::MalformedPayload("missing sender"))?;
            let address_array = |field: &str| -> Vec<MailAddress> {
                data.get(field)
                    .and_then(|value| value.as_array())
                    .map(|entries| {
                        entries
                            .iter()
                            .take(100)
                            .filter_map(|entry| entry.as_str().and_then(MailAddress::parse))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let to = address_array("to");
            if to.is_empty() {
                return Err(MailboxError::MalformedPayload("missing recipient"));
            }
            let email = InboundEmail {
                // The Svix delivery id deduplicates; the Resend
                // email id rides in a header for the API fetch.
                id: Some(id.to_string()),
                provider: "resend",
                from,
                to,
                cc: address_array("cc"),
                reply_to: None,
                subject: sanitize_text(
                    json_text(data, "subject").unwrap_or_default(),
                    MAX_SUBJECT_BYTES,
                ),
                text_body: None,
                html_body: None,
                headers: json_text(data, "email_id")
                    .map(|email_id| {
                        vec![(
                            "x-resend-email-id".to_string(),
                            sanitize_text(email_id, 256),
                        )]
                    })
                    .unwrap_or_default(),
                attachments: Vec::new(),
                authentication: AuthenticationResults::default(),
                spam_score: None,
            };
            enforce_limits(&email, limits)?;
            Ok(email)
        })
    }
}
