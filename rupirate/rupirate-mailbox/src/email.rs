#![allow(dead_code)] // helpers serve the feature-gated drivers; a build with fewer drivers leaves some unused
//! The inbound email vocabulary: addresses, the message,
//! attachments, and authentication results.
//!
//! Everything in here came from a stranger. The sender address
//! is a claim, the HTML body is untrusted markup, and attachment
//! filenames are attacker-chosen. The types sanitize what can be
//! sanitized (filenames, header values, display names) and state
//! plainly what cannot be: a verified webhook proves the
//! provider sent the delivery, not that the named sender sent
//! the email. Only the provider's SPF/DKIM/DMARC verdicts speak
//! to that, and only when the provider checked them.

use std::path::{Path, PathBuf};

use crate::error::MailboxError;

/// The most headers kept from one message.
pub const MAX_HEADERS: usize = 100;
/// The longest header value kept.
pub const MAX_HEADER_VALUE_BYTES: usize = 4096;
/// The longest subject kept.
pub const MAX_SUBJECT_BYTES: usize = 998;

/// One email address with an optional display name, parsed from
/// `Ada Lovelace <ada@example.com>` or a bare address.
///
/// The address is normalized to lowercase. It is the address the
/// sender claimed, which anyone can forge; see
/// [`AuthenticationResults`] before trusting it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MailAddress {
    pub name: Option<String>,
    pub address: String,
}

impl MailAddress {
    /// Parse one address. Returns `None` for a value with no
    /// plausible address in it; drivers drop unparseable
    /// recipients and refuse a message with no parseable sender
    /// or recipient at all.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let (name, address) = match (raw.rfind('<'), raw.rfind('>')) {
            (Some(open), Some(close)) if open < close => {
                let name = raw[..open].trim().trim_matches('"').trim();
                let name = sanitize_text(name, 255);
                (
                    (!name.is_empty()).then_some(name),
                    raw[open + 1..close].trim(),
                )
            }
            _ => (None, raw),
        };
        let address = address.trim().to_ascii_lowercase();
        if !is_plausible_address(&address) {
            return None;
        }
        Some(Self { name, address })
    }

    /// Parse a comma-separated address list. Commas inside quoted
    /// display names do not split. Unparseable entries are
    /// dropped; the list is capped.
    #[must_use]
    pub fn parse_list(raw: &str) -> Vec<Self> {
        let mut out = Vec::new();
        let mut current = String::new();
        let mut in_quotes = false;
        let mut in_angles = false;
        for ch in raw.chars() {
            match ch {
                '"' => {
                    in_quotes = !in_quotes;
                    current.push(ch);
                }
                '<' if !in_quotes => {
                    in_angles = true;
                    current.push(ch);
                }
                '>' if !in_quotes => {
                    in_angles = false;
                    current.push(ch);
                }
                ',' if !in_quotes && !in_angles => {
                    if let Some(address) = Self::parse(&current) {
                        out.push(address);
                    }
                    current.clear();
                }
                _ => current.push(ch),
            }
            if out.len() >= 100 {
                return out;
            }
        }
        if let Some(address) = Self::parse(&current) {
            out.push(address);
        }
        out
    }

    /// The domain part of the address.
    #[must_use]
    pub fn domain(&self) -> &str {
        self.address.rsplit('@').next().unwrap_or_default()
    }
}

impl std::fmt::Display for MailAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.name {
            Some(name) => write!(f, "{name} <{}>", self.address),
            None => f.write_str(&self.address),
        }
    }
}

/// A deliberately plain address shape check: one `@`, a dotted
/// domain, no whitespace or control characters. Inbound mail
/// includes odd-but-real addresses; this refuses only what
/// cannot be routed or replied to.
pub(crate) fn is_plausible_address(address: &str) -> bool {
    if address.is_empty()
        || address.len() > 254
        || !address.is_ascii()
        || address.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let mut parts = address.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Strip control characters and cap the length. Provider and
/// sender text is untrusted input.
pub(crate) fn sanitize_text(raw: &str, max: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// One attachment. The filename is already sanitized to a plain
/// file name with no directory parts; the content type is what
/// the sender claimed and proves nothing about the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    filename: String,
    content_type: String,
    content: Vec<u8>,
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachment")
            .field("filename", &self.filename)
            .field("content_type", &self.content_type)
            .field("size", &self.content.len())
            .finish()
    }
}

