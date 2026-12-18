//! The SendGrid driver: Inbound Parse posting
//! `multipart/form-data` to your webhook.
//!
//! Inbound Parse authenticates with basic-auth credentials in
//! the webhook URL, and this driver requires them. When you also
//! configure SendGrid's signed-webhook public key, the ECDSA
//! signature over `timestamp + raw body` is verified as well;
//! that needs the raw body, so pass it with
//! [`WebhookRequest::with_body`] when your handler has it.

use base64::Engine;

use crate::drivers::{
    check_freshness, enforce_limits, read_tlv, verify_basic_auth, DriverFuture, MailboxDriver,
};
use crate::email::{
    sanitize_headers, sanitize_text, Attachment, AuthVerdict, AuthenticationResults, InboundEmail,
    MailAddress, MAX_SUBJECT_BYTES,
};
use crate::error::MailboxError;
use crate::request::{Limits, WebhookRequest};
use crate::secret::Secret;

/// SendGrid Inbound Parse.
pub struct SendGrid {
    username: String,
    password: Secret,
    /// The signed-webhook verification key (base64 SubjectPublic
    /// Key Info for an ECDSA P-256 key), when configured.
    public_key: Option<Vec<u8>>,
    tolerance_seconds: i64,
}

impl std::fmt::Debug for SendGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SendGrid")
            .field("username", &self.username)
            .field("password", &self.password)
            .field("signed_webhooks", &self.public_key.is_some())
            .finish()
    }
}

impl SendGrid {
    /// Build the driver with the basic-auth credentials from
    /// your Inbound Parse webhook URL.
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
                "sendgrid webhook username is empty or malformed",
            ));
        }
        Ok(Self {
            username: username.to_string(),
            password: Secret::new(password)?,
            public_key: None,
            tolerance_seconds: 15 * 60,
        })
    }

    /// Also verify SendGrid's signed-webhook ECDSA signature.
    /// The key is the base64 verification key from the SendGrid
    /// dashboard. A delivery with a missing or bad signature,
    /// or no raw body to verify over, is then refused.
    ///
    /// # Errors
    ///
    /// [`MailboxError::Configuration`] when the key is not
    /// base64 or is implausibly sized.
    pub fn with_signed_webhooks(mut self, public_key_base64: &str) -> Result<Self, MailboxError> {
        let key = base64::engine::general_purpose::STANDARD
            .decode(public_key_base64.trim())
            .map_err(|_| MailboxError::Configuration("sendgrid verification key is not base64"))?;
        // SendGrid publishes the key as SubjectPublicKeyInfo;
        // ring verifies against the uncompressed curve point
        // inside it. Accept either shape, refuse the rest.
        let point = if key.len() == 65 && key.first() == Some(&0x04) {
            key
        } else {
            extract_curve_point(&key).ok_or(MailboxError::Configuration(
                "sendgrid verification key is malformed",
            ))?
        };
        self.public_key = Some(point);
        Ok(self)
    }

    fn verify_signature(&self, request: &WebhookRequest) -> Result<(), MailboxError> {
        let Some(public_key) = &self.public_key else {
            return Ok(());
        };
        let signature = request
            .header("x-twilio-email-event-webhook-signature")
            .ok_or(MailboxError::VerificationFailed)?;
        let timestamp = request
            .header("x-twilio-email-event-webhook-timestamp")
            .ok_or(MailboxError::VerificationFailed)?;
        if request.body().is_empty() {
            // The signature covers the raw body. Without it there
            // is nothing to verify, and verification fails closed.
            return Err(MailboxError::VerificationFailed);
        }
        let signature = base64::engine::general_purpose::STANDARD
            .decode(signature.trim())
            .map_err(|_| MailboxError::VerificationFailed)?;
        let mut signed = Vec::with_capacity(timestamp.len() + request.body().len());
        signed.extend_from_slice(timestamp.as_bytes());
        signed.extend_from_slice(request.body());
        let key = ring::signature::UnparsedPublicKey::new(
            &ring::signature::ECDSA_P256_SHA256_ASN1,
            public_key,
        );
        key.verify(&signed, &signature)
            .map_err(|_| MailboxError::VerificationFailed)?;
        let timestamp_seconds: i64 = timestamp
            .trim()
            .parse()
            .map_err(|_| MailboxError::VerificationFailed)?;
        check_freshness(timestamp_seconds, self.tolerance_seconds)
    }
}

