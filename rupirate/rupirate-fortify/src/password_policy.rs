//! The rules a new password must satisfy.

use laravel::hash::MAX_PASSWORD_BYTES;

use crate::config::FortifyConfig;
use crate::error::FortifyError;

/// The rules a new password must satisfy, from configuration.
///
/// Registration, password reset, and password update all check the
/// same policy, so no flow is a weaker way in than another. The
/// framework's bcrypt ceiling (72 bytes) is always the maximum:
/// longer passwords are refused, never silently truncated. A
/// password that contains the account's email local part or name is
/// refused, because those are the first guesses an attacker makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordPolicy {
    min_length: usize,
    require_mixed_case: bool,
    require_numbers: bool,
    require_symbols: bool,
}

impl PasswordPolicy {
    /// Build the policy from configuration.
    #[must_use]
    pub fn from_config(config: &FortifyConfig) -> Self {
        Self {
            // Clamped at the use site: a directly constructed
            // config that never passed `validate()` must not
            // weaken the policy below the safe floor.
            min_length: config.password_min_length.clamp(8, 72),
            require_mixed_case: config.password_require_mixed_case,
            require_numbers: config.password_require_numbers,
            require_symbols: config.password_require_symbols,
        }
    }

    /// A policy with only a minimum length.
    #[must_use]
    pub fn min_length(min_length: usize) -> Self {
        Self {
            min_length,
            require_mixed_case: false,
            require_numbers: false,
            require_symbols: false,
        }
    }

    /// Require both upper- and lower-case letters.
    #[must_use]
    pub fn require_mixed_case(mut self, require: bool) -> Self {
        self.require_mixed_case = require;
        self
    }

    /// Require a digit.
    #[must_use]
    pub fn require_numbers(mut self, require: bool) -> Self {
        self.require_numbers = require;
        self
    }

    /// Require a symbol.
    #[must_use]
    pub fn require_symbols(mut self, require: bool) -> Self {
        self.require_symbols = require;
        self
    }

    /// The minimum length, in characters.
    #[must_use]
    pub fn min_length_value(&self) -> usize {
        self.min_length
    }

