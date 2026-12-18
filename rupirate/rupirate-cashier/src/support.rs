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

/// A quantity must not be negative. Both providers reject a negative
/// quantity, so the crate fails first with its own message; `0` is
/// allowed and removes the item, per Stripe's semantics. (On Paddle
/// an update's item list is the full list to keep, so `0` there is
/// rejected by Paddle; remove the item instead.)
pub(crate) fn validate_quantity(quantity: i64) -> laravel::Result<()> {
    if quantity < 0 {
        return Err(laravel::Error::msg(format!(
            "quantity must not be negative, got {quantity}"
        )));
    }
    Ok(())
}

/// A list limit of 0 asks for nothing; both providers reject it,
/// so the crate fails first with its own message.
pub(crate) fn validate_limit(limit: u64) -> laravel::Result<()> {
    if limit == 0 {
        return Err(laravel::Error::msg("limit must be at least 1"));
    }
    Ok(())
}

/// A checkout URL must be absolute, or the provider rejects it.
pub(crate) fn validate_url(url: &str, field: &str) -> laravel::Result<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(laravel::Error::msg(format!(
            "{field} must be an absolute http(s) URL, got {url:?}"
        )));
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
    let (date, time) = value.split_once('T')?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: i64 = date_parts.next()?.parse().ok()?;
    let day: i64 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    // Split the offset off the time: `Z`, `+hh:mm`, or `-hh:mm`.
    let (time, offset_secs) = if let Some(time) = time.strip_suffix('Z') {
        (time, 0i64)
    } else if let Some(index) = time.rfind(['+', '-']) {
        let (time, offset) = time.split_at(index);
        let sign = if offset.starts_with('-') { -1 } else { 1 };
        let mut parts = offset[1..].split(':');
        let hours: i64 = parts.next()?.parse().ok()?;
        let minutes: i64 = parts.next().unwrap_or("0").parse().ok()?;
        (time, sign * (hours * 3600 + minutes * 60))
    } else {
        (time, 0)
    };

    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: f64 = time_parts.next()?.parse().ok()?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0.0..60.0).contains(&second) {
        return None;
    }

    // Days from civil date (Howard Hinnant's algorithm), so no date
    // dependency is needed for one conversion.
    let year_adj = if month <= 2 { year - 1 } else { year };
    let era = if year_adj >= 0 {
        year_adj
    } else {
        year_adj - 399
    } / 400;
    let year_of_era = year_adj - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;

    Some(days * 86_400 + hour * 3600 + minute * 60 + second as i64 - offset_secs)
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