impl MailboxDriver for SendGrid {
    fn name(&self) -> &'static str {
        "sendgrid"
    }

    fn parse<'a>(&'a self, request: &'a WebhookRequest, limits: &'a Limits) -> DriverFuture<'a> {
        Box::pin(async move {
            verify_basic_auth(request, &self.username, &self.password)?;
            self.verify_signature(request)?;

            let from = request
                .field("from")
                .and_then(MailAddress::parse)
                .ok_or(MailboxError::MalformedPayload("missing sender"))?;
            let mut to = request
                .field("to")
                .map(MailAddress::parse_list)
                .unwrap_or_default();
            // The envelope carries the SMTP recipients, which is
            // what routing should key on when it is present.
            if let Some(envelope) = request.field("envelope") {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(envelope) {
                    if let Some(recipients) = value.get("to").and_then(|value| value.as_array()) {
                        for recipient in recipients.iter().take(100) {
                            if let Some(address) = recipient.as_str().and_then(MailAddress::parse) {
                                if !to.contains(&address) {
                                    to.push(address);
                                }
                            }
                        }
                    }
                }
            }
            if to.is_empty() {
                return Err(MailboxError::MalformedPayload("missing recipient"));
            }
            let headers = parse_raw_headers(request.field("headers"));
            let reply_to = headers
                .iter()
                .find(|(name, _)| name == "reply-to")
                .and_then(|(_, value)| MailAddress::parse(value));
            let message_id = headers
                .iter()
                .find(|(name, _)| name == "message-id")
                .map(|(_, value)| sanitize_text(value.trim_matches(['<', '>']), 256))
                .filter(|id| !id.is_empty());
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
                id: message_id,
                provider: "sendgrid",
                from,
                to,
                cc: request
                    .field("cc")
                    .map(MailAddress::parse_list)
                    .unwrap_or_default(),
                reply_to,
                subject: sanitize_text(
                    request.field("subject").unwrap_or_default(),
                    MAX_SUBJECT_BYTES,
                ),
                text_body: request.field("text").map(str::to_string),
                html_body: request.field("html").map(str::to_string),
                headers,
                attachments,
                authentication: AuthenticationResults {
                    spf: request.field("SPF").and_then(parse_spf),
                    dkim: request.field("dkim").and_then(parse_dkim),
                    dmarc: None,
                },
                spam_score: request
                    .field("spam_score")
                    .and_then(|value| value.trim().parse().ok()),
            };
            enforce_limits(&email, limits)?;
            Ok(email)
        })
    }
}

/// SendGrid's `SPF` field looks like `pass` or
/// `Received-SPF: pass (...)`.
fn parse_spf(raw: &str) -> Option<AuthVerdict> {
    let word = raw
        .trim_start()
        .trim_start_matches("Received-SPF:")
        .split_whitespace()
        .next()?;
    AuthVerdict::parse(word.trim_matches(['(', ')', ':']))
}

/// SendGrid's `dkim` field looks like `{@example.com : pass}`.
fn parse_dkim(raw: &str) -> Option<AuthVerdict> {
    let verdict = raw.rsplit(':').next()?.trim().trim_matches(['}', ' ']);
    AuthVerdict::parse(verdict)
}

/// The raw header block SendGrid sends in the `headers` field,
/// with folded continuation lines.
fn parse_raw_headers(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in raw.lines().take(500) {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = headers.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.to_string(), value.trim().to_string()));
        }
    }
    sanitize_headers(headers)
}

/// Extract the uncompressed P-256 point from a
/// SubjectPublicKeyInfo encoding: `SEQUENCE { algorithm,
/// BIT STRING }`, where the bit string wraps `0x04 || x || y`.
fn extract_curve_point(spki: &[u8]) -> Option<Vec<u8>> {
    let (sequence, _) = read_tlv(spki)?;
    let (_algorithm, after_algorithm) = read_tlv(sequence)?;
    let (bit_string, _) = read_tlv(after_algorithm)?;
    if bit_string.first() != Some(&0) {
        return None;
    }
    let point = &bit_string[1..];
    if point.len() != 65 || point.first() != Some(&0x04) {
        return None;
    }
    Some(point.to_vec())
}
