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
    let path: String = path.chars().take(4096).collect();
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
    // A long segment is an identifier or token whatever its shape
    // (a slug that long aggregates nothing and may carry a name).
    if segment.chars().count() > 20 {
        return true;
    }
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
    let sql: String = sql.chars().take(65_536).collect();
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
                // Compare the tag in place: collecting the rest of
                // the input at every `$` made this scan quadratic.
                let tag_chars: Vec<char> = tag.chars().collect();
                while i < chars.len() {
                    if chars[i] == '$' && chars[i..].starts_with(tag_chars.as_slice()) {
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
    let value: String = value.chars().take(8192).collect();
    let value = value.as_str();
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
        "cookie",
        "passwd",
        "dsn",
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
    // `Bearer <token>` and `Basic <base64>`, with any whitespace
    // between scheme and credential.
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
            let cleaned = sanitize_text(message);
            assert!(!cleaned.contains("hunter2"), "{message} -> {cleaned}");
        }
        assert_eq!(sanitize_text("monkey=banana"), "monkey=banana");
        assert_eq!(
            normalize_path("/users/some-very-long-identifier-value"),
            "/users/{id}"
        );
        assert_eq!(
            normalize_path("/reports/monthly-summary"),
            "/reports/monthly-summary"
        );
        // Many `$` inside a dollar-quoted literal stay linear and
        // the literal still vanishes.
        let sql = format!("SELECT $$ {} $$", "$x".repeat(20_000));
        assert_eq!(fingerprint_sql(&sql), "SELECT ?");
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
