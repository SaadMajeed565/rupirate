//! The Amazon SES driver: a receipt rule publishing to SNS,
//! which posts JSON to your webhook.
//!
//! Verification is SNS's documented scheme: an RSA signature
//! over the canonical message fields, checked against the
//! signing certificate. The certificate URL is held to
//! `https://sns.<region>.amazonaws.com/...pem` before anything
//! is fetched, the fetch follows no redirects and is
//! size-capped and cached, and an optional topic ARN allowlist
//! pins deliveries to your topic. Anything else is refused
//! before parsing.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use laravel::http::client::{self, Client};

use crate::drivers::{
    enforce_limits, json_object, json_text, read_tlv, DriverFuture, MailboxDriver,
};
use crate::email::{
    sanitize_headers, sanitize_text, AuthVerdict, AuthenticationResults, InboundEmail, MailAddress,
    MAX_SUBJECT_BYTES,
};
use crate::error::MailboxError;
use crate::mime::parse_raw_email;
use crate::request::{Limits, WebhookRequest};

/// How the signing certificate is fetched. The default fetches
/// over HTTPS from the validated SNS host; tests supply a fake.
/// An implementation must fail closed and must not follow
/// redirects to another host.
pub type CertFetcher = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, MailboxError>> + Send>>
        + Send
        + Sync,
>;

const MAX_CERT_BYTES: usize = 32 * 1024;
const CERT_CACHE_CAPACITY: usize = 8;

/// Amazon SES inbound email through SNS.
pub struct Ses {
    topic_arn: Option<String>,
    auto_confirm_subscription: bool,
    fetcher: CertFetcher,
    cert_cache: Mutex<Vec<(String, Vec<u8>)>>,
}

impl std::fmt::Debug for Ses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ses")
            .field("topic_arn", &self.topic_arn)
            .field("auto_confirm_subscription", &self.auto_confirm_subscription)
            .finish()
    }
}

impl Default for Ses {
    fn default() -> Self {
        Self::new()
    }
}

impl Ses {
    #[must_use]
    pub fn new() -> Self {
        Self {
            topic_arn: None,
            auto_confirm_subscription: false,
            fetcher: Arc::new(|url| Box::pin(fetch_certificate(url))),
            cert_cache: Mutex::new(Vec::new()),
        }
    }

    /// Pin deliveries to one SNS topic. Strongly recommended:
    /// without it, any AWS account's SNS topic can deliver
    /// correctly signed mail to your endpoint, because the
    /// signature proves SNS sent it, not that you asked for it.
    #[must_use]
    pub fn with_topic_arn(mut self, topic_arn: &str) -> Self {
        self.topic_arn = Some(topic_arn.trim().to_string());
        self
    }

    /// Confirm SNS subscriptions automatically by visiting the
    /// (host-validated) subscribe URL. Off by default: a
    /// subscription confirmation then returns
    /// [`MailboxError::Ignored`] and the endpoint answers success
    /// without confirming, so confirm in the AWS console or turn
    /// this on deliberately.
    #[must_use]
    pub fn with_auto_confirm_subscription(mut self, yes: bool) -> Self {
        self.auto_confirm_subscription = yes;
        self
    }

    /// Use a custom certificate fetcher (tests, egress rules).
    #[must_use]
    pub fn with_cert_fetcher(mut self, fetcher: CertFetcher) -> Self {
        self.fetcher = fetcher;
        self
    }

    async fn certificate(&self, url: &str) -> Result<Vec<u8>, MailboxError> {
        if let Ok(cache) = self.cert_cache.lock() {
            if let Some((_, cert)) = cache.iter().find(|(cached, _)| cached == url) {
                return Ok(cert.clone());
            }
        }
        let cert = (self.fetcher)(url.to_string()).await?;
        if cert.is_empty() || cert.len() > MAX_CERT_BYTES {
            return Err(MailboxError::VerificationFailed);
        }
        if let Ok(mut cache) = self.cert_cache.lock() {
            cache.retain(|(cached, _)| cached != url);
            cache.push((url.to_string(), cert.clone()));
            while cache.len() > CERT_CACHE_CAPACITY {
                cache.remove(0);
            }
        }
        Ok(cert)
    }

