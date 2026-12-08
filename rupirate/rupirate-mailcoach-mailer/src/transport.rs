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

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use laravel::http::client::{self, Response};
use laravel::mail::{Address, Email, SentMessage, Transport, TransportOption};
use laravel::time::ToSpan;
use serde_json::{json, Value};
use url::Url;

/// The most bytes one email's attachments may hold together: 25 MiB,
/// counting URL downloads. A send over the limit fails before anything
/// is posted.
pub const MAX_ATTACHMENTS_BYTES: u64 = 25 * 1024 * 1024;

/// The default total timeout for a send: 30 seconds.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Per-email options for the Mailcoach transport, attached to a mailable
/// with `Message::with(MailcoachOptions { .. })` or the builder:
///
/// ```rust
/// use rupirate_mailcoach_mailer::MailcoachOptions;
/// use serde_json::json;
///
/// let options = MailcoachOptions::new("welcome")
///     .replacement("first_name", "Jane")
///     .mailer("transactional");
/// ```
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MailcoachOptions {
    /// Name (or UUID) of a saved transactional mail template in Mailcoach.
    /// When set, Mailcoach renders that template instead of `html`/`text`
    /// and supplies the template's subject when the message sets none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail_name: Option<String>,
    /// Log the email in Mailcoach without sending it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fake: Option<bool>,
    /// Store the email in Mailcoach's transactional log (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<bool>,
    /// The Mailcoach mailer to send with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mailer: Option<String>,
    /// Placeholder values for a saved template, sent as `replacements`.
    /// Keys are literal placeholder names; values are any JSON value,
    /// including objects and arrays. Repeated calls with the same name
    /// overwrite the earlier value.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub replacements: HashMap<String, Value>,
}

impl MailcoachOptions {
    /// Start options for a saved transactional mail template.
    pub fn new(mail_name: impl Into<String>) -> Self {
        Self {
            mail_name: Some(mail_name.into()),
            ..Self::default()
        }
    }

    /// Set one template placeholder value.
    pub fn replacement(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.replacements.insert(name.into(), value.into());
        self
    }

    /// Choose the Mailcoach mailer to send with.
    pub fn mailer(mut self, mailer: impl Into<String>) -> Self {
        self.mailer = Some(mailer.into());
        self
    }

    /// Log the email in Mailcoach without sending it.
    pub fn fake(mut self, fake: bool) -> Self {
        self.fake = Some(fake);
        self
    }

    /// Store the email in Mailcoach's transactional log (`true` is the
    /// server default; `false` omits it and the send answers 204).
    pub fn store(mut self, store: bool) -> Self {
        self.store = Some(store);
        self
    }
}

impl TransportOption for MailcoachOptions {
    const NAME: &'static str = "mailcoach.options";
}

/// Sends rendered email through Mailcoach Cloud or a self-hosted
/// Mailcoach, via `POST /api/transactional-mails/send`.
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
        self.timeout = timeout;
        self
    }

    /// The total timeout applied to every send.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// The API endpoint emails are posted to.
    pub fn endpoint(&self) -> laravel::Result<String> {
        if !self.api_base_url.is_empty() {
            let base = normalize_base_url(&self.api_base_url)?;
            Ok(format!("{base}/api/transactional-mails/send"))
        } else if !self.domain.is_empty() {
            let host = normalize_domain(&self.domain)?;
            Ok(format!("https://{host}/api/transactional-mails/send"))
        } else {
            Err(laravel::Error::msg(
                "Mailcoach domain is not configured (MAILCOACH_DOMAIN or MAILCOACH_API_BASE_URL)",
            ))
        }
    }

    fn timeout_span(&self) -> laravel::time::Span {
        // Clamp to at least 1ms: a sub-millisecond timeout would otherwise
        // become zero, and zero means "no limit" for total_timeout.
        let millis = self.timeout.as_millis().min(i64::MAX as u128).max(1) as i64;
        millis.milliseconds()
    }
}

/// Format one address as Mailcoach expects: `Name <email@example.com>`
/// or just the email when there is no name. Names with commas, quotes,
/// or other specials are quoted, as the framework's `Address` display
/// does.
pub fn format_address(address: &Address) -> String {
    address.to_string()
}

fn format_addresses(addresses: &[Address]) -> Vec<String> {
    addresses.iter().map(format_address).collect()
}

