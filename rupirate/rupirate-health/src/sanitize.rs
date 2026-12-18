//! Sanitizing text that leaves a check.
//!
//! Check messages and metadata end up in an HTTP response, a
//! database table, logs, and alert notifications. A check that
//! formats a raw error can carry a DSN, a token, or a path with it,
//! so every message and metadata value passes through here before
//! it is stored or shown: control characters are stripped,
//! credential-shaped fragments are redacted, and the result is
//! truncated. Built-in checks go further and use fixed generic
//! messages; this is the backstop for custom checks.

/// Longest message kept, in characters.
pub const MAX_MESSAGE_CHARS: usize = 500;
/// Longest metadata value kept, in characters.
pub const MAX_META_CHARS: usize = 200;
/// Most metadata entries kept per result.
pub const MAX_META_ENTRIES: usize = 16;

/// Keys whose values are always replaced, matched case-insensitively
/// as a substring of the metadata key.
const SECRET_KEYS: &[&str] = &[
    "password",
    "passwd",
    "secret",
    "token",
    "api_key",
    "apikey",
    "authorization",
    "credential",
    "dsn",
    "private_key",
    "api-key",
    "access_key",
    "session",
];

/// Clean one message for storage and display.
#[must_use]
pub fn sanitize_message(value: &str) -> String {
    truncate(&redact(value), MAX_MESSAGE_CHARS)
}

/// Clean one metadata entry. Returns `None` when the key is not a
/// plain identifier, so a check cannot smuggle arbitrary keys (or
/// markup) into reports. Secret-shaped keys keep the key and lose
/// the value.
#[must_use]
pub fn sanitize_meta(key: &str, value: &str) -> Option<(String, String)> {
    let key = key.trim();
    if key.is_empty()
        || key.len() > 64
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    {
        return None;
    }
    let lowered = key.to_ascii_lowercase();
    if SECRET_KEYS.iter().any(|secret| lowered.contains(secret)) {
        return Some((key.to_owned(), "[redacted]".to_owned()));
    }
    Some((key.to_owned(), truncate(&redact(value), MAX_META_CHARS)))
}

/// Redact credential-shaped fragments from free text:
///
/// - `key=value` and `key: value` for secret-shaped keys,
/// - `scheme://user:password@host` URL userinfo,
/// - `Bearer <token>` authorization values.
///
/// This is a backstop, not a guarantee: a custom check should not
/// format secrets into its message in the first place.
#[must_use]
pub fn redact(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out = redact_url_userinfo(&cleaned);
    out = redact_bearer(&out);
    for key in SECRET_KEYS {
        out = redact_assignment(&out, key);
    }
    out
}

fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    let mut out: String = value.chars().take(max_chars).collect();
    out.push_str("...");
    out
}

