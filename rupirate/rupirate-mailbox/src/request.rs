#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! The raw webhook delivery a driver verifies and parses, and
//! the size limits every driver enforces.

use crate::error::MailboxError;

/// Size limits for one inbound delivery. Every driver enforces
/// the same limits, so a provider cannot be the unbounded one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest raw payload accepted, in bytes.
    pub max_payload_bytes: usize,
    /// The largest single attachment accepted, in bytes.
    pub max_attachment_bytes: usize,
    /// The largest attachment total accepted, in bytes.
    pub max_total_attachment_bytes: usize,
    /// The most attachments accepted.
    pub max_attachments: usize,
    /// The largest text or HTML body kept, in bytes. A body over
    /// the cap refuses the delivery rather than truncating it
    /// silently.
    pub max_body_bytes: usize,
}

/// The hard payload ceiling, whatever the configuration says. An
/// inbound email bigger than this is refused while it is read.
pub const HARD_MAX_PAYLOAD_BYTES: usize = 25 * 1024 * 1024;

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_payload_bytes: 10 * 1024 * 1024,
            max_attachment_bytes: 10 * 1024 * 1024,
            max_total_attachment_bytes: 20 * 1024 * 1024,
            max_attachments: 20,
            max_body_bytes: 2 * 1024 * 1024,
        }
    }
}

impl Limits {
    /// Clamp every limit to a sane range, so a configuration
    /// mistake cannot unbound the endpoint or refuse all mail.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        self.max_payload_bytes = self.max_payload_bytes.clamp(1024, HARD_MAX_PAYLOAD_BYTES);
        self.max_attachment_bytes = self
            .max_attachment_bytes
            .clamp(1024, HARD_MAX_PAYLOAD_BYTES);
        self.max_total_attachment_bytes = self
            .max_total_attachment_bytes
            .clamp(1024, HARD_MAX_PAYLOAD_BYTES);
        self.max_attachments = self.max_attachments.clamp(0, 100);
        self.max_body_bytes = self.max_body_bytes.clamp(1024, HARD_MAX_PAYLOAD_BYTES);
        self
    }

    pub(crate) fn check_payload(&self, len: usize) -> Result<(), MailboxError> {
        if len > self.max_payload_bytes {
            return Err(MailboxError::TooLarge("payload"));
        }
        Ok(())
    }

    pub(crate) fn check_body(&self, body: Option<&str>) -> Result<(), MailboxError> {
        if body.is_some_and(|body| body.len() > self.max_body_bytes) {
            return Err(MailboxError::TooLarge("email body"));
        }
        Ok(())
    }

    pub(crate) fn check_attachments(
        &self,
        sizes: impl IntoIterator<Item = usize>,
    ) -> Result<(), MailboxError> {
        let mut count = 0usize;
        let mut total = 0usize;
        for size in sizes {
            count += 1;
            if count > self.max_attachments {
                return Err(MailboxError::TooLarge("attachment count"));
            }
            if size > self.max_attachment_bytes {
                return Err(MailboxError::TooLarge("attachment"));
            }
            total = total.saturating_add(size);
            if total > self.max_total_attachment_bytes {
                return Err(MailboxError::TooLarge("attachment total"));
            }
        }
        Ok(())
    }
}

/// One file part from a multipart delivery.
#[derive(Clone, PartialEq, Eq)]
pub struct RawFile {
    /// The form field name, such as `attachment-1`.
    pub field: String,
    pub filename: String,
    pub content_type: String,
    pub content: Vec<u8>,
}

impl std::fmt::Debug for RawFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawFile")
            .field("field", &self.field)
            .field("filename", &self.filename)
            .field("size", &self.content.len())
            .finish()
    }
}

/// One raw webhook delivery, in the shape the provider sent it.
///
/// [`WebhookRequest::from_request`] builds this from the
/// framework request for JSON and form-encoded deliveries, and
/// `Mailbox::receive_request` is the one-call path. Mailgun and
/// SendGrid post `multipart/form-data`, which the framework
/// reads into input fields and uploaded files rather than raw
/// bytes; for those, extract the fields and files in your own
/// handler (a validated struct with `UploadedFile` fields) and
/// build the request with [`WebhookRequest::form`]. Signature
/// verification happens in the driver either way, over the same
/// fields.
#[derive(Clone, Default)]
pub struct WebhookRequest {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    form: Vec<(String, String)>,
    files: Vec<RawFile>,
}

impl std::fmt::Debug for WebhookRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebhookRequest")
            .field("headers", &self.headers.len())
            .field("body_bytes", &self.body.len())
            .field("form_fields", &self.form.len())
            .field("files", &self.files.len())
            .finish()
    }
}

