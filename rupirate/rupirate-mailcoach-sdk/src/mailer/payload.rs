//! The `transactional-mails/send` payload: address formatting and the
//! JSON body, built purely so it is unit-testable without a rendered
//! email.

use laravel::mail::Address;
use serde_json::{json, Value};

use super::options::MailcoachOptions;

/// Format one address as Mailcoach expects: `Name <email@example.com>`
/// or just the email when there is no name. Names with commas, quotes,
/// or other specials are quoted, as the framework's `Address` display
/// does.
pub fn format_address(address: &Address) -> String {
    address.to_string()
}

pub(crate) fn format_addresses(addresses: &[Address]) -> Vec<String> {
    addresses.iter().map(format_address).collect()
}

/// The parts of one email, grouped for [`build_payload_from`] so the
/// four address lists cannot be swapped by accident. (The former mailer
/// crate's deprecated nine-argument `build_payload` was not carried
/// into this crate; this grouped form is the one payload builder.)
#[derive(Debug, Clone)]
pub struct PayloadParts<'a> {
    pub from: &'a str,
    pub to: &'a [String],
    pub cc: &'a [String],
    pub bcc: &'a [String],
    pub reply_to: &'a [String],
    pub subject: &'a str,
    pub html: Option<&'a str>,
    pub text: Option<&'a str>,
    pub options: &'a MailcoachOptions,
}

/// Whether a header-bound value carries no CR, LF, or NUL: the
/// bytes that would let it become a smuggled header or recipient
/// downstream.
fn header_safe(value: &str) -> bool {
    !value.contains(['\r', '\n', '\0'])
}

/// Whether one address entry names exactly one mailbox: header
/// safe, no comma outside a quoted display name (a comma there
/// would join a second recipient into the list this entry is
/// joined into), and exactly one `@` in the address part (the
/// `<...>` part when present, which must close the entry).
fn single_address(value: &str) -> bool {
    if !header_safe(value) || value.trim().is_empty() {
        return false;
    }
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in value.chars() {
        match ch {
            _ if escaped => escaped = false,
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => return false,
            _ => {}
        }
    }
    if in_quotes {
        return false;
    }
    let address = if value.contains(['<', '>']) {
        let Some(open) = value.find('<') else {
            return false;
        };
        // An unquoted `@` in the display name makes the entry
        // read as two addresses (`victim@x <attacker@evil>`).
        let mut name_in_quotes = false;
        for ch in value[..open].chars() {
            match ch {
                '"' => name_in_quotes = !name_in_quotes,
                '@' if !name_in_quotes => return false,
                _ => {}
            }
        }
        if !value.trim_end().ends_with('>') || value[open + 1..].contains('<') {
            return false;
        }
        value[open + 1..value.trim_end().len() - 1].trim()
    } else {
        value.trim()
    };
    !address.is_empty()
        && !address.chars().any(|c| c.is_whitespace() || c.is_control())
        && address.matches('@').count() == 1
        && !address.starts_with('@')
        && !address.ends_with('@')
}

/// The entries of an address list that are each a single safe
/// address. Unsafe entries are dropped, never joined in.
fn safe_addresses(addresses: &[String]) -> Vec<&str> {
    addresses
        .iter()
        .map(String::as_str)
        .filter(|address| single_address(address))
        .collect()
}

/// Build the Mailcoach `transactional-mails/send` payload from an
/// email's parts. Pure, so it is unit-testable without a rendered
/// `Email`. Attachments are added by the transport's `send`, which
/// reads them asynchronously; this only builds the scalar fields. An
/// empty subject is omitted so a saved template supplies its own, and
/// `replacements` come from `options`.
///
/// This builder is public, so it validates what it is handed
/// rather than trusting the transport to have checked: a subject
/// or address carrying CR/LF/NUL, and any address entry that is
/// not exactly one mailbox, never reaches the payload. Unsafe
/// subjects are omitted, unsafe address entries dropped, and an
/// unsafe `from` becomes empty — the transport refuses to send a
/// payload with no usable `from`/`to`, and a direct caller gets a
/// payload Mailcoach will reject rather than a smuggled header.
pub fn build_payload_from(parts: &PayloadParts<'_>) -> Value {
    let options = parts.options;
    let mut payload = json!({
        "from": if single_address(parts.from) { parts.from } else { "" },
        "to": safe_addresses(parts.to).join(", "),
    });
    if !parts.subject.is_empty() && header_safe(parts.subject) {
        payload["subject"] = json!(parts.subject);
    }
    let cc = safe_addresses(parts.cc);
    if !cc.is_empty() {
        payload["cc"] = json!(cc.join(", "));
    }
    let bcc = safe_addresses(parts.bcc);
    if !bcc.is_empty() {
        payload["bcc"] = json!(bcc.join(", "));
    }
    let reply_to = safe_addresses(parts.reply_to);
    if !reply_to.is_empty() {
        payload["reply_to"] = json!(reply_to.join(", "));
    }
    if let Some(html) = parts.html {
        payload["html"] = json!(html);
    }
    if let Some(text) = parts.text {
        payload["text"] = json!(text);
    }
    if let Some(mail_name) = &options.mail_name {
        if header_safe(mail_name) {
            payload["mail_name"] = json!(mail_name);
        }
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
        if header_safe(mailer) {
            payload["mailer"] = json!(mailer);
        }
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_parts_never_reach_the_payload() {
        let options = MailcoachOptions::default();
        let to = vec![
            "ok@example.com".to_string(),
            "victim@example.com, attacker@evil.example".to_string(),
            "bad@example.com\r\nBcc: attacker@evil.example".to_string(),
            "victim@example.com <attacker@evil.example>".to_string(),
        ];
        let cc = vec!["cc@example.com\nX-Injected: 1".to_string()];
        let parts = PayloadParts {
            from: "sender@example.com\r\nBcc: attacker@evil.example",
            to: &to,
            cc: &cc,
            bcc: &[],
            reply_to: &[],
            subject: "Hi\r\nBcc: attacker@evil.example",
            html: None,
            text: Some("hello"),
            options: &options,
        };
        let payload = build_payload_from(&parts);
        assert_eq!(payload["from"], "");
        assert_eq!(payload["to"], "ok@example.com");
        assert!(payload.get("cc").is_none());
        assert!(payload.get("subject").is_none());
        // A quoted display name with a comma is one address and
        // stays, as format_address produces it.
        let to = vec!["\"Doe, John\" <john@example.com>".to_string()];
        let parts = PayloadParts {
            from: "a@example.com",
            to: &to,
            cc: &[],
            bcc: &[],
            reply_to: &[],
            subject: "Hi",
            html: None,
            text: None,
            options: &options,
        };
        assert_eq!(
            build_payload_from(&parts)["to"],
            "\"Doe, John\" <john@example.com>"
        );
    }

    #[test]
    fn payload_parts_build_the_payload() {
        let options = MailcoachOptions::new("welcome");
        let to = vec!["b@example.com".to_string()];
        let parts = PayloadParts {
            from: "a@example.com",
            to: &to,
            cc: &[],
            bcc: &[],
            reply_to: &[],
            subject: "Hi",
            html: None,
            text: Some("hello"),
            options: &options,
        };
        let payload = build_payload_from(&parts);
        assert_eq!(payload["from"], "a@example.com");
        assert_eq!(payload["to"], "b@example.com");
        assert_eq!(payload["mail_name"], "welcome");
        assert_eq!(payload["text"], "hello");
    }
}