    /// Check `password`, optionally against the account's `email`
    /// and `name` so it cannot simply repeat them.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidInput`] naming the first broken rule.
    /// The message never echoes the password.
    pub fn validate(
        &self,
        password: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> Result<(), FortifyError> {
        let invalid = |message: String| Err(FortifyError::InvalidInput(message));
        if password.len() > MAX_PASSWORD_BYTES {
            return invalid(format!(
                "the password must be at most {MAX_PASSWORD_BYTES} bytes"
            ));
        }
        if password.chars().count() < self.min_length {
            return invalid(format!(
                "the password must be at least {} characters",
                self.min_length
            ));
        }
        if password.chars().any(char::is_control) {
            return invalid("the password must not contain control characters".to_owned());
        }
        if self.require_mixed_case
            && !(password.chars().any(char::is_lowercase)
                && password.chars().any(char::is_uppercase))
        {
            return invalid("the password must contain upper- and lower-case letters".to_owned());
        }
        if self.require_numbers && !password.chars().any(|c| c.is_ascii_digit()) {
            return invalid("the password must contain a number".to_owned());
        }
        if self.require_symbols
            && !password
                .chars()
                .any(|c| !c.is_alphanumeric() && !c.is_whitespace())
        {
            return invalid("the password must contain a symbol".to_owned());
        }
        let lowered = password.to_lowercase();
        // The whole local part and each of its dot/underscore
        // pieces, and each word of the name: "lovelace1843" must
        // not pass just because the full name is "Ada Lovelace".
        if let Some(local) = email
            .and_then(|email| email.split('@').next())
            .map(str::trim)
        {
            for piece in std::iter::once(local)
                .chain(local.split(['.', '_', '-']))
                .filter(|piece| piece.chars().count() >= 3)
            {
                if lowered.contains(&piece.to_lowercase()) {
                    return invalid("the password must not contain your email name".to_owned());
                }
            }
        }
        if let Some(name) = name.map(str::trim) {
            for piece in std::iter::once(name)
                .chain(name.split_whitespace())
                .filter(|piece| piece.chars().count() >= 3)
            {
                if lowered.contains(&piece.to_lowercase()) {
                    return invalid("the password must not contain your name".to_owned());
                }
            }
        }
        Ok(())
    }

    /// Check that `password` and its confirmation agree, then apply
    /// [`validate`](Self::validate). A mismatch is reported before
    /// any hashing or token is consumed.
    ///
    /// # Errors
    ///
    /// [`FortifyError::InvalidInput`] on a mismatch or a broken rule.
    pub fn validate_confirmed(
        &self,
        password: &str,
        confirmation: &str,
        email: Option<&str>,
        name: Option<&str>,
    ) -> Result<(), FortifyError> {
        if password != confirmation {
            return Err(FortifyError::InvalidInput(
                "the password confirmation does not match".to_owned(),
            ));
        }
        self.validate(password, email, name)
    }
}

/// Normalize an email address for storage and lookup: trimmed and
/// lower-cased, so `Ada@Example.com` and `ada@example.com` are one
/// account everywhere a fortify flow touches them.
///
/// # Errors
///
/// [`FortifyError::InvalidInput`] when the address is empty, too
/// long, contains whitespace or control characters, or does not have
/// exactly one `@` with text on both sides and a dot in the domain.
/// This is a shape check, not deliverability; verification proves
/// the mailbox.
/// Whether `c` is a bidi/format character that can make stored
/// text render as something other than what it is (Trojan-source
/// style spoofing in names and addresses).
fn is_spoofing_char(c: char) -> bool {
    matches!(c,
        '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}'
        | '\u{feff}')
}

pub fn normalize_email(email: &str) -> Result<String, FortifyError> {
    let invalid = || FortifyError::InvalidInput("the email address is invalid".to_owned());
    // Control characters are refused before trimming, so a header
    // injection attempt is rejected rather than cleaned into a
    // valid-looking address.
    if email.chars().any(|c| c.is_control() || is_spoofing_char(c)) {
        return Err(invalid());
    }
    let email = email.trim().to_lowercase();
    if email.is_empty() || email.len() > 254 {
        return Err(invalid());
    }
    if email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(invalid());
    };
    // The local part is dot-atom text: letters (including
    // internationalized), digits, and the usual separators. HTML
    // and quoting metacharacters (`<`, `>`, `"`, `'`, brackets,
    // backslash) never normalize into a stored identity that a
    // page might render unescaped.
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    '.' | '!'
                        | '#'
                        | '$'
                        | '%'
                        | '&'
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
                )
        });
    let labels: Vec<&str> = domain.split('.').collect();
    let domain_ok = labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|tld| !tld.bytes().all(|b| b.is_ascii_digit()));
    if !local_ok || !domain_ok {
        return Err(invalid());
    }
    Ok(email)
}

/// Normalize a display name: trimmed, internal whitespace collapsed,
/// length and control characters checked.
///
/// # Errors
///
/// [`FortifyError::InvalidInput`] when the name is empty, longer
/// than 255 characters, or contains control characters.
pub fn normalize_name(name: &str) -> Result<String, FortifyError> {
    if name.chars().any(|c| c.is_control() || is_spoofing_char(c)) {
        return Err(FortifyError::InvalidInput("the name is invalid".to_owned()));
    }
    let normalized = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() || normalized.chars().count() > 255 {
        return Err(FortifyError::InvalidInput("the name is invalid".to_owned()));
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_enforces_length_ceiling_and_identity() {
        let policy = PasswordPolicy::min_length(12);
        assert!(policy.validate("short", None, None).is_err());
        assert!(policy.validate(&"a".repeat(73), None, None).is_err());
        assert!(policy
            .validate("ada-lovelace-1843", Some("ada@example.com"), None)
            .is_err());
        assert!(policy
            .validate(
                "correct horse battery",
                Some("ada@example.com"),
                Some("Ada")
            )
            .is_ok());
    }

    #[test]
    fn email_normalization_is_strict() {
        assert_eq!(
            normalize_email("  Ada@Example.COM ").unwrap(),
            "ada@example.com"
        );
        for bad in [
            "",
            "ada",
            "ada@",
            "@example.com",
            "a@b@c.com",
            "a b@example.com",
            "a@example",
            ".a@example.com",
        ] {
            assert!(normalize_email(bad).is_err(), "{bad}");
        }
    }
}