impl Attachment {
    pub(crate) fn new(filename: &str, content_type: &str, content: Vec<u8>) -> Self {
        Self {
            filename: sanitize_filename(filename),
            content_type: sanitize_content_type(content_type),
            content,
        }
    }

    /// The sanitized file name: no path separators, no leading
    /// dots, no control characters, bounded length. Safe to join
    /// onto a directory, though [`Attachment::save_to`] does that
    /// for you.
    #[must_use]
    pub fn filename(&self) -> &str {
        &self.filename
    }

    /// The claimed content type, sanitized to a `type/subtype`
    /// shape. It is sender-controlled: sniff the bytes yourself
    /// before trusting it, and never serve an attachment inline
    /// from your own origin on its say-so.
    #[must_use]
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    #[must_use]
    pub fn size(&self) -> usize {
        self.content.len()
    }

    #[must_use]
    pub fn content(&self) -> &[u8] {
        &self.content
    }

    /// Whether the filename's extension is one that executes or
    /// renders as active content on common systems. A hint for
    /// quarantine policies, not a safety proof: content sniffing
    /// is still yours to do.
    #[must_use]
    pub fn has_risky_extension(&self) -> bool {
        let extension = self
            .filename
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        matches!(
            extension.as_str(),
            "exe"
                | "dll"
                | "com"
                | "bat"
                | "cmd"
                | "sh"
                | "ps1"
                | "vbs"
                | "js"
                | "jar"
                | "msi"
                | "scr"
                | "html"
                | "htm"
                | "svg"
                | "php"
                | "app"
                | "dmg"
                | "iso"
                | "img"
                | "lnk"
                | "hta"
                | "wsf"
                | "reg"
                | "cpl"
                | "gadget"
                | "application"
        )
    }

    /// Write the attachment into an existing directory under its
    /// sanitized name. Refuses to overwrite an existing file, so
    /// a second delivery cannot replace the first one's evidence,
    /// and the name can never escape the directory.
    ///
    /// # Errors
    ///
    /// [`MailboxError::Handler`] when the directory does not
    /// exist, the file already exists, or the write fails. The
    /// message names no paths.
    pub fn save_to(&self, directory: &Path) -> Result<PathBuf, MailboxError> {
        use std::io::Write;
        if !directory.is_dir() {
            return Err(MailboxError::Handler("attachment directory missing"));
        }
        let path = directory.join(&self.filename);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| MailboxError::Handler("attachment could not be written"))?;
        file.write_all(&self.content)
            .map_err(|_| MailboxError::Handler("attachment could not be written"))?;
        Ok(path)
    }
}

/// Reduce an attacker-chosen filename to a plain file name:
/// last path component only (both separator kinds), no leading
/// dots, no control or shell-hostile characters, bounded, and
/// never empty.
pub(crate) fn sanitize_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .trim_start_matches('.')
        .trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .take(200)
        .collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        "attachment".to_string()
    } else {
        cleaned
    }
}

fn sanitize_content_type(raw: &str) -> String {
    let value = raw
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let valid = value.len() <= 127
        && value.split_once('/').is_some_and(|(kind, subtype)| {
            !kind.is_empty()
                && !subtype.is_empty()
                && kind
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
                && subtype
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
        });
    if valid {
        value
    } else {
        "application/octet-stream".to_string()
    }
}

/// What the provider reported about sender authentication, when
/// it reported anything.
///
/// A webhook signature proves the provider delivered this email.
/// It does not prove the named sender sent it: anyone can put
/// any address in a `From` header. These verdicts are the
/// provider's SPF, DKIM, and DMARC checks on the sending domain.
/// Route on the sender address for convenience if you like, but
/// authorize on these verdicts, and treat `None` as "not
/// checked", never as "passed".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthenticationResults {
    pub spf: Option<AuthVerdict>,
    pub dkim: Option<AuthVerdict>,
    pub dmarc: Option<AuthVerdict>,
}

impl AuthenticationResults {
    /// Whether every reported verdict passed and at least one
    /// was reported. `false` covers both "failed" and "nobody
    /// checked".
    #[must_use]
    pub fn all_passed(&self) -> bool {
        let verdicts = [self.spf, self.dkim, self.dmarc];
        verdicts.iter().flatten().count() > 0
            && verdicts
                .iter()
                .flatten()
                .all(|verdict| *verdict == AuthVerdict::Pass)
    }
}