impl WebhookRequest {
    /// A JSON (or otherwise raw-bodied) delivery.
    #[must_use]
    pub fn raw(headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        Self {
            headers,
            body,
            form: Vec::new(),
            files: Vec::new(),
        }
    }

    /// A form delivery: text fields and file parts, as a
    /// multipart or form-encoded provider sent them. The raw
    /// body may also be set with [`WebhookRequest::with_body`]
    /// when a signature covers it.
    #[must_use]
    pub fn form(
        headers: Vec<(String, String)>,
        form: Vec<(String, String)>,
        files: Vec<RawFile>,
    ) -> Self {
        Self {
            headers,
            body: Vec::new(),
            form,
            files,
        }
    }

    /// Build a delivery straight from the framework request: the
    /// exact raw body bytes and the headers, read for you.
    ///
    /// In a handler the framework has already read the body; in
    /// middleware this reads it first, under the route's body
    /// limit. The bytes are the ones the provider signed, never a
    /// re-serialized body, so a signature over the raw body
    /// (Resend's Svix scheme, SendGrid's signed webhooks)
    /// verifies over exactly what arrived. A form-encoded body
    /// is also parsed into fields, with the raw body kept. Every
    /// header is carried over, so a custom driver sees its own
    /// signature header too.
    ///
    /// A multipart body is refused: the framework reads it into
    /// input fields and uploaded files and does not keep the raw
    /// bytes, and there is no generic way to read every field
    /// and file back out of a framework request. Mailgun and
    /// SendGrid post multipart; for those, extract the fields
    /// and files in your own handler and build the delivery with
    /// [`WebhookRequest::form`].
    ///
    /// # Errors
    ///
    /// [`MailboxError::MalformedPayload`] for a multipart body or
    /// a body the framework could not read, and
    /// [`MailboxError::TooLarge`] for a body over the route's
    /// body limit.
    pub async fn from_request(request: &mut laravel::http::Request) -> Result<Self, MailboxError> {
        let content_type = request
            .header("content-type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let media_type = content_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if media_type == "multipart/form-data" {
            return Err(MailboxError::MalformedPayload(
                "multipart deliveries need WebhookRequest::form: the framework does not keep the raw multipart body",
            ));
        }
        request.load_input().await.map_err(|error| {
            if error.status().as_u16() == 413 {
                MailboxError::TooLarge("payload")
            } else {
                MailboxError::MalformedPayload("the request body could not be read")
            }
        })?;
        let body =
            request
                .content()
                .map(|bytes| bytes.to_vec())
                .ok_or(MailboxError::MalformedPayload(
                    "the request has no raw body",
                ))?;
        // Every header, bounded: a delivery with more headers
        // than this is not a provider webhook. Values that are
        // not visible ASCII are dropped, which fails signature
        // verification closed rather than guessing at the bytes.
        let mut headers = Vec::new();
        for (name, value) in request.headers().iter() {
            if headers.len() >= 256 {
                return Err(MailboxError::MalformedPayload("too many headers"));
            }
            if let Ok(value) = value.to_str() {
                headers.push((name.as_str().to_owned(), value.to_owned()));
            }
        }
        if media_type == "application/x-www-form-urlencoded" {
            let form = parse_form_body(&body);
            Ok(Self::form(headers, form, Vec::new()).with_body(body))
        } else {
            Ok(Self::raw(headers, body))
        }
    }

    #[must_use]
    pub fn with_body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    /// One header's value by name (case-insensitive).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The raw body bytes (empty for a form delivery built
    /// without one).
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// One form field's value by name.
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&str> {
        self.form
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn fields(&self) -> impl Iterator<Item = (&str, &str)> {
        self.form
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }

    #[must_use]
    pub fn files(&self) -> &[RawFile] {
        &self.files
    }

    /// The delivery's total size across body, fields, and files,
    /// for the payload cap.
    pub(crate) fn total_bytes(&self) -> usize {
        self.body.len()
            + self
                .form
                .iter()
                .map(|(name, value)| name.len() + value.len())
                .sum::<usize>()
            + self
                .files
                .iter()
                .map(|file| file.content.len())
                .sum::<usize>()
    }
}

/// Parse an `application/x-www-form-urlencoded` body into fields.
/// Bounded: at most 200 fields, each value already bounded by
/// the payload cap. Malformed percent-escapes are kept literal
/// rather than failing the delivery; signature checks over the
/// fields will refuse a tampered value anyway.
pub(crate) fn parse_form_body(body: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(body);
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .take(200)
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) => (percent_decode(name), percent_decode(value)),
            None => (percent_decode(pair), String::new()),
        })
        .collect()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
