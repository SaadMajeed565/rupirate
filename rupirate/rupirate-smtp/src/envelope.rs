use laravel::mail::Email;

use crate::error::{SmtpError, Stage};

/// The SMTP envelope of one email: who it is from, and everyone it
/// is delivered to.
///
/// The framework renders and checks an [`Email`] before a transport
/// sees it, and its MIME form deliberately has no `Bcc` header. The
/// envelope is where blind copies go: `to`, `cc`, and `bcc` all
/// become `RCPT TO` commands, deduplicated case-insensitively, so a
/// person in both `To` and `Bcc` receives one copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    from: String,
    recipients: Vec<String>,
}

/// The most recipients one message may have. SMTP servers must
/// accept at least 100; 1000 is the common submission ceiling.
pub const MAX_RECIPIENTS: usize = 1000;

/// The most raw recipient entries one envelope build will scan,
/// duplicates included, so a flooded iterator cannot burn CPU
/// before the deduplicated cap applies.
pub const MAX_RECIPIENT_ENTRIES: usize = 10_000;

impl Envelope {
    /// Build the envelope from a rendered email, checking every
    /// address again before it can reach a protocol command. The
    /// framework already validated them; this is defense in depth
    /// against header and command injection, so an address with a
    /// line break or angle bracket fails here instead of becoming
    /// an extra SMTP command.
    pub fn from_email(email: &Email) -> Result<Self, SmtpError> {
        let from = check_address(email.from().email())?;
        let mut recipients: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut entries = 0_usize;
        for address in email.to().iter().chain(email.cc()).chain(email.bcc()) {
            entries += 1;
            if entries > MAX_RECIPIENT_ENTRIES {
                return Err(SmtpError::permanent(
                    Stage::Envelope,
                    format!("email names more than {MAX_RECIPIENT_ENTRIES} recipient entries"),
                ));
            }
            let checked = check_address(address.email())?;
            if seen.insert(checked.to_ascii_lowercase()) {
                recipients.push(checked);
                if recipients.len() > MAX_RECIPIENTS {
                    return Err(SmtpError::permanent(
                        Stage::Envelope,
                        format!("email has more than {MAX_RECIPIENTS} recipients"),
                    ));
                }
            }
        }
        if recipients.is_empty() {
            return Err(SmtpError::permanent(
                Stage::Envelope,
                "email has no recipients",
            ));
        }
        if recipients.len() > MAX_RECIPIENTS {
            return Err(SmtpError::permanent(
                Stage::Envelope,
                format!(
                    "email has {} recipients; SMTP sends at most {MAX_RECIPIENTS} per message",
                    recipients.len()
                ),
            ));
        }
        Ok(Self { from, recipients })
    }

    /// Build an envelope directly, with the same address checks.
    /// Useful with [`SmtpTransport::send_raw`](crate::SmtpTransport::send_raw)
    /// outside the framework mail flow.
    pub fn new(
        from: &str,
        recipients: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, SmtpError> {
        let from = check_address(from)?;
        let mut checked: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut entries = 0_usize;
        for recipient in recipients {
            entries += 1;
            if entries > MAX_RECIPIENT_ENTRIES {
                return Err(SmtpError::permanent(
                    Stage::Envelope,
                    format!("envelope names more than {MAX_RECIPIENT_ENTRIES} recipient entries"),
                ));
            }
            let address = check_address(recipient.as_ref())?;
            if seen.insert(address.to_ascii_lowercase()) {
                checked.push(address);
                if checked.len() > MAX_RECIPIENTS {
                    return Err(SmtpError::permanent(
                        Stage::Envelope,
                        format!("envelope has more than {MAX_RECIPIENTS} recipients"),
                    ));
                }
            }
        }
        if checked.is_empty() {
            return Err(SmtpError::permanent(
                Stage::Envelope,
                "envelope has no recipients",
            ));
        }
        if checked.len() > MAX_RECIPIENTS {
            return Err(SmtpError::permanent(
                Stage::Envelope,
                format!("envelope has more than {MAX_RECIPIENTS} recipients"),
            ));
        }
        Ok(Self {
            from,
            recipients: checked,
        })
    }

    /// The `MAIL FROM` address.
    #[must_use]
    pub fn from(&self) -> &str {
        &self.from
    }

    /// Every `RCPT TO` address, in order, without duplicates.
    #[must_use]
    pub fn recipients(&self) -> &[String] {
        &self.recipients
    }
}

/// Check one address is safe to put inside `MAIL FROM:<...>`.
///
/// This is intentionally stricter than full RFC 5322: no quoted
/// local parts, no comments, no whitespace or controls anywhere, one
/// `@`, a dotted or single-label domain of letters, digits, and
/// hyphens (or an `[IP]` literal). The framework's own validation
/// already rejects stranger shapes; anything this check rejects
/// would be a command-injection risk on the wire.
pub(crate) fn check_address(address: &str) -> Result<String, SmtpError> {
    let invalid = || {
        SmtpError::permanent(
            Stage::Envelope,
            format!(
                "address `{}` is not a valid SMTP envelope address",
                crate::settings::scrub_for_message(address)
            ),
        )
    };
    if address.is_empty() || address.len() > 254 {
        return Err(invalid());
    }
    if address
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\\' | ','))
    {
        return Err(invalid());
    }
    let Some((local, domain)) = address.rsplit_once('@') else {
        return Err(invalid());
    };
    if local.is_empty()
        || local.len() > 64
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '!' | '#'
                        | '$'
                        | '%'
                        | '&'
                        | '\''
                        | '*'
                        | '+'
                        | '-'
                        | '/'
                        | '='
                        | '?'
                        | '^'
                        | '_'
                        | '`'
                        | '{'
                        | '|'
                        | '}'
                        | '~'
                        | '.'
                )
        })
    {
        return Err(invalid());
    }
    if let Some(inner) = domain.strip_prefix('[').and_then(|d| d.strip_suffix(']')) {
        let ip = inner.strip_prefix("IPv6:").unwrap_or(inner);
        if ip.parse::<std::net::IpAddr>().is_err() {
            return Err(invalid());
        }
        return Ok(address.to_owned());
    }
    if domain.is_empty()
        || domain.len() > 253
        || domain.starts_with(['.', '-'])
        || domain.ends_with(['.', '-'])
        || domain.contains("..")
        || !domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        || domain
            .split('.')
            .any(|label| label.is_empty() || label.starts_with('-') || label.ends_with('-'))
    {
        return Err(invalid());
    }
    Ok(address.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_addresses_pass() {
        for address in [
            "taylor@laravel.com",
            "first.last+tag@sub.example.co.uk",
            "user@[127.0.0.1]",
            "a@localhost",
        ] {
            assert!(check_address(address).is_ok(), "{address}");
        }
    }

    #[test]
    fn injection_shaped_addresses_fail() {
        for address in [
            "victim@example.com\r\nRCPT TO:<evil@example.com>",
            "victim@example.com>\r\nDATA",
            "a b@example.com",
            "a@@example.com",
            "@example.com",
            "a@",
            "a@example..com",
            "\"quoted\"@example.com",
            "a@example.com,b@example.com",
            "üser@example.com",
        ] {
            assert!(check_address(address).is_err(), "{address:?}");
        }
    }

    #[test]
    fn recipients_dedupe_case_insensitively() {
        let envelope = Envelope::new(
            "a@example.com",
            ["B@example.com", "b@EXAMPLE.com", "c@example.com"],
        )
        .unwrap();
        assert_eq!(envelope.recipients(), ["B@example.com", "c@example.com"]);
    }
}