/// Build the Mailcoach `transactional-mails/send` payload from an email's
/// parts. Pure, so it is unit-testable without a rendered `Email`.
/// Attachments are added by [`MailcoachTransport::send`], which reads
/// them asynchronously; this only builds the scalar fields. An empty
/// subject is omitted so a saved template supplies its own, and
/// `replacements` come from `options`.
/// The nine arguments are the email's parts; grouping them into a
/// struct would break this public helper's callers, so the
/// too-many-arguments lint is allowed here by design.
#[allow(clippy::too_many_arguments)]
pub fn build_payload(
    from: &str,
    to: &[String],
    cc: &[String],
    bcc: &[String],
    reply_to: &[String],
    subject: &str,
    html: Option<&str>,
    text: Option<&str>,
    options: &MailcoachOptions,
) -> Value {
    let mut payload = json!({
        "from": from,
        "to": to.join(", "),
    });
    if !subject.is_empty() {
        payload["subject"] = json!(subject);
    }
    if !cc.is_empty() {
        payload["cc"] = json!(cc.join(", "));
    }
    if !bcc.is_empty() {
        payload["bcc"] = json!(bcc.join(", "));
    }
    if !reply_to.is_empty() {
        payload["reply_to"] = json!(reply_to.join(", "));
    }
    if let Some(html) = html {
        payload["html"] = json!(html);
    }
    if let Some(text) = text {
        payload["text"] = json!(text);
    }
    if let Some(mail_name) = &options.mail_name {
        payload["mail_name"] = json!(mail_name);
    }
    if !options.replacements.is_empty() {
        payload["replacements"] = json!(options.replacements);
    }
    if let Some(fake) = options.fake {
        payload["fake"] = json!(fake);
    }
    if let Some(store) = options.store {
        payload["store"] = json!(store);
    }
    if let Some(mailer) = &options.mailer {
        payload["mailer"] = json!(mailer);
    }
    payload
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

/// A token that cannot be sent as a Bearer token: empty, or holding
/// whitespace or control characters.
fn check_token(token: &str) -> laravel::Result<()> {
    if token.is_empty() {
        return Err(laravel::Error::msg(
            "Mailcoach API token is not configured (MAILCOACH_API_TOKEN)",
        ));
    }
    if token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(laravel::Error::msg(
            "Mailcoach API token is invalid: tokens must not contain whitespace or control characters",
        ));
    }
    Ok(())
}

/// Normalize a configured domain to a bare host. A scheme prefix
/// (`https://my-app.mailcoach.app`) and any path, query, or fragment
/// are stripped; the host is validated by parsing it as an HTTPS URL.
fn normalize_domain(raw: &str) -> laravel::Result<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(&trimmed);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/');
    if host.is_empty()
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
        || host.contains('@')
    {
        return Err(laravel::Error::msg(
            "Mailcoach domain is invalid: expected a host such as `my-app.mailcoach.app` (MAILCOACH_DOMAIN)",
        ));
    }
    let url = Url::parse(&format!("https://{host}")).map_err(|_| {
        laravel::Error::msg(
            "Mailcoach domain is invalid: expected a host such as `my-app.mailcoach.app` (MAILCOACH_DOMAIN)",
        )
    })?;
    if url.host_str().is_none() {
        return Err(laravel::Error::msg(
            "Mailcoach domain is invalid: expected a host such as `my-app.mailcoach.app` (MAILCOACH_DOMAIN)",
        ));
    }
    Ok(host.to_string())
}

/// Normalize a configured API base URL: an absolute http(s) URL with a
/// host and no credentials, query, or fragment. A path prefix is kept.
/// The value is never echoed back in an error, so a misconfigured URL
/// cannot leak credentials into logs.
fn normalize_base_url(raw: &str) -> laravel::Result<String> {
    let invalid = || {
        laravel::Error::msg(
            "Mailcoach API base URL is invalid: expected an absolute http(s) URL with a host and no credentials, query, or fragment (MAILCOACH_API_BASE_URL)",
        )
    };
    let trimmed = raw.trim();
    let url = Url::parse(trimmed).map_err(|_| invalid())?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(invalid());
    }
    if url.host_str().is_none() {
        return Err(invalid());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid());
    }
    Ok(url.to_string().trim_end_matches('/').to_string())
}

