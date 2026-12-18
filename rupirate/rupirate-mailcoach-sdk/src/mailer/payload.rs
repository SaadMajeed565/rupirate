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

/// Build the Mailcoach `transactional-mails/send` payload from an
/// email's parts. Pure, so it is unit-testable without a rendered
/// `Email`. Attachments are added by the transport's `send`, which
/// reads them asynchronously; this only builds the scalar fields. An
/// empty subject is omitted so a saved template supplies its own, and
/// `replacements` come from `options`.
pub fn build_payload_from(parts: &PayloadParts<'_>) -> Value {
    let options = parts.options;
    let mut payload = json!({
        "from": parts.from,
        "to": parts.to.join(", "),
    });
    if !parts.subject.is_empty() {
        payload["subject"] = json!(parts.subject);
    }
    if !parts.cc.is_empty() {
        payload["cc"] = json!(parts.cc.join(", "));
    }
    if !parts.bcc.is_empty() {
        payload["bcc"] = json!(parts.bcc.join(", "));
    }
    if !parts.reply_to.is_empty() {
        payload["reply_to"] = json!(parts.reply_to.join(", "));
    }
    if let Some(html) = parts.html {
        payload["html"] = json!(html);
    }
    if let Some(text) = parts.text {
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

#[cfg(test)]
mod tests {
    use super::*;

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
