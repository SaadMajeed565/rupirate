//! Small helpers shared by the Stripe and Paddle drivers: URL
//! encoding, input validation, and time/metadata conversion. Nothing
//! here talks to a provider.

#[cfg(any(feature = "paddle", test))]
use std::collections::HashMap;

#[cfg(any(feature = "paddle", test))]
use serde_json::Value as Json;

/// Percent-encode an id for use in a URL path or query string.
/// Unreserved characters pass through; anything else (including `/`,
/// `?`, `&`, `#`) is encoded, so an id can never break out of its
/// path segment or inject a query parameter.
pub(crate) fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// A provider id (`cus_...`, `sub_...`, `price_...`) in the only
/// shape that may reach a URL path or form field: non-empty,
/// bounded, no whitespace or controls, and never a dot segment.
/// An empty id would turn `POST /customers/{id}` into
/// `POST /customers/` — creating a customer where an update was
/// asked for — and `..` would walk the path.
pub(crate) fn validate_id(id: &str, field: &str) -> laravel::Result<()> {
    if id.is_empty()
        || id.len() > 255
        || id == "."
        || id == ".."
        || id.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(laravel::Error::msg(format!(
            "{field} must be a non-empty provider id"
        )));
    }
    Ok(())
}

/// A quantity must not be negative or absurd. `0` is allowed and
/// removes the item, per Stripe's semantics. (On Paddle an
/// update's item list is the full list to keep, so `0` there is
/// rejected by Paddle; remove the item instead.)
pub(crate) fn validate_quantity(quantity: i64) -> laravel::Result<()> {
    if quantity < 0 {
        return Err(laravel::Error::msg(format!(
            "quantity must not be negative, got {quantity}"
        )));
    }
    if quantity > 1_000_000 {
        return Err(laravel::Error::msg(format!(
            "quantity must be at most 1000000, got {quantity}"
        )));
    }
    Ok(())
}

/// A quantity for something being created or bought: at least
/// one. A zero-quantity checkout or subscription is never what
/// the caller meant, and providers reject it obscurely.
pub(crate) fn validate_positive_quantity(quantity: i64) -> laravel::Result<()> {
    validate_quantity(quantity)?;
    if quantity == 0 {
        return Err(laravel::Error::msg("quantity must be at least 1"));
    }
    Ok(())
}

/// A list limit both providers accept: 1 to 100.
pub(crate) fn validate_limit(limit: u64) -> laravel::Result<()> {
    if !(1..=100).contains(&limit) {
        return Err(laravel::Error::msg("limit must be between 1 and 100"));
    }
    Ok(())
}

/// A checkout/portal URL must be an absolute http(s) URL with a
/// real host and no credentials, whitespace, controls, or
/// backslashes. A prefix check alone let
/// `https://exa mple.com` and credential-bearing URLs through
/// to the provider's redirect.
pub(crate) fn validate_url(url: &str, field: &str) -> laravel::Result<()> {
    let invalid = || {
        laravel::Error::msg(format!(
            "{field} must be an absolute http(s) URL with a valid host"
        ))
    };
    if url.len() > 2048
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '"')
    {
        return Err(invalid());
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(invalid)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid());
    }
    let host = authority
        .rsplit_once(':')
        .map(|(host, port)| {
            if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
                host
            } else {
                authority
            }
        })
        .unwrap_or(authority)
        .trim_matches(['[', ']']);
    let host_ok = host.parse::<std::net::IpAddr>().is_ok()
        || (host.contains('.')
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
        || host == "localhost";
    if !host_ok {
        return Err(invalid());
    }
    Ok(())
}

/// Paddle's `custom_data` as the crate's `metadata` map. String
/// values pass through; any other JSON value is stored as its JSON
/// text, so nothing is silently dropped. `null` or a missing field
/// is an empty map.
#[cfg(any(feature = "paddle", test))]
pub(crate) fn metadata_from_custom_data(value: Option<&Json>) -> HashMap<String, String> {
    let Some(Json::Object(map)) = value else {
        return HashMap::new();
    };
    map.iter()
        .map(|(key, value)| {
            let text = match value {
                Json::String(text) => text.clone(),
                other => other.to_string(),
            };
            (key.clone(), text)
        })
        .collect()
}