/// The server's short `message` for a failed send, with its field
/// validation errors appended when present. Falls back to the status's
/// canonical reason when the body has no usable message.
fn rejection_message(response: &Response) -> String {
    let text = response.text();
    let parsed: Option<Value> = serde_json::from_str(&text).ok();
    let mut message = parsed
        .as_ref()
        .and_then(|json| json.get("message"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|message| !message.is_empty())
        .unwrap_or_else(|| {
            response
                .status()
                .canonical_reason()
                .unwrap_or("error")
                .to_string()
        });
    if let Some(errors) = parsed
        .as_ref()
        .and_then(|json| json.get("errors"))
        .and_then(Value::as_object)
    {
        let mut fields = Vec::new();
        for (field, value) in errors {
            let messages: Vec<&str> = match value {
                Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
                Value::String(text) => vec![text.as_str()],
                _ => Vec::new(),
            };
            if !messages.is_empty() {
                fields.push(format!("{field}: {}", messages.join(", ")));
            }
        }
        if !fields.is_empty() {
            message.push_str("; ");
            message.push_str(&fields.join("; "));
        }
    }
    message
}

/// A message that can never be delivered as built, such as one with
/// unsupported metadata: sending it again cannot help.
fn refused(message: impl Into<String>) -> laravel::Error {
    laravel::Error::msg(message)
}

impl Transport for MailcoachTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        check_token(&self.token)?;
        if self.timeout.is_zero() {
            return Err(laravel::Error::msg(
                "Mailcoach timeout must be greater than zero (MAILCOACH_TIMEOUT_SECONDS)",
            ));
        }
        let url = self.endpoint()?;
        let options = email.option::<MailcoachOptions>()?.unwrap_or_default();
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
        if options.mail_name.is_none() && email.html().is_none() && email.text().is_none() {
            return Err(refused(
                "the email has neither a saved Mailcoach template (mail_name) nor an html or text body",
            ));
        }
        let mut payload = build_payload(
            &format_address(email.from()),
            &format_addresses(email.to()),
            &format_addresses(email.cc()),
            &format_addresses(email.bcc()),
            &format_addresses(email.reply_to()),
            email.subject(),
            email.html(),
            email.text(),
            &options,
        );
        let attachments = encode_attachments(email).await?;
        if !attachments.is_empty() {
            payload["attachments"] = json!(attachments);
        }
        let response = client::post(url)
            .token(&self.token)
            .accept_json()
            .json(payload)
            .total_timeout(self.timeout_span())
            .configure_transport(|transport| {
                transport.redirect(client::reqwest::redirect::Policy::none())
            })
            .send()
            .await
            .map_err(|error| {
                laravel::Error::new(500, error).context("couldn't send the email to Mailcoach")
            })?;
        // Keep the framework HTTP error as the source, so the queue
        // treats a 4xx status other than 408, 409, or 429 as a
        // permanent rejection; attach the server's readable message.
        let response = response.ensure_successful().map_err(|error| {
            let message = error.response().map(rejection_message).unwrap_or_default();
            laravel::Error::new(500, error)
                .context(format!("Mailcoach rejected the email: {message}"))
        })?;
        // With `store: false` Mailcoach answers an empty 204: accepted,
        // with no UUID to report. An empty 200 body means the same.
        if response.status().as_u16() == 204 || response.bytes().is_empty() {
            return Ok(SentMessage::default());
        }
        let body = response.json::<Value>().map_err(|error| {
            laravel::Error::new(500, error)
                .context("Mailcoach accepted the email but answered with a body that is not JSON")
        })?;
        match body.get("uuid").and_then(|u| u.as_str()) {
            Some(uuid) if !uuid.is_empty() => Ok(SentMessage::new(uuid)),
            _ => Ok(SentMessage::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_includes_addresses_and_bodies() {
        let payload = build_payload(
            "Taylor <taylor@example.com>",
            &["John <john@example.com>".to_string()],
            &[],
            &["boss@example.com".to_string()],
            &["reply@example.com".to_string()],
            "Hello",
            Some("<p>Hi</p>"),
            Some("Hi"),
            &MailcoachOptions::default(),
        );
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
        let payload = build_payload(
            "a@example.com",
            &["b@example.com".to_string()],
            &[],
            &[],
            &[],
            "Hi",
            None,
            None,
            &options,
        );
        assert_eq!(payload["mail_name"], "welcome");
        assert_eq!(payload["replacements"]["first_name"], "Jane");
        assert_eq!(payload["replacements"]["order"]["number"], 42);
        assert_eq!(payload["fake"], true);
        assert_eq!(payload["store"], false);
        assert_eq!(payload["mailer"], "transactional");
    }

    #[test]
    fn payload_omits_empty_subject_so_template_supplies_it() {
        let payload = build_payload(
            "a@example.com",
            &["b@example.com".to_string()],
            &[],
            &[],
            &[],
            "",
            None,
            None,
            &MailcoachOptions::new("welcome"),
        );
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
