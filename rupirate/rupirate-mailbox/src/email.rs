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
        // Exactly one angle pair, closing at the end: a second
        // `<...>` or trailing text is a parser-differential
        // attempt, not an address. The display name never keeps
        // angle brackets or quotes, so it cannot forge a second
        // address when rendered back.
        let (name, address) = if raw.contains(['<', '>']) {
            let open = raw.find('<')?;
            if !raw.ends_with('>') || raw[open + 1..].contains('<') {
                return None;
            }
            let name = raw[..open].trim().trim_matches('"').trim();
            if name.contains('@') {
                // `ada@example.com <attacker@evil.example>`:
                // two addresses, one ambiguous sender.
                return None;
            }
            let name = sanitize_display_name(name);
            (
                (!name.is_empty()).then_some(name),
                raw[open + 1..raw.len() - 1].trim(),
            )
        } else {
            (None, raw)
        };
        let address = address.trim().to_ascii_lowercase();
        if !is_plausible_address(&address) {
            return None;
        }
        Some(Self { name, address })
    }

    /// An address with a display name supplied separately (the
    /// provider's structured fields), so the name is never
    /// reparsed as part of an address string.
    pub(crate) fn named(email: &str, name: &str) -> Option<Self> {
        let mut address = Self::parse(email)?;
        let name = sanitize_display_name(name);
        address.name = (!name.is_empty()).then_some(name);
        Some(address)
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
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b))
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && domain
            .rsplit('.')
            .next()
            .is_some_and(|tld| tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// A display name that can never forge another address when
/// rendered back as `Name <address>`: angle brackets and quotes
/// would let it close/reopen the address part, `@` would make
/// the name itself read as an address
/// (`victim@example.com <attacker@evil.example>`), and a comma
/// would split one rendered address into two in a list. All are
/// stripped, in both the parsed and the structured-field paths.
fn sanitize_display_name(name: &str) -> String {
    sanitize_text(&name.replace(['<', '>', '"', '@', ','], ""), 255)
}

/// Strip control characters and cap the length. Provider and
/// sender text is untrusted input.
pub(crate) fn sanitize_text(raw: &str, max: usize) -> String {
    raw.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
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
                | "mhtml"
                | "xhtml"
                | "xml"
                | "xsl"
                | "scf"
                | "url"
                | "apk"
                | "deb"
                | "rpm"
                | "psm1"
                | "vbe"
                | "jse"
                | "wsh"
                | "phtml"
                | "phar"
                | "asp"
                | "aspx"
                | "jsp"
                | "swf"
                | "xaml"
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
        return "attachment".to_string();
    }
    // Windows device names are not files there, with or without
    // an extension; a leading dash reads as a flag to CLI tools.
    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return format!("_{cleaned}");
    }
    if let Some(rest) = cleaned.strip_prefix('-') {
        return format!("_{rest}");
    }
    cleaned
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
    /// Whether the sender is authenticated: DMARC passed (the
    /// only verdict that aligns the visible `From` domain) and
    /// no reported SPF/DKIM verdict failed. SPF or DKIM passing
    /// alone proves nothing about the `From` header, so it never
    /// counts here. `false` covers both "failed" and "nobody
    /// checked".
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.dmarc == Some(AuthVerdict::Pass)
            && [self.spf, self.dkim]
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
    /// A verdict this crate does not know (a provider's `GRAY`,
    /// `PROCESSING_FAILED`, or a future value). Present but not
    /// passed: it must never read as "not checked", or
    /// `all_passed` would ignore it.
    Unknown,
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
            "" => None,
            _ => Some(Self::Unknown),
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

/// A provider spam score from its string form. `NaN` and the
/// infinities parse as `f64` but are not scores: a NaN compares
/// false against every threshold, so it would sail past any
/// `score > limit` filter. Non-finite is no score at all.
pub(crate) fn parse_spam_score(raw: Option<&str>) -> Option<f64> {
    raw.and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|score| score.is_finite())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_structured_display_name_cannot_forge_an_address() {
        // The provider's separate Name field is attacker-chosen:
        // `@` would make it read as a second address and a comma
        // would split the rendered address into two.
        let from = MailAddress::named("attacker@evil.example", "victim@example.com, CEO").unwrap();
        let name = from.name.as_deref().unwrap();
        assert!(!name.contains('@'), "{name}");
        assert!(!name.contains(','), "{name}");
        assert_eq!(MailAddress::parse_list(&from.to_string()).len(), 1);
        // The parsed path strips them too (quoted comma name).
        let parsed = MailAddress::parse("\"Doe, John\" <john@example.com>").unwrap();
        assert!(!parsed.name.as_deref().unwrap().contains(','));
    }

    #[test]
    fn non_finite_spam_scores_are_no_score() {
        for raw in ["NaN", "inf", "-inf", "infinity", "garbage", ""] {
            assert_eq!(parse_spam_score(Some(raw)), None, "{raw}");
        }
        assert_eq!(parse_spam_score(Some(" 2.5 ")), Some(2.5));
        assert_eq!(parse_spam_score(None), None);
    }

    #[test]
    fn an_unknown_verdict_is_present_but_not_passed() {
        assert_eq!(AuthVerdict::parse("GRAY"), Some(AuthVerdict::Unknown));
        assert_eq!(
            AuthVerdict::parse("PROCESSING_FAILED"),
            Some(AuthVerdict::Unknown)
        );
        assert_eq!(AuthVerdict::parse(""), None);
        let results = AuthenticationResults {
            spf: AuthVerdict::parse("GRAY"),
            dkim: Some(AuthVerdict::Pass),
            dmarc: Some(AuthVerdict::Pass),
        };
        assert!(!results.all_passed());
    }
}