/// One authentication check's outcome, in provider-neutral terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthVerdict {
    Pass,
    Fail,
    SoftFail,
    Neutral,
    None,
    Temperror,
    Permerror,
}

impl AuthVerdict {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pass" => Some(Self::Pass),
            "fail" => Some(Self::Fail),
            "softfail" => Some(Self::SoftFail),
            "neutral" => Some(Self::Neutral),
            "none" => Some(Self::None),
            "temperror" => Some(Self::Temperror),
            "permerror" => Some(Self::Permerror),
            _ => None,
        }
    }
}

/// One inbound email, parsed and bounded.
#[derive(Clone, PartialEq)]
pub struct InboundEmail {
    /// The provider's delivery or message identifier, when it
    /// sent one. This is the deduplication key.
    pub id: Option<String>,
    /// The provider name: `mailgun`, `postmark`, `sendgrid`,
    /// `ses`, or `resend`.
    pub provider: &'static str,
    /// The claimed sender. See [`AuthenticationResults`] before
    /// trusting it.
    pub from: MailAddress,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    /// The `Reply-To` address, when the sender set one. It is as
    /// forgeable as `from`.
    pub reply_to: Option<MailAddress>,
    pub subject: String,
    pub text_body: Option<String>,
    /// The HTML body, exactly as sent. This is untrusted markup
    /// from a stranger: rendering it in a browser without a
    /// sanitizer is stored XSS. Prefer `text_body` for display,
    /// or sanitize with a real HTML sanitizer and serve it from
    /// a separate origin. [`InboundEmail::escaped_html_body`]
    /// gives you the body as inert text.
    pub html_body: Option<String>,
    /// Headers, sanitized and capped. Names are lowercased.
    pub headers: Vec<(String, String)>,
    pub attachments: Vec<Attachment>,
    pub authentication: AuthenticationResults,
    /// The provider's spam score, when it sent one. The scale is
    /// the provider's own.
    pub spam_score: Option<f64>,
}

impl std::fmt::Debug for InboundEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Bodies and attachment contents stay out of Debug: logs
        // get the shape of the email, not its contents.
        f.debug_struct("InboundEmail")
            .field("id", &self.id)
            .field("provider", &self.provider)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("subject", &self.subject)
            .field("text_body_bytes", &self.text_body.as_ref().map(String::len))
            .field("html_body_bytes", &self.html_body.as_ref().map(String::len))
            .field("attachments", &self.attachments.len())
            .finish()
    }
}

impl InboundEmail {
    /// One header's value by name (case-insensitive).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The address a reply should go to: `Reply-To` when set,
    /// otherwise the sender. Send the reply through the
    /// framework's mail (`laravel::mail::to(..).send(..)`); this
    /// package receives, the framework sends.
    #[must_use]
    pub fn reply_recipient(&self) -> &MailAddress {
        self.reply_to.as_ref().unwrap_or(&self.from)
    }

    /// The subject for a reply: the original with one `Re:`
    /// prefix, never a stack of them.
    #[must_use]
    pub fn reply_subject(&self) -> String {
        let subject = self.subject.trim();
        if subject.to_ascii_lowercase().starts_with("re:") {
            subject.to_string()
        } else if subject.is_empty() {
            "Re: (no subject)".to_string()
        } else {
            format!("Re: {subject}")
        }
    }

    /// The HTML body escaped as inert text, safe to embed in a
    /// page that shows the raw markup. This is not a sanitizer
    /// and does not make the HTML renderable; it makes it
    /// displayable as text.
    #[must_use]
    pub fn escaped_html_body(&self) -> Option<String> {
        self.html_body.as_ref().map(|html| {
            html.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&#39;")
        })
    }
}

/// Clean and cap a header list from a provider.
pub(crate) fn sanitize_headers(
    headers: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    headers
        .into_iter()
        .filter_map(|(name, value)| {
            let name = name.trim().to_ascii_lowercase();
            if name.is_empty()
                || name.len() > 128
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return None;
            }
            Some((name, sanitize_text(&value, MAX_HEADER_VALUE_BYTES)))
        })
        .take(MAX_HEADERS)
        .collect()
}
