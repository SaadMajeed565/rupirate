//! Making recorded values safe to store and show.
//!
//! Pulse records keys derived from live traffic: request paths,
//! SQL text, job names, exception names. Those can carry IDs,
//! emails, tokens, and literals. Everything recorded passes
//! through here first: paths are normalized so identifiers
//! collapse to `{id}`, SQL is fingerprinted so literals vanish,
//! and free text is redacted and truncated. Query bindings are
//! never read at all; the framework hides their values unless a
//! query opts into `bind_visible`, and pulse drops them either
//! way.

/// Longest recorded key, in characters. Matches the storage
/// column so keys never truncate differently in two places.
pub const MAX_KEY_CHARS: usize = 191;

/// Normalize a request path for recording: identifier-shaped
/// segments become `{id}` so `/users/42` and `/users/43` aggregate
/// together and no ID, email, or token in a path is stored. The
/// query string is never part of the input here and never
/// recorded.
#[must_use]
pub fn normalize_path(path: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for segment in path.split('/') {
        if segment.is_empty() {
            continue;
        }
        let segment: String = segment.chars().filter(|c| !c.is_control()).collect();
        if segment.is_empty() {
            continue;
        }
        if is_identifier_segment(&segment) {
            parts.push("{id}".to_owned());
        } else {
            parts.push(truncate(&segment, 64));
        }
    }
    let out = if parts.is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", parts.join("/"))
    };
    truncate(&out, MAX_KEY_CHARS)
}

fn is_identifier_segment(segment: &str) -> bool {
    if segment.contains('@') || segment.contains('%') {
        return true;
    }
    if segment.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    // UUID shape.
    if segment.len() == 36 && segment.matches('-').count() == 4 {
        return true;
    }
    // Long hex or token-shaped segments.
    if segment.len() >= 16 && segment.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return true;
    }
    if segment.len() >= 16
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && segment.chars().any(|c| c.is_ascii_digit())
        && segment.chars().any(|c| c.is_ascii_alphabetic())
    {
        return true;
    }
    false
}

