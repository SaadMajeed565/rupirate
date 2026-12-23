#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! Validated identifiers: email addresses, list ids, and tags.
//!
//! Everything that ends up in a provider request path or body is
//! validated here first, so a hostile value cannot escape the
//! path, inject a header, or smuggle a second address into one
//! subscribe call.

use std::fmt;

use crate::error::NewsletterError;

/// The longest email address accepted (the RFC 5321 path limit).
pub const MAX_EMAIL_BYTES: usize = 254;
/// The longest list identifier accepted.
pub const MAX_LIST_ID_BYTES: usize = 128;
/// The longest tag accepted.
pub const MAX_TAG_BYTES: usize = 100;
/// The most tags accepted in one call.
pub const MAX_TAGS: usize = 50;
/// The most merge fields accepted in one subscribe.
pub const MAX_MERGE_FIELDS: usize = 50;

/// A validated, normalized email address.
///
/// Normalization trims whitespace and lowercases the whole
/// address. Providers treat the local part case-insensitively in
/// practice, and Mailchimp's member hash is defined over the
/// lowercased address, so one canonical form keeps identity
/// stable across drivers.
///
/// Validation is deliberately stricter than RFC 5322: one `@`, a
/// dotted domain with an alphabetic TLD, no quoted local parts,
/// no address literals, no consecutive or edge dots. A newsletter
/// signup that needs those shapes is not a real subscriber.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EmailAddress(String);

impl EmailAddress {
    /// Validate and normalize an email address.
    ///
    /// # Errors
    ///
    /// [`NewsletterError::InvalidEmail`] for anything outside the
    /// accepted shape. The rejected value is not echoed.
    pub fn new(raw: &str) -> Result<Self, NewsletterError> {
        let address = raw.trim().to_ascii_lowercase();
        if address.is_empty()
            || address.len() > MAX_EMAIL_BYTES
            || !address.is_ascii()
            || address.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(NewsletterError::InvalidEmail);
        }
        let mut parts = address.split('@');
        let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(NewsletterError::InvalidEmail);
        };
        if local.is_empty()
            || local.len() > 64
            || local.starts_with('.')
            || local.ends_with('.')
            || local.contains("..")
            || !local
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b))
        {
            return Err(NewsletterError::InvalidEmail);
        }
        let labels: Vec<&str> = domain.split('.').collect();
        if labels.len() < 2 {
            return Err(NewsletterError::InvalidEmail);
        }
        for label in &labels {
            if label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(NewsletterError::InvalidEmail);
            }
        }
        let tld = labels[labels.len() - 1];
        if tld.len() < 2 || !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(NewsletterError::InvalidEmail);
        }
        Ok(Self(address))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EmailAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::str::FromStr for EmailAddress {
    type Err = NewsletterError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

/// A validated mailing-list identifier: a Mailchimp audience id, a
/// MailerLite group id, a Brevo list id, or a Mailcoach email-list
/// UUID. Only letters, digits, `-`, and `_` are accepted, so the
/// value can sit in a request path without escaping surprises.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListId(String);

impl ListId {
    /// # Errors
    ///
    /// [`NewsletterError::InvalidListId`] for an empty, overlong,
    /// or path-unsafe value.
    pub fn new(raw: &str) -> Result<Self, NewsletterError> {
        let id = raw.trim();
        if id.is_empty()
            || id.len() > MAX_LIST_ID_BYTES
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(NewsletterError::InvalidListId);
        }
        Ok(Self(id.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ListId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Validate one tag. Tags may contain spaces; control characters
/// and angle brackets may not, because tags are rendered back in
/// provider dashboards and emails.
pub(crate) fn validate_tag(raw: &str) -> Result<String, NewsletterError> {
    let tag = raw.trim();
    if tag.is_empty()
        || tag.len() > MAX_TAG_BYTES
        || tag.chars().any(|c| c.is_control() || c == '<' || c == '>')
    {
        return Err(NewsletterError::InvalidInput("tag"));
    }
    Ok(tag.to_string())
}

/// Validate a tag list: bounded, each tag valid, duplicates
/// removed keeping first order.
pub(crate) fn validate_tags(tags: &[String]) -> Result<Vec<String>, NewsletterError> {
    if tags.len() > MAX_TAGS {
        return Err(NewsletterError::InvalidInput("tag list"));
    }
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = validate_tag(tag)?;
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    Ok(out)
}

/// Validate a human name or merge-field value: bounded, no
/// control characters (a newline in a name is a header-injection
/// attempt once a provider puts it in an email).
pub(crate) fn validate_text(raw: &str, what: &'static str) -> Result<String, NewsletterError> {
    let text = raw.trim();
    // Angle brackets in a name are markup waiting for a provider
    // template or an admin UI to render them; bidi overrides
    // spoof display. Neither is a name.
    if text.len() > 255
        || text.chars().any(|c| {
            c.is_control()
                || matches!(c, '<' | '>')
                || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
    {
        return Err(NewsletterError::InvalidInput(what));
    }
    Ok(text.to_string())
}

/// Validate a merge-field key: providers key custom fields by a
/// short machine name (`FNAME`, `CITY`, `plan_tier`).
pub(crate) fn validate_merge_key(raw: &str) -> Result<String, NewsletterError> {
    let key = raw.trim();
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(NewsletterError::InvalidInput("merge field name"));
    }
    Ok(key.to_string())
}

/// Percent-encode a value for one URL path segment or query value.
/// Everything outside the RFC 3986 unreserved set is encoded, so
/// an email address in a path cannot break out of its segment.
pub(crate) fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

/// Clean a string that came back from a provider before it reaches
/// application code or a log: strip control characters and cap
/// the length. Provider responses are untrusted input.
pub(crate) fn sanitize_provider_text(raw: &str, max: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// A provider error code worth keeping: short and machine-shaped.
/// Anything else (sentences, addresses, markup) is dropped.
pub(crate) fn sanitize_error_code(raw: Option<&str>) -> Option<String> {
    let code = raw?.trim();
    if code.is_empty()
        || code.len() > 64
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return None;
    }
    Some(code.to_string())
}
