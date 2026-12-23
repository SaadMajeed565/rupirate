//! The Mailcoach transport: send a rendered email through Mailcoach's
//! transactional mail API.
//!
//! The transport posts to `POST /api/transactional-mails/send` on
//! Mailcoach Cloud or a self-hosted Mailcoach. A saved template supplies
//! the content and subject when the message sets none; otherwise the
//! message's own subject and HTML/text bodies are sent. Attachments are
//! base64-encoded into the payload, and inline images sent with
//! `Message::embed` keep their content ID.
//!
//! There are no transport-level retries and no idempotency key: the API
//! docs say not to retry a send after a timeout, because it may already
//! have been accepted. A timeout leaves the outcome unknown, so the
//! caller decides whether to retry. API failures keep the framework
//! HTTP error as their source, so the queue treats a 4xx status other
//! than 408, 409, or 429 as a permanent rejection, and the readable
//! server message is attached as context. Messages that can never be
//! delivered (unsupported headers or tags, no recipients, no content,
//! attachments over 25 MiB) fail before anything is posted.

use std::fmt;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use laravel::mail::{Email, SentMessage, Transport};
use serde_json::{json, Value};

use super::options::MailcoachOptions;
use super::payload::{build_payload_from, format_address, format_addresses, PayloadParts};
use crate::client::Mailcoach;
use crate::error::{ApiError, ConfigError, Error};
use crate::{DEFAULT_TIMEOUT, MAX_TIMEOUT};

/// The most bytes one email's attachments may hold together: 25 MiB,
/// counting URL downloads. A send over the limit fails before anything
/// is posted.
pub const MAX_ATTACHMENTS_BYTES: u64 = 25 * 1024 * 1024;

/// The most addresses (to + cc + bcc + reply-to) one email may name.
pub const MAX_ADDRESSES: usize = 1000;
// The send timeout defaults to the crate-wide `DEFAULT_TIMEOUT` (30s)
// and clamps to the crate-wide `MAX_TIMEOUT` (600s): one timeout policy
// for the API client and the transport.
/// Largest Mailcoach response body parsed for a message UUID.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// Sends rendered email through Mailcoach Cloud or a self-hosted
/// Mailcoach, via `POST /api/transactional-mails/send`.
///
/// Construction keeps the former mailer crate's shape: a bare `domain`
/// (legacy `MAILCOACH_DOMAIN` form) and/or a full `api_base_url`
/// (legacy `MAILCOACH_API_BASE_URL` form, path prefix kept, `/api`
/// appended only when missing); a non-empty `api_base_url` wins.
/// Configuration is validated when a mail is sent (or `endpoint` is
/// called), not at construction. The provider builds the transport
/// from the unified [`MailcoachConfig`](crate::MailcoachConfig), so
/// `MAILCOACH_URL`-only setups work through it unchanged.
///
/// The token never appears in `Debug` output.
pub struct MailcoachTransport {
    domain: String,
    token: String,
    api_base_url: String,
    timeout: Duration,
}

impl fmt::Debug for MailcoachTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MailcoachTransport")
            .field("domain", &self.domain)
            .field("api_base_url", &self.api_base_url)
            .field("timeout", &self.timeout)
            .field("token", &"[redacted]")
            .finish()
    }
}