    async fn verify(
        &self,
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<(), MailboxError> {
        let cert_url =
            json_text(object, "SigningCertURL").ok_or(MailboxError::VerificationFailed)?;
        validate_sns_url(cert_url, true)?;
        if let Some(expected) = &self.topic_arn {
            let topic = json_text(object, "TopicArn").ok_or(MailboxError::VerificationFailed)?;
            if topic != expected {
                return Err(MailboxError::VerificationFailed);
            }
        }
        let signature = json_text(object, "Signature").ok_or(MailboxError::VerificationFailed)?;
        let signature = base64::engine::general_purpose::STANDARD
            .decode(signature.trim())
            .map_err(|_| MailboxError::VerificationFailed)?;
        let canonical = canonical_string(object)?;
        let cert = self.certificate(cert_url).await?;
        let public_key = extract_public_key(&cert).ok_or(MailboxError::VerificationFailed)?;
        let algorithm: &ring::signature::RsaParameters = match json_text(object, "SignatureVersion")
        {
            Some("1") => &ring::signature::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
            Some("2") => &ring::signature::RSA_PKCS1_2048_8192_SHA256,
            _ => return Err(MailboxError::VerificationFailed),
        };
        ring::signature::UnparsedPublicKey::new(algorithm, &public_key)
            .verify(canonical.as_bytes(), &signature)
            .map_err(|_| MailboxError::VerificationFailed)
    }
}

/// The SNS canonical string: `Name\nValue\n` for each signed
/// field, in the documented order for the message type.
fn canonical_string(
    object: &serde_json::Map<String, serde_json::Value>,
) -> Result<String, MailboxError> {
    let message_type = json_text(object, "Type").ok_or(MailboxError::VerificationFailed)?;
    let fields: &[&str] = match message_type {
        "Notification" => &[
            "Message",
            "MessageId",
            "Subject",
            "Timestamp",
            "TopicArn",
            "Type",
        ],
        "SubscriptionConfirmation" | "UnsubscribeConfirmation" => &[
            "Message",
            "MessageId",
            "SubscribeURL",
            "Timestamp",
            "Token",
            "TopicArn",
            "Type",
        ],
        _ => return Err(MailboxError::VerificationFailed),
    };
    let mut canonical = String::new();
    for field in fields {
        // Subject is the one optional signed field.
        if *field == "Subject" && !object.contains_key("Subject") {
            continue;
        }
        let value = json_text(object, field).ok_or(MailboxError::VerificationFailed)?;
        canonical.push_str(field);
        canonical.push('\n');
        canonical.push_str(value);
        canonical.push('\n');
    }
    Ok(canonical)
}

/// Hold an SNS URL to the documented shape before fetching it:
/// `https`, host `sns.amazonaws.com` or `sns.<region>.amazonaws.com`,
/// no credentials, and (for certificates) a `.pem` path with no
/// query or fragment. This is the SSRF boundary: the URL comes
/// from the delivery, so it is never fetched as given.
fn validate_sns_url(url: &str, certificate: bool) -> Result<(), MailboxError> {
    let refused = || MailboxError::VerificationFailed;
    if url.len() > 2048 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(refused());
    }
    let rest = url.strip_prefix("https://").ok_or_else(refused)?;
    let (host, path) = rest.split_once('/').ok_or_else(refused)?;
    if host.contains('@') || host.contains(':') {
        return Err(refused());
    }
    let host = host.to_ascii_lowercase();
    let valid_host = host == "sns.amazonaws.com"
        || (host.starts_with("sns.")
            && host.ends_with(".amazonaws.com")
            && host
                .trim_start_matches("sns.")
                .trim_end_matches(".amazonaws.com")
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    if !valid_host {
        return Err(refused());
    }
    if certificate && (!path.ends_with(".pem") || path.contains(['?', '#'])) {
        return Err(refused());
    }
    Ok(())
}

async fn fetch_certificate(url: String) -> Result<Vec<u8>, MailboxError> {
    let client = Client::new()
        .user_agent(concat!("rupirate-mailbox/", env!("CARGO_PKG_VERSION")))
        .configure_transport(|transport| {
            transport
                .redirect(client::reqwest::redirect::Policy::none())
                .retry(client::reqwest::retry::never())
        });
    let response = client
        .get(url)
        .timeout(Duration::from_secs(5))
        .redact_url()
        .send()
        .await
        .map_err(|_| MailboxError::VerificationFailed)?;
    if response.status().as_u16() != 200 {
        return Err(MailboxError::VerificationFailed);
    }
    let body = response.bytes();
    if body.len() > MAX_CERT_BYTES {
        return Err(MailboxError::VerificationFailed);
    }
    Ok(body.to_vec())
}

/// Extract the RSA public key from an X.509 certificate (PEM or
/// DER). A minimal ASN.1 walk: Certificate is a sequence whose
/// first element (TBSCertificate) holds, after the optional
/// version, serial, signature, issuer, validity, and subject,
/// the SubjectPublicKeyInfo, whose bit string wraps the
/// `RSAPublicKey` encoding ring's verification expects.
/// Anything that does not walk cleanly is refused.
fn extract_public_key(cert: &[u8]) -> Option<Vec<u8>> {
    let der = if cert.starts_with(b"-----BEGIN") {
        let text = std::str::from_utf8(cert).ok()?;
        let body: String = text
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();
        base64::engine::general_purpose::STANDARD
            .decode(body.trim())
            .ok()?
    } else {
        cert.to_vec()
    };
    // Certificate ::= SEQUENCE { tbsCertificate, ... }
    let (certificate, _) = read_tlv(&der)?;
    let (tbs, _) = read_tlv(certificate)?;
    let mut rest = tbs;
    // Optional [0] version.
    if rest.first() == Some(&0xa0) {
        let (_, next) = read_tlv(rest)?;
        rest = next;
    }
    // serialNumber, signature, issuer, validity, subject.
    for _ in 0..5 {
        let (_, next) = read_tlv(rest)?;
        rest = next;
    }
    // subjectPublicKeyInfo ::= SEQUENCE { algorithm, BIT STRING }
    let (spki, _) = read_tlv(rest)?;
    let (_algorithm, after_algorithm) = read_tlv(spki)?;
    let (bit_string, _) = read_tlv(after_algorithm)?;
    // The first byte counts unused bits; for an RSA key it is 0
    // and the rest is the RSAPublicKey encoding.
    if bit_string.first() != Some(&0) {
        return None;
    }
    Some(bit_string[1..].to_vec())
}

impl MailboxDriver for Ses {
    fn name(&self) -> &'static str {
        "ses"
    }