fn redact_url_userinfo(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(pos) = rest.find("://") {
        let after = &rest[pos + 3..];
        // Userinfo ends at the first '@' before any '/', '?', '#',
        // or whitespace. Without one, this is a plain URL.
        let authority_end = after
            .find(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace())
            .unwrap_or(after.len());
        let authority = &after[..authority_end];
        match authority.rfind('@') {
            Some(_at) => {
                // Drop the whole authority, host included: a DSN
                // host is internal detail, not just its password.
                out.push_str(&rest[..pos + 3]);
                out.push_str("[redacted]");
                rest = &after[authority_end..];
            }
            _ => {
                out.push_str(&rest[..pos + 3]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn redact_bearer(value: &str) -> String {
    let lowered = value.to_ascii_lowercase();
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    let mut rest_lowered = lowered.as_str();
    while let Some(pos) = rest_lowered.find("bearer ") {
        let token_start = pos + "bearer ".len();
        let token_len = rest[token_start..]
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(rest.len() - token_start);
        out.push_str(&rest[..token_start]);
        out.push_str("[redacted]");
        rest = &rest[token_start + token_len..];
        rest_lowered = &rest_lowered[token_start + token_len..];
    }
    out.push_str(rest);
    out
}

fn redact_assignment(value: &str, key: &str) -> String {
    let lowered = value.to_ascii_lowercase();
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    let mut rest_lowered = lowered.as_str();
    while let Some(pos) = rest_lowered.find(key) {
        let after_key = pos + key.len();
        // Only redact when a separator follows the key, so ordinary
        // words containing the key ("tokenizer") are left alone.
        let tail = &rest[after_key..];
        let separator_len = tail
            .char_indices()
            .take_while(|(_, c)| c.is_whitespace())
            .last()
            .map_or(0, |(i, c)| i + c.len_utf8());
        let after_sep = &tail[separator_len..];
        if !(after_sep.starts_with('=') || after_sep.starts_with(':')) {
            out.push_str(&rest[..after_key]);
            rest = &rest[after_key..];
            rest_lowered = &rest_lowered[after_key..];
            continue;
        }
        let mut value_start = after_key + separator_len + 1;
        // Advance by whole characters: whitespace can be multibyte
        // (a non-breaking space), and slicing mid-character panics.
        while let Some(ch) = rest[value_start..].chars().next() {
            if !ch.is_whitespace() {
                break;
            }
            value_start += ch.len_utf8();
        }
        let quoted = rest[value_start..].starts_with('"') || rest[value_start..].starts_with('\'');
        let value_len = if quoted {
            let quote = rest[value_start..].chars().next().unwrap_or('"');
            rest[value_start + 1..]
                .find(quote)
                .map_or(rest.len() - value_start, |end| end + 2)
        } else {
            rest[value_start..]
                .find(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '&')
                .unwrap_or(rest.len() - value_start)
        };
        out.push_str(&rest[..value_start]);
        out.push_str("[redacted]");
        rest = &rest[value_start + value_len..];
        rest_lowered = &rest_lowered[value_start + value_len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_credentials_in_messages() {
        let message = sanitize_message(
            "connect failed postgres://app:hunter2@db.internal:5432/app password=hunter2 \
             Authorization: Bearer abc.def.ghi token: xyz",
        );
        assert!(!message.contains("hunter2"), "{message}");
        assert!(!message.contains("abc.def.ghi"), "{message}");
        assert!(!message.contains("xyz"), "{message}");
        assert!(message.contains("[redacted]"), "{message}");
    }

    #[test]
    fn strips_control_characters_and_truncates() {
        let message = sanitize_message(&format!("a\u{0}b\u{1b}[31m{}", "x".repeat(600)));
        assert!(!message.contains('\u{0}'));
        assert!(!message.contains('\u{1b}'));
        assert!(message.chars().count() <= MAX_MESSAGE_CHARS + 3);
        assert!(message.ends_with("..."));
    }

    #[test]
    fn ordinary_words_survive() {
        assert_eq!(
            sanitize_message("tokenizer queue is healthy"),
            "tokenizer queue is healthy"
        );
        assert_eq!(
            sanitize_message("see https://example.com/health"),
            "see https://example.com/health"
        );
    }

    #[test]
    fn meta_keys_are_validated_and_secret_values_dropped() {
        assert!(sanitize_meta("<script>", "x").is_none());
        assert!(sanitize_meta("", "x").is_none());
        assert_eq!(
            sanitize_meta("api_token", "hunter2"),
            Some(("api_token".to_owned(), "[redacted]".to_owned()))
        );
        assert_eq!(
            sanitize_meta("pending", "42"),
            Some(("pending".to_owned(), "42".to_owned()))
        );
    }
}

#[cfg(test)]
mod hostile_tests {
    use super::*;

    #[test]
    fn multibyte_whitespace_after_a_secret_key_does_not_panic() {
        let message = sanitize_message("password=\u{a0}hunter2 done");
        assert!(!message.contains("hunter2"), "{message}");
        let message = sanitize_message("api-key: hunter2 session=hunter2");
        assert!(!message.contains("hunter2"), "{message}");
        let message = sanitize_message("see https://operator@db.internal/health");
        assert!(!message.contains("operator@"), "{message}");
    }
}