impl MailcoachTransport {
    pub fn new(
        domain: impl Into<String>,
        token: impl Into<String>,
        api_base_url: impl Into<String>,
    ) -> Self {
        Self {
            domain: domain.into(),
            token: token.into(),
            api_base_url: api_base_url.into(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Set the total timeout for a send. Zero is rejected when a mail is
    /// sent; the default is 30 seconds.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.min(MAX_TIMEOUT);
        self
    }

    /// The total timeout applied to every send.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// The API endpoint emails are posted to.
    pub fn endpoint(&self) -> laravel::Result<String> {
        let base = Mailcoach::resolve_endpoint("", &self.domain, &self.api_base_url)
            .map_err(|error| self.config_error(error))?;
        Ok(format!("{base}/transactional-mails/send"))
    }

    /// The shared API client this transport sends through, built and
    /// validated (token, timeout, endpoint) from the transport's
    /// configuration. One HTTP core: the same token check, endpoint
    /// normalization, timeout policy, and no-redirect send chain as
    /// every API call.
    fn client(&self) -> laravel::Result<Mailcoach> {
        Mailcoach::try_new_from_parts(
            &self.token,
            "",
            &self.domain,
            &self.api_base_url,
            self.timeout,
        )
        .map_err(|error| match error {
            Error::Config(config) => self.config_error(config),
            other => laravel::Error::msg(other.to_string()),
        })
    }

    /// Map a shared config failure to the transport's message, naming
    /// the legacy setting the user actually configured. The rejected
    /// value is never echoed: a misconfigured URL could hold
    /// credentials.
    fn config_error(&self, error: ConfigError) -> laravel::Error {
        match error {
            ConfigError::MissingEndpoint => laravel::Error::msg(
                "Mailcoach domain is not configured (MAILCOACH_DOMAIN or MAILCOACH_API_BASE_URL)",
            ),
            ConfigError::InvalidEndpoint if !self.api_base_url.trim().is_empty() => {
                laravel::Error::msg(
                    "Mailcoach API base URL is invalid: expected an absolute http(s) URL with a host and no credentials, query, or fragment (MAILCOACH_API_BASE_URL)",
                )
            }
            ConfigError::InvalidEndpoint => laravel::Error::msg(
                "Mailcoach domain is invalid: expected a host such as `my-app.mailcoach.app` (MAILCOACH_DOMAIN)",
            ),
            other => laravel::Error::msg(other.to_string()),
        }
    }
}

/// Read every attachment and encode it for the API payload, as
/// `{name, content, content_type}` plus `content_id` for inline images.
/// URL attachments are downloaded by the framework (HTTPS only, with a
/// 30-second download timeout); local and storage files are read from
/// disk. The combined size is capped at [`MAX_ATTACHMENTS_BYTES`]:
/// a send over the limit fails before anything is posted.
async fn encode_attachments(email: &Email) -> laravel::Result<Vec<Value>> {
    let mut total: u64 = 0;
    let mut encoded = Vec::with_capacity(email.attachments().len());
    for attachment in email.attachments() {
        if attachment.file_name().is_empty() {
            return Err(refused(
                "an attachment has no file name; give every attachment a name",
            ));
        }
        // Filename, MIME type, and content ID become MIME headers
        // downstream: CR/LF/NUL (or any control) in them is a
        // header-smuggling attempt, refused before the bytes are
        // even read. The values are never echoed in the error.
        let header_safe = |value: &str| !value.chars().any(char::is_control);
        if !header_safe(attachment.file_name())
            || !header_safe(attachment.mime_type())
            || attachment
                .content_id()
                .is_some_and(|content_id| !header_safe(content_id))
        {
            return Err(refused(
                "an attachment carries a line break in its file name, content type, or content id",
            ));
        }
        let bytes = attachment.bytes().await.map_err(|error| {
            error.context(format!(
                "couldn't read the attachment `{}`",
                attachment.file_name()
            ))
        })?;
        total += bytes.len() as u64;
        if total > MAX_ATTACHMENTS_BYTES {
            return Err(laravel::Error::msg(format!(
                "the email's attachments would take it over 25 MiB ({} bytes)",
                total
            )));
        }
        let mut entry = json!({
            "name": attachment.file_name(),
            "content": STANDARD.encode(bytes.as_ref()),
            "content_type": attachment.mime_type(),
        });
        if let Some(content_id) = attachment.content_id() {
            entry["content_id"] = json!(content_id);
        }
        encoded.push(entry);
    }
    Ok(encoded)
}

/// A message that can never be delivered as built, such as one with
/// unsupported metadata: sending it again cannot help.
fn refused(message: impl Into<String>) -> laravel::Error {
    laravel::Error::msg(message)
}

impl Transport for MailcoachTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        // Validates token, timeout, and endpoint (in that order)
        // before anything is built or posted.
        let client = self.client()?;
        let options = email.option::<MailcoachOptions>()?.unwrap_or_default();
        options.validate()?;
        // Mailcoach's transactional endpoint has no fields for arbitrary
        // headers or tags: fail loudly instead of dropping them silently.
        if !email.headers().is_empty() {
            return Err(refused(
                "Mailcoach does not support custom email headers; remove the header from the message",
            ));
        }
        if !email.tags().is_empty() {
            return Err(refused(
                "Mailcoach does not support email tags; remove the tag from the message",
            ));
        }
        if email.to().is_empty() {
            return Err(refused("the email has no recipients"));
        }
        let address_count =
            email.to().len() + email.cc().len() + email.bcc().len() + email.reply_to().len();
        if address_count > MAX_ADDRESSES {
            return Err(refused(format!(
                "the email names {address_count} addresses; at most {MAX_ADDRESSES} are sent in one email"
            )));
        }
        if options.mail_name.is_none() && email.html().is_none() && email.text().is_none() {
            return Err(refused(
                "the email has neither a saved Mailcoach template (mail_name) nor an html or text body",
            ));
        }
        // Defense in depth: no address or subject carrying CR/LF
        // reaches the API payload, whatever the framework let
        // through, so it cannot become a smuggled header or
        // recipient downstream.
        let header_safe = |value: &str| !value.contains(['\r', '\n', '\0']);
        if !header_safe(email.subject())
            || !header_safe(&format_address(email.from()))
            || email
                .to()
                .iter()
                .chain(email.cc())
                .chain(email.bcc())
                .chain(email.reply_to())
                .any(|address| !header_safe(&format_address(address)))
        {
            return Err(refused(
                "the email carries a line break in an address or the subject",
            ));
        }
        let from = format_address(email.from());
        let to = format_addresses(email.to());
        let cc = format_addresses(email.cc());
        let bcc = format_addresses(email.bcc());
        let reply_to = format_addresses(email.reply_to());
        let mut payload = build_payload_from(&PayloadParts {
            from: &from,
            to: &to,
            cc: &cc,
            bcc: &bcc,
            reply_to: &reply_to,
            subject: email.subject(),
            html: email.html(),
            text: email.text(),
            options: &options,
        });
        // The payload builder drops unsafe address entries; if
        // that left no usable sender or recipient, refuse here
        // rather than posting a payload that cannot be right.
        if payload["from"].as_str().is_none_or(str::is_empty)
            || payload["to"].as_str().is_none_or(str::is_empty)
        {
            return Err(refused(
                "the email carries an address that is not a single mailbox",
            ));
        }
        let attachments = encode_attachments(email).await?;
        if !attachments.is_empty() {
            payload["attachments"] = json!(attachments);
        }
        // The one shared send primitive. A connection failure keeps
        // the framework HTTP error as its source, exactly as before.
        let response = client
            .post_transactional(payload)
            .await
            .map_err(|error| match error {
                Error::Transport(inner) => {
                    laravel::Error::new(500, inner).context("couldn't send the email to Mailcoach")
                }
                other => laravel::Error::msg(other.to_string()),
            })?;
        // Keep the framework HTTP error as the source, so the queue
        // treats a 4xx status other than 408, 409, or 429 as a
        // permanent rejection; attach the server's readable message,
        // parsed by the crate's one API-error parser.
        let response = response.ensure_successful().map_err(|error| {
            let message = error
                .response()
                .map(|response| ApiError::from_response(response).summary())
                .unwrap_or_default();
            laravel::Error::new(500, error)
                .context(format!("Mailcoach rejected the email: {message}"))
        })?;
        // With `store: false` Mailcoach answers an empty 204: accepted,
        // with no UUID to report. An empty 200 body means the same.
        if response.status().as_u16() == 204 || response.bytes().is_empty() {
            return Ok(SentMessage::default());
        }
        if response.bytes().len() > MAX_RESPONSE_BYTES {
            return Ok(SentMessage::default());
        }
        let body = response.json::<Value>().map_err(|error| {
            laravel::Error::new(500, error)
                .context("Mailcoach accepted the email but answered with a body that is not JSON")
        })?;
        match body.get("uuid").and_then(|u| u.as_str()) {
            Some(uuid)
                if !uuid.is_empty()
                    && uuid.len() <= 128
                    && !uuid.chars().any(|c| c.is_control() || c.is_whitespace()) =>
            {
                Ok(SentMessage::new(uuid))
            }
            _ => Ok(SentMessage::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use laravel::mail::Address;

    #[test]
    fn payload_includes_addresses_and_bodies() {
        let to = vec!["John <john@example.com>".to_string()];
        let bcc = vec!["boss@example.com".to_string()];
        let reply_to = vec!["reply@example.com".to_string()];
        let options = MailcoachOptions::default();
        let payload = build_payload_from(&PayloadParts {
            from: "Taylor <taylor@example.com>",
            to: &to,
            cc: &[],
            bcc: &bcc,
            reply_to: &reply_to,
            subject: "Hello",
            html: Some("<p>Hi</p>"),
            text: Some("Hi"),
            options: &options,
        });
        assert_eq!(payload["from"], "Taylor <taylor@example.com>");
        assert_eq!(payload["to"], "John <john@example.com>");
        assert_eq!(payload["bcc"], "boss@example.com");
        assert_eq!(payload["reply_to"], "reply@example.com");
        assert_eq!(payload["subject"], "Hello");
        assert_eq!(payload["html"], "<p>Hi</p>");
        assert_eq!(payload["text"], "Hi");
        assert!(payload.get("cc").is_none());
        assert!(payload.get("mail_name").is_none());
    }

    #[test]
    fn payload_with_template_options() {
        let options = MailcoachOptions::new("welcome")
            .replacement("first_name", "Jane")
            .replacement("order", json!({"number": 42}))
            .fake(true)
            .store(false)
            .mailer("transactional");
        let to = vec!["b@example.com".to_string()];
        let payload = build_payload_from(&PayloadParts {
            from: "a@example.com",
            to: &to,
            cc: &[],
            bcc: &[],
            reply_to: &[],
            subject: "Hi",
            html: None,
            text: None,
            options: &options,
        });
        assert_eq!(payload["mail_name"], "welcome");
        assert_eq!(payload["replacements"]["first_name"], "Jane");
        assert_eq!(payload["replacements"]["order"]["number"], 42);
        assert_eq!(payload["fake"], true);
        assert_eq!(payload["store"], false);
        assert_eq!(payload["mailer"], "transactional");
    }

    #[test]
    fn payload_omits_empty_subject_so_template_supplies_it() {
        let to = vec!["b@example.com".to_string()];
        let options = MailcoachOptions::new("welcome");
        let payload = build_payload_from(&PayloadParts {
            from: "a@example.com",
            to: &to,
            cc: &[],
            bcc: &[],
            reply_to: &[],
            subject: "",
            html: None,
            text: None,
            options: &options,
        });
        assert!(payload.get("subject").is_none());
        assert_eq!(payload["mail_name"], "welcome");
    }

    #[test]
    fn repeated_replacement_overwrites() {
        let options = MailcoachOptions::new("welcome")
            .replacement("first_name", "Jane")
            .replacement("first_name", "John");
        assert_eq!(options.replacements["first_name"], "John");
        assert_eq!(options.replacements.len(), 1);
    }

    #[test]
    fn endpoint_prefers_base_url() {
        let t = MailcoachTransport::new("app.mailcoach.app", "token", "http://internal:8080/");
        assert_eq!(
            t.endpoint().unwrap(),
            "http://internal:8080/api/transactional-mails/send"
        );
        let t = MailcoachTransport::new("app.mailcoach.app", "token", "");
        assert_eq!(
            t.endpoint().unwrap(),
            "https://app.mailcoach.app/api/transactional-mails/send"
        );
        let t = MailcoachTransport::new("", "token", "");
        assert!(t.endpoint().is_err());
    }

    #[test]
    fn endpoint_strips_scheme_and_path_from_domain() {
        let t = MailcoachTransport::new("https://my-app.mailcoach.app", "token", "");
        assert_eq!(
            t.endpoint().unwrap(),
            "https://my-app.mailcoach.app/api/transactional-mails/send"
        );
        let t = MailcoachTransport::new("https://my-app.mailcoach.app/api/", "token", "");
        assert_eq!(
            t.endpoint().unwrap(),
            "https://my-app.mailcoach.app/api/transactional-mails/send"
        );
        let t = MailcoachTransport::new("HTTP://My-App.Mailcoach.App", "token", "");
        assert_eq!(
            t.endpoint().unwrap(),
            "https://my-app.mailcoach.app/api/transactional-mails/send"
        );
    }

    #[test]
    fn endpoint_rejects_bad_base_url() {
        for base in [
            "not-a-url",
            "ftp://host",
            "https://user:pass@host",
            "https://host?x=1",
            "https://host#frag",
            "https://",
        ] {
            let t = MailcoachTransport::new("app.mailcoach.app", "token", base);
            assert!(t.endpoint().is_err(), "base {base:?} should fail");
            // The error must not echo the value back: a misconfigured URL
            // could hold credentials.
            assert!(!t.endpoint().unwrap_err().to_string().contains(base));
        }
        // A path prefix is kept.
        let t = MailcoachTransport::new("", "token", "https://example.com/mailcoach/");
        assert_eq!(
            t.endpoint().unwrap(),
            "https://example.com/mailcoach/api/transactional-mails/send"
        );
        // A base URL already ending in /api is not doubled (the former
        // mailer crate appended /api unconditionally).
        let t = MailcoachTransport::new("", "token", "https://example.com/mailcoach/api");
        assert_eq!(
            t.endpoint().unwrap(),
            "https://example.com/mailcoach/api/transactional-mails/send"
        );
        let t = MailcoachTransport::new("", "token", "https://my-app.mailcoach.app/api");
        assert_eq!(
            t.endpoint().unwrap(),
            "https://my-app.mailcoach.app/api/transactional-mails/send"
        );
    }

    #[test]
    fn format_address_quotes_names_with_commas() {
        assert_eq!(
            format_address(&Address::new("a@example.com").with_name("Doe, John")),
            "\"Doe, John\" <a@example.com>"
        );
        assert_eq!(
            format_address(&Address::new("a@example.com").with_name("Ann")),
            "Ann <a@example.com>"
        );
        assert_eq!(
            format_address(&Address::new("a@example.com")),
            "a@example.com"
        );
    }

    #[test]
    fn transport_debug_redacts_token() {
        let t = MailcoachTransport::new("app.mailcoach.app", "secret-token", "");
        let debug = format!("{t:?}");
        assert!(!debug.contains("secret-token"));
        assert!(debug.contains("[redacted]"));
        assert_eq!(t.timeout(), DEFAULT_TIMEOUT);
    }

    #[test]
    fn with_timeout_changes_timeout() {
        let t = MailcoachTransport::new("app.mailcoach.app", "token", "")
            .with_timeout(Duration::from_secs(5));
        assert_eq!(t.timeout(), Duration::from_secs(5));
    }
}