/// Fingerprint SQL for aggregation: string literals, numbers, and
/// comments are removed, `IN (?, ?, ?)` collapses to `IN (?)`,
/// and whitespace normalizes. Two executions of one query shape
/// share a fingerprint, and no literal value is stored.
#[must_use]
pub fn fingerprint_sql(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            // String literal, with '' and backslash as escapes.
            // Treating backslash as an escape in every dialect can
            // over-consume, which fails safe: less fingerprint
            // precision, never a leaked literal.
            '\'' | '"' => {
                let quote = c;
                i += 1;
                while i < chars.len() {
                    if chars[i] == '\\' {
                        i += 2;
                        continue;
                    }
                    if chars[i] == quote {
                        if chars.get(i + 1) == Some(&quote) {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                out.push('?');
            }
            // Dollar-quoted string, as Postgres writes them.
            '$' if dollar_quote_tag(&chars, i).is_some() => {
                let tag = dollar_quote_tag(&chars, i).unwrap_or_default();
                let tag_len = tag.chars().count();
                i += tag_len;
                while i < chars.len() {
                    if chars[i] == '$' && chars[i..].iter().collect::<String>().starts_with(&tag) {
                        i += tag_len;
                        break;
                    }
                    i += 1;
                }
                out.push('?');
            }
            // Line and block comments.
            '-' if chars.get(i + 1) == Some(&'-') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
            }
            // Numbers, including decimals, when they start a token.
            c if c.is_ascii_digit()
                && out
                    .chars()
                    .last()
                    .is_none_or(|last| !(last.is_ascii_alphanumeric() || last == '_')) =>
            {
                if chars[i] == '0' && matches!(chars.get(i + 1), Some('x' | 'X')) {
                    i += 2;
                    while i < chars.len() && chars[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                } else {
                    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                        i += 1;
                    }
                    if matches!(chars.get(i), Some('e' | 'E')) {
                        i += 1;
                        if matches!(chars.get(i), Some('+' | '-')) {
                            i += 1;
                        }
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
                out.push('?');
            }
            c if c.is_whitespace() => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    let collapsed = collapse_in_lists(out.trim());
    truncate(&collapsed, MAX_KEY_CHARS)
}

/// The `$tag$` opening a dollar-quoted string at `start`, if any.
fn dollar_quote_tag(chars: &[char], start: usize) -> Option<String> {
    let mut end = start + 1;
    while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    if end < chars.len() && chars[end] == '$' && end - start <= 34 {
        Some(chars[start..=end].iter().collect())
    } else {
        None
    }
}

fn collapse_in_lists(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut rest = sql;
    while let Some(pos) = rest.find("(?") {
        // Find the closing paren; collapse when the inside is only
        // placeholders, commas, and spaces.
        let after = &rest[pos..];
        match after.find(')') {
            Some(end) => {
                let inside = &after[1..end];
                if inside.chars().all(|c| c == '?' || c == ',' || c == ' ') && inside.contains(',')
                {
                    out.push_str(&rest[..pos]);
                    out.push_str("(?)");
                    rest = &after[end + 1..];
                    continue;
                }
                out.push_str(&rest[..pos + 2]);
                rest = &rest[pos + 2..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// Clean free text (an exception name or, when explicitly
/// enabled, its message) for recording: control characters
/// stripped, credential-shaped fragments redacted, truncated.
#[must_use]
pub fn sanitize_text(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut out = redact_url_userinfo(&cleaned);
    out = redact_bearer(&out);
    for key in [
        "password",
        "secret",
        "token",
        "api_key",
        "api-key",
        "access_key",
        "session",
        "authorization",
        "credential",
    ] {
        out = redact_assignment(&out, key);
    }
    truncate(out.trim(), MAX_KEY_CHARS)
}

fn redact_url_userinfo(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(pos) = rest.find("://") {
        let after = &rest[pos + 3..];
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
            None => {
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
        // Recording must never panic in the work it observes.
        while let Some(ch) = rest[value_start..].chars().next() {
            if !ch.is_whitespace() {
                break;
            }
            value_start += ch.len_utf8();
        }
        let value_len = rest[value_start..]
            .find(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '&')
            .unwrap_or(rest.len() - value_start);
        out.push_str(&rest[..value_start]);
        out.push_str("[redacted]");
        rest = &rest[value_start + value_len..];
        rest_lowered = &rest_lowered[value_start + value_len..];
    }
    out.push_str(rest);
    out
}

/// Truncate to at most `max_chars` characters.
#[must_use]
pub fn truncate(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_collapse_identifiers() {
        assert_eq!(normalize_path("/users/42/posts"), "/users/{id}/posts");
        assert_eq!(normalize_path("/users/ada@example.com"), "/users/{id}");
        assert_eq!(
            normalize_path("/orders/550e8400-e29b-41d4-a716-446655440000"),
            "/orders/{id}"
        );
        assert_eq!(normalize_path("/dashboard"), "/dashboard");
        assert_eq!(normalize_path("/"), "/");
    }

    #[test]
    fn sql_fingerprints_drop_literals() {
        let sql = "SELECT * FROM users WHERE email = 'ada@example.com' AND age > 30 \
                   AND id IN (1, 2, 3) -- lookup\n";
        let print = fingerprint_sql(sql);
        assert!(!print.contains("ada@example.com"), "{print}");
        assert!(!print.contains("30"), "{print}");
        assert!(print.contains("IN (?)"), "{print}");
        assert_eq!(
            fingerprint_sql("SELECT * FROM t WHERE name = 'it''s secret'"),
            "SELECT * FROM t WHERE name = ?"
        );
    }

    #[test]
    fn text_redacts_credentials() {
        let text = sanitize_text("login failed password=hunter2 token: abc");
        assert!(!text.contains("hunter2"), "{text}");
        assert!(!text.contains("abc"), "{text}");
    }
}

#[cfg(test)]
mod hostile_tests {
    use super::*;

    #[test]
    fn multibyte_whitespace_after_a_secret_key_does_not_panic() {
        let text = sanitize_text("password=\u{a0}hunter2 Bearer abc.def");
        assert!(!text.contains("hunter2"), "{text}");
        assert!(!text.contains("abc.def"), "{text}");
    }

    #[test]
    fn sql_fingerprints_drop_every_literal_shape() {
        for sql in [
            "SELECT * FROM users WHERE name = \"ada lovelace\"",
            "SELECT * FROM users WHERE note = $$ada@example.com$$",
            "SELECT * FROM users WHERE note = $tag$ada@example.com$tag$",
            "SELECT * FROM users WHERE name = 'it\\'s ada@example.com'",
            "SELECT * FROM t WHERE x = 0xDEADBEEF AND y = 1.5e10",
        ] {
            let print = fingerprint_sql(sql);
            assert!(!print.contains("ada"), "{sql} -> {print}");
            assert!(!print.contains("DEADBEEF"), "{sql} -> {print}");
            assert!(!print.contains("1.5"), "{sql} -> {print}");
        }
    }

    #[test]
    fn token_shaped_segments_collapse() {
        assert_eq!(normalize_path("/reset/a1b2c3d4e5f6g7h8"), "/reset/{id}");
        assert_eq!(
            normalize_path("/reports/monthly-summary"),
            "/reports/monthly-summary"
        );
    }
}