/// An RFC 3339 timestamp (`2024-10-12T07:20:50.52Z`, offsets
/// included) as Unix seconds. Paddle reports times this way; the
/// unified models use Unix seconds like Stripe. Anything
/// unparseable is `None`, never a panic.
#[cfg(any(feature = "paddle", test))]
pub(crate) fn rfc3339_to_unix(value: &str) -> Option<i64> {
    // Every field is bounded and every step checked: a provider
    // payload is attacker-shaped input, and a huge year must be
    // `None`, never an overflow panic or a wrapped timestamp.
    if value.len() > 64 {
        return None;
    }
    let (date, time) = value.split_once('T')?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if leap => 29,
        _ => 28,
    };
    if !(1..=days_in_month).contains(&day) {
        return None;
    }

    let (time, offset_secs) = if let Some(time) = time.strip_suffix('Z') {
        (time, 0i64)
    } else if let Some(index) = time.rfind(['+', '-']) {
        let (time, offset) = time.split_at(index);
        let sign: i64 = if offset.starts_with('-') { -1 } else { 1 };
        let mut parts = offset[1..].split(':');
        let hours: i64 = parts.next()?.parse().ok()?;
        let minutes: i64 = parts.next().unwrap_or("0").parse().ok()?;
        if parts.next().is_some() || !(0..=14).contains(&hours) || !(0..60).contains(&minutes) {
            return None;
        }
        (time, sign * (hours * 3600 + minutes * 60))
    } else {
        (time, 0)
    };

    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: f64 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some()
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0.0..60.0).contains(&second)
    {
        return None;
    }

    // Days from civil date (Howard Hinnant's algorithm).
    let year_adj = if month <= 2 { year - 1 } else { year };
    let era = year_adj.div_euclid(400);
    let year_of_era = year_adj - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era
        .checked_mul(146_097)?
        .checked_add(day_of_era - 719_468)?;
    days.checked_mul(86_400)?
        .checked_add(hour * 3600 + minute * 60 + second as i64 - offset_secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn percent_encode_keeps_ids_and_escapes_breakouts() {
        assert_eq!(percent_encode("cus_123"), "cus_123");
        assert_eq!(
            percent_encode("sub_1/2?x=1&y=2#z"),
            "sub_1%2F2%3Fx%3D1%26y%3D2%23z"
        );
        assert_eq!(percent_encode("a b"), "a%20b");
    }

    #[test]
    fn negative_quantity_and_relative_urls_are_rejected() {
        assert!(validate_quantity(-1).is_err());
        assert!(validate_quantity(0).is_ok());
        assert!(validate_url("https://example.com/success", "success_url").is_ok());
        assert!(validate_url("/relative/path", "success_url").is_err());
        assert!(validate_url("", "success_url").is_err());
        assert!(validate_limit(0).is_err());
        assert!(validate_limit(1).is_ok());
        assert!(validate_limit(101).is_err());
        assert!(validate_url("https://exa mple.com/ok", "success_url").is_err());
        assert!(validate_url("https://user:pass@example.com/ok", "success_url").is_err());
        assert!(validate_id("", "customer_id").is_err());
        assert!(validate_id("..", "customer_id").is_err());
        assert!(validate_id("cus_123", "customer_id").is_ok());
    }

    #[test]
    fn rfc3339_timestamps_convert_to_unix_seconds() {
        assert_eq!(rfc3339_to_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            rfc3339_to_unix("2024-10-12T07:20:50.52Z"),
            Some(1_728_717_650)
        );
        // The same instant with an offset.
        assert_eq!(
            rfc3339_to_unix("2024-10-12T09:20:50+02:00"),
            Some(1_728_717_650)
        );
        assert_eq!(rfc3339_to_unix("not a date"), None);
        assert_eq!(rfc3339_to_unix("2024-13-01T00:00:00Z"), None);
        assert_eq!(rfc3339_to_unix(""), None);
    }

    #[test]
    fn custom_data_becomes_metadata_without_dropping_values() {
        let metadata = metadata_from_custom_data(Some(&json!({
            "user_id": "42", "seats": 3, "beta": true,
        })));
        assert_eq!(metadata.get("user_id").map(String::as_str), Some("42"));
        assert_eq!(metadata.get("seats").map(String::as_str), Some("3"));
        assert_eq!(metadata.get("beta").map(String::as_str), Some("true"));
        assert!(metadata_from_custom_data(Some(&Json::Null)).is_empty());
        assert!(metadata_from_custom_data(None).is_empty());
    }
}

/// HTTP client for provider API calls: redirects are never
/// followed (a 307/308 from a compromised or misconfigured
/// endpoint must not re-send credential-bearing bodies to a
/// new host) and transport retries never re-send a mutation
/// (Paddle calls carry no idempotency key).
pub(crate) fn provider_client() -> laravel::http::client::Client {
    use laravel::http::client;
    client::Client::new().configure_transport(|transport| {
        transport
            .redirect(client::reqwest::redirect::Policy::none())
            .retry(client::reqwest::retry::never())
    })
}

/// Largest provider response body accepted, enforced while
/// streaming so a hostile or broken endpoint cannot buffer an
/// unbounded body into memory.
pub(crate) const MAX_PROVIDER_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Send a provider request and read the body with the cap
/// enforced as bytes arrive. Returns status and body; the
/// caller maps non-success statuses to provider errors.
pub(crate) async fn send_capped(
    request: laravel::http::client::PendingRequest,
) -> laravel::Result<(u16, Vec<u8>)> {
    use laravel::stream::StreamExt as _;
    let response = request.redact_url().stream().await?;
    let status = response.status().as_u16();
    let mut body: Vec<u8> = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        if body.len() + chunk.len() > MAX_PROVIDER_RESPONSE_BYTES {
            return Err(laravel::Error::msg(
                "provider response exceeded the size limit",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((status, body))
}