    fn parse<'a>(&'a self, request: &'a WebhookRequest, limits: &'a Limits) -> DriverFuture<'a> {
        Box::pin(async move {
            let object = json_object(request.body())?;
            self.verify(&object).await?;
            let message_type = json_text(&object, "Type").unwrap_or_default();
            if message_type != "Notification" {
                if message_type == "SubscriptionConfirmation" && self.auto_confirm_subscription {
                    let subscribe_url = json_text(&object, "SubscribeURL")
                        .ok_or(MailboxError::VerificationFailed)?;
                    validate_sns_url(subscribe_url, false)?;
                    (self.fetcher)(subscribe_url.to_string()).await?;
                }
                return Err(MailboxError::Ignored("sns subscription event"));
            }
            let message = json_text(&object, "Message")
                .ok_or(MailboxError::MalformedPayload("missing message"))?;
            let notification: serde_json::Value = serde_json::from_str(message)
                .map_err(|_| MailboxError::MalformedPayload("message is not json"))?;
            let notification = notification
                .as_object()
                .ok_or(MailboxError::MalformedPayload("message shape"))?;
            if json_text(notification, "notificationType") != Some("Received") {
                return Err(MailboxError::Ignored("not a received-email notification"));
            }
            let mail = notification
                .get("mail")
                .and_then(|value| value.as_object())
                .ok_or(MailboxError::MalformedPayload("missing mail"))?;
            let receipt = notification
                .get("receipt")
                .and_then(|value| value.as_object());
            let verdict = |field: &str| -> Option<AuthVerdict> {
                receipt
                    .and_then(|receipt| receipt.get(field))
                    .and_then(|verdict| verdict.get("status"))
                    .and_then(|status| status.as_str())
                    .and_then(AuthVerdict::parse)
            };
            let authentication = AuthenticationResults {
                spf: verdict("spfVerdict"),
                dkim: verdict("dkimVerdict"),
                dmarc: verdict("dmarcVerdict"),
            };

            // The raw message, when the receipt rule sends it
            // inline. An S3-action rule sends metadata only; the
            // email is then built from that metadata with no
            // bodies, stated in the documentation.
            let mut email = if let Some(content) = json_text(notification, "content") {
                let raw = decode_content(content);
                let parsed = parse_raw_email(&raw, limits)?;
                let from = parsed
                    .from
                    .or_else(|| json_text(mail, "source").and_then(MailAddress::parse))
                    .ok_or(MailboxError::MalformedPayload("missing sender"))?;
                let mut to = parsed.to;
                if to.is_empty() {
                    to = destination_addresses(mail);
                }
                if to.is_empty() {
                    return Err(MailboxError::MalformedPayload("missing recipient"));
                }
                InboundEmail {
                    id: None,
                    provider: "ses",
                    from,
                    to,
                    cc: parsed.cc,
                    reply_to: parsed.reply_to,
                    subject: sanitize_text(&parsed.subject, MAX_SUBJECT_BYTES),
                    text_body: parsed.text_body,
                    html_body: parsed.html_body,
                    headers: parsed.headers,
                    attachments: parsed.attachments,
                    authentication,
                    spam_score: None,
                }
            } else {
                let from = json_text(mail, "source")
                    .and_then(MailAddress::parse)
                    .ok_or(MailboxError::MalformedPayload("missing sender"))?;
                let to = destination_addresses(mail);
                if to.is_empty() {
                    return Err(MailboxError::MalformedPayload("missing recipient"));
                }
                let common = mail
                    .get("commonHeaders")
                    .and_then(|value| value.as_object());
                InboundEmail {
                    id: None,
                    provider: "ses",
                    from,
                    to,
                    cc: Vec::new(),
                    reply_to: None,
                    subject: sanitize_text(
                        common
                            .and_then(|common| json_text(common, "subject"))
                            .unwrap_or_default(),
                        MAX_SUBJECT_BYTES,
                    ),
                    text_body: None,
                    html_body: None,
                    headers: sanitize_headers(
                        mail.get("headers")
                            .and_then(|value| value.as_array())
                            .map(|headers| {
                                headers
                                    .iter()
                                    .filter_map(|header| {
                                        let header = header.as_object()?;
                                        Some((
                                            json_text(header, "name")?.to_string(),
                                            json_text(header, "value")?.to_string(),
                                        ))
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default(),
                    ),
                    attachments: Vec::new(),
                    authentication,
                    spam_score: None,
                }
            };
            email.id = json_text(&object, "MessageId")
                .map(|id| sanitize_text(id, 256))
                .filter(|id| !id.is_empty());
            enforce_limits(&email, limits)?;
            Ok(email)
        })
    }
}

fn destination_addresses(mail: &serde_json::Map<String, serde_json::Value>) -> Vec<MailAddress> {
    mail.get("destination")
        .and_then(|value| value.as_array())
        .map(|entries| {
            entries
                .iter()
                .take(100)
                .filter_map(|entry| entry.as_str().and_then(MailAddress::parse))
                .collect()
        })
        .unwrap_or_default()
}

/// SES sends the raw message as text, or base64 when the receipt
/// rule is configured that way. A value whose first lines look
/// like headers is raw; anything else that base64-decodes to
/// header-shaped text is decoded.
fn decode_content(content: &str) -> Vec<u8> {
    let looks_raw = content.lines().take(5).any(|line| {
        line.split_once(':').is_some_and(|(name, _)| {
            !name.is_empty()
                && name.len() <= 128
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    });
    if looks_raw {
        return content.as_bytes().to_vec();
    }
    let compact: String = content.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(compact)
        .unwrap_or_else(|_| content.as_bytes().to_vec())
}
