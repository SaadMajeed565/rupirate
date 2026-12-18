//! Per-email Mailcoach options: saved template, replacements, and the
//! fake/store/mailer switches.

use std::collections::HashMap;

use laravel::mail::TransportOption;
use serde_json::Value;

/// Largest number of template replacements one email may carry.
pub const MAX_REPLACEMENTS: usize = 256;
/// Largest serialized `replacements` object one email may carry.
pub const MAX_REPLACEMENTS_BYTES: usize = 1024 * 1024;

/// Per-email options for the Mailcoach transport, attached to a mailable
/// with `Message::with(MailcoachOptions { .. })` or the builder:
///
/// ```rust
/// use rupirate_mailcoach_sdk::MailcoachOptions;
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

impl MailcoachOptions {
    /// Check the options can be sent as built: names are non-empty and
    /// free of control characters, and replacements stay within the
    /// caps above. The transport runs this before anything is posted,
    /// so a bad option fails the send instead of reaching Mailcoach.
    pub fn validate(&self) -> laravel::Result<()> {
        for (what, name) in [("mail_name", &self.mail_name), ("mailer", &self.mailer)] {
            if let Some(name) = name {
                if name.trim().is_empty()
                    || name.chars().any(|c| c.is_control())
                    || name.len() > 255
                {
                    return Err(laravel::Error::msg(format!(
                        "Mailcoach {what} must be a non-empty name of at most 255 bytes without control characters"
                    )));
                }
            }
        }
        if self.replacements.len() > MAX_REPLACEMENTS {
            return Err(laravel::Error::msg(format!(
                "Mailcoach replacements hold {} entries; at most {MAX_REPLACEMENTS} are sent",
                self.replacements.len()
            )));
        }
        for key in self.replacements.keys() {
            if key.is_empty() || key.chars().any(|c| c.is_control()) || key.len() > 255 {
                return Err(laravel::Error::msg(
                    "Mailcoach replacement names must be non-empty, at most 255 bytes, and free of control characters",
                ));
            }
        }
        let serialized = serde_json::to_vec(&self.replacements).unwrap_or_default();
        if serialized.len() > MAX_REPLACEMENTS_BYTES {
            return Err(laravel::Error::msg(
                "Mailcoach replacements are larger than 1 MiB serialized",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_empty_names_and_oversized_replacements() {
        assert!(MailcoachOptions::new("welcome").validate().is_ok());
        assert!(MailcoachOptions::new("").validate().is_err());
        assert!(MailcoachOptions::new("welcome")
            .mailer(" ")
            .validate()
            .is_err());
        let mut options = MailcoachOptions::new("welcome");
        for i in 0..=MAX_REPLACEMENTS {
            options = options.replacement(format!("k{i}"), "v");
        }
        assert!(options.validate().is_err());
        let big = MailcoachOptions::new("welcome")
            .replacement("blob", "x".repeat(MAX_REPLACEMENTS_BYTES));
        assert!(big.validate().is_err());
    }
}
