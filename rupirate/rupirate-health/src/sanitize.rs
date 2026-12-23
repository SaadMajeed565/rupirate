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
    "cookie",
    "jwt",
    "private-key",
    "auth",
    "pwd",
    "passphrase",
    "pin",
    "ssn",
    "signature",
    "signing_key",
    "encryption_key",
    "otp",
    "privatekey",
    "api.key",
    "pass-word",
    "otp_code",
    "pin_code",
    "verification_code",
    "backup_code",
    "recovery_code",
    "key",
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
    // Bound the work: messages are truncated to 500 chars anyway,
    // so redacting a megabyte first only burns CPU and memory.
    let value: String = value.chars().take(8192).collect();
    let value = value.as_str();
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
    // `Bearer <token>` and `Basic <base64>`, with any whitespace
    // (a tab is as good a separator as a space) between scheme
    // and credential.
    let lowered = value.to_ascii_lowercase();
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    let mut rest_lowered = lowered.as_str();
    loop {
        let found = ["bearer", "basic"]
            .iter()
            .filter_map(|scheme| rest_lowered.find(scheme).map(|pos| (pos, scheme.len())))
            .min_by_key(|(pos, _)| *pos);
        let Some((pos, scheme_len)) = found else {
            break;
        };
        let after_scheme = pos + scheme_len;
        let tail = &rest[after_scheme..];
        // `Bearer <t>`, `Bearer:<t>`, and `Bearer=<t>` all carry
        // the credential; whitespace alone is not the separator.
        let separator_len = tail
            .char_indices()
            .take_while(|(_, c)| c.is_whitespace() || *c == ':' || *c == '=')
            .last()
            .map_or(0, |(i, c)| i + c.len_utf8());
        if separator_len == 0 {
            out.push_str(&rest[..after_scheme]);
            rest = &rest[after_scheme..];
            rest_lowered = &rest_lowered[after_scheme..];
            continue;
        }
        let token_start = after_scheme + separator_len;
        let token_len = rest[token_start..]
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(rest.len() - token_start);
        // "basic health check" is prose, not a credential: only
        // redact after Basic when the token is credential-shaped.
        let credential_shaped = scheme_len == "bearer".len()
            || (token_len >= 8
                && rest[token_start..token_start + token_len].chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_')
                }));
        if token_len == 0 || !credential_shaped {
            out.push_str(&rest[..token_start]);
            rest = &rest[token_start..];
            rest_lowered = &rest_lowered[token_start..];
            continue;
        }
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
        // Short keys (`key`, `pin`, `otp`) must start a token, so
        // `monkey=` or `shipping=` are not credentials. A quote,
        // `?`, `&`, or separator before the key is a token start
        // (`{"password":..}`, `?key=..`).
        let token_start = rest[..pos]
            .chars()
            .last()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        // After the key: an optional closing quote (JSON / PHP-array
        // shapes `{"password":"x"}`, `'password' => 'x'`), optional
        // whitespace, then `=`, `:`, or `=>`.
        let tail = &rest[after_key..];
        let mut cursor = 0;
        if tail[cursor..].starts_with('"') || tail[cursor..].starts_with('\'') {
            cursor += 1;
        }
        while tail[cursor..]
            .chars()
            .next()
            .is_some_and(|c| c.is_whitespace())
        {
            cursor += tail[cursor..].chars().next().map_or(0, |c| c.len_utf8());
        }
        let separator_len = if tail[cursor..].starts_with("=>") {
            2
        } else if tail[cursor..].starts_with('=') || tail[cursor..].starts_with(':') {
            1
        } else {
            0
        };
        if !token_start || separator_len == 0 {
            out.push_str(&rest[..after_key]);
            rest = &rest[after_key..];
            rest_lowered = &rest_lowered[after_key..];
            continue;
        }
        let mut value_start = after_key + cursor + separator_len;
        while let Some(ch) = rest[value_start..].chars().next() {
            if !ch.is_whitespace() {
                break;
            }
            value_start += ch.len_utf8();
        }
        let quoted = rest[value_start..].starts_with('"') || rest[value_start..].starts_with('\'');
        let mut value_len = if quoted {
            let quote = rest[value_start..].chars().next().unwrap_or('"');
            rest[value_start + 1..]
                .find(quote)
                .map_or(rest.len() - value_start, |end| end + 2)
        } else {
            rest[value_start..]
                .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | '}' | ']' | ')'))
                .unwrap_or(rest.len() - value_start)
        };
        if key == "cookie" {
            // An earlier pass may have left `[redacted]` as the
            // first pair's value; the `]` terminator must not
            // stop the later-pair extension below.
            if rest[value_start..].starts_with("[redacted]") {
                value_len = value_len.max("[redacted]".len());
            } else if rest[value_start + value_len..].starts_with(']') {
                value_len += 1;
            }
            // Later pairs are credentials too: `Cookie: a=1; b=2`
            // must not leak `b` past the first `;`.
            loop {
                let after = &rest[value_start + value_len..];
                let trimmed = after.trim_start();
                let Some(pair) = trimmed.strip_prefix(';') else {
                    break;
                };
                let pair = pair.trim_start();
                let Some(eq) = pair.find('=') else { break };
                if eq == 0
                    || !pair[..eq]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                {
                    break;
                }
                let pair_value_len = pair[eq + 1..]
                    .find(|c: char| c.is_whitespace() || c == ';' || c == ',')
                    .unwrap_or(pair.len() - eq - 1);
                value_len = rest.len() - value_start - (pair.len() - eq - 1 - pair_value_len);
            }
        }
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
    fn quoted_arrow_bearer_and_cookie_shapes_redact() {
        for message in [
            "{\"password\":\"hunter2\"}",
            "'password': 'hunter2'",
            "password => hunter2",
            "Bearer:hunter2",
            "Bearer=hunter2",
            "Cookie: session=abc; other=hunter2",
            "see https://x.test/cb?key=hunter2&ok=1",
            "see https://x.test/cb?signature=hunter2",
            "pwd=hunter2 passphrase=hunter2 pin=hunter2 ssn=hunter2",
            "signing_key=hunter2 encryption_key=hunter2 otp=hunter2",
            "privatekey=hunter2 api.key=hunter2 pass-word=hunter2",
        ] {
            let cleaned = sanitize_message(message);
            assert!(!cleaned.contains("hunter2"), "{message} -> {cleaned}");
        }
        assert_eq!(sanitize_message("monkey=banana"), "monkey=banana");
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
