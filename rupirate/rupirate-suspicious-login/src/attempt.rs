//! One recorded login attempt: the row in
//! `suspicious_login_attempts`, successful or failed.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One reason a login scored points: which check flagged it, how many
/// points it added, and why, in plain words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    /// Check name, e.g. `new_device`.
    pub name: String,
    /// Points this check added.
    pub score: u32,
    /// Human-readable explanation, e.g. `new device: Firefox on Windows`.
    pub detail: String,
}

impl Reason {
    pub fn new(name: impl Into<String>, score: u32, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            score,
            detail: detail.into(),
        }
    }
}

/// Strip control characters (including newlines and terminal escapes)
/// and bound a caller/attacker-influenced string before it lands in a
/// mail body, a console table, or a stored reason, where a newline
/// could forge extra lines.
pub fn sanitize_text(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .map(|c| {
            // Controls, plus bidi/format overrides that can visually
            // reorder a mail or console line.
            if c.is_control()
                || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
            {
                ' '
            } else {
                c
            }
        })
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Whether an address is a plausible single mailbox, safe to hand to
/// the mailer: one `@`, no whitespace or controls (header injection),
/// non-empty local and domain parts, and a dot in the domain.
pub fn is_valid_email(value: &str) -> bool {
    let value = value.trim();
    if value.len() > 254 || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && !local.contains("..")
        && !domain.contains('@')
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && !local.starts_with('.')
        && !local.ends_with('.')
}

/// One recorded login attempt.
///
/// `observed_at` is Unix seconds. `risk_score` and `reasons` are set
/// only for assessed successful logins; failed logins are recorded
/// without a score, and the `none` policy leaves them unset too.
#[derive(Clone, Debug, Serialize, Deserialize, laravel::db::FromRow)]
pub struct LoginAttempt {
    pub id: i64,
    /// The account id, when the login belonged to a known account.
    /// Failed logins for an unknown identifier have no user id.
    pub user_id: Option<String>,
    /// The login identifier as typed (usually an email), bounded to
    /// 255 characters. Used to correlate failures across accounts.
    pub identifier: String,
    /// The address warnings go to, when the caller supplied one.
    pub email: Option<String>,
    /// Source IP of the login.
    pub ip: String,
    /// Full user-agent string, truncated to 1024 characters.
    pub user_agent: String,
    /// Device description, e.g. `Chrome on macOS`.
    pub device: String,
    /// /24 network (IPv4) or /64 prefix (IPv6).
    pub network: String,
    /// ISO country code from the locator, when one was available.
    pub country_code: Option<String>,
    /// City from the locator, when one was available.
    pub city: Option<String>,
    /// Latitude from the locator, when one was available.
    pub latitude: Option<f64>,
    /// Longitude from the locator, when one was available.
    pub longitude: Option<f64>,
    /// Whether the credentials were accepted.
    pub success: bool,
    /// Whether a block action marked this attempt blocked.
    pub blocked: bool,
    /// Whether the request carried a recognized device cookie for
    /// this user.
    pub device_cookie: bool,
    /// Risk score (0-100), when the login was assessed.
    pub risk_score: Option<i64>,
    /// The reasons the score is what it is, when assessed.
    #[db(json)]
    pub reasons: Option<Vec<Reason>>,
    /// Caller-supplied JSON properties (guard label, etc.).
    #[db(json)]
    pub properties: Option<Value>,
    /// When the login happened, as Unix seconds.
    pub observed_at: i64,
}

impl LoginAttempt {
    /// When the login happened.
    pub fn observed_time(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.observed_at.max(0) as u64)
    }

    /// The location as a short string, e.g. `Brussels, BE`, or
    /// `Unknown` when no locator supplied one.
    pub fn place(&self) -> String {
        match (&self.city, &self.country_code) {
            (Some(city), Some(country)) => format!("{city}, {country}"),
            (None, Some(country)) => country.clone(),
            (Some(city), None) => city.clone(),
            (None, None) => "Unknown".to_string(),
        }
    }
}

/// A login attempt to record. The store assigns the id.
#[derive(Clone, Debug)]
pub struct NewAttempt {
    pub user_id: Option<String>,
    pub identifier: String,
    pub email: Option<String>,
    pub ip: String,
    pub user_agent: String,
    pub device: String,
    pub network: String,
    pub country_code: Option<String>,
    pub city: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub success: bool,
    pub blocked: bool,
    pub device_cookie: bool,
    pub risk_score: Option<i64>,
    pub reasons: Option<Vec<Reason>>,
    pub properties: Option<Value>,
    pub observed_at: SystemTime,
}

/// Unix seconds for a `SystemTime` (clamped at zero for pre-epoch times).
pub fn unix_seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `SystemTime` for Unix seconds.
pub fn from_unix_seconds(seconds: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64)
}

#[cfg(test)]
pub(crate) fn minimal_attempt() -> LoginAttempt {
    minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10")
}

#[cfg(test)]
pub(crate) fn minimal_attempt_with(user_id: &str, device: &str, ip: &str) -> LoginAttempt {
    LoginAttempt {
        id: 1,
        user_id: Some(user_id.to_string()),
        identifier: "user@example.com".to_string(),
        email: None,
        ip: ip.to_string(),
        user_agent: "Test".to_string(),
        device: device.to_string(),
        network: "203.0.113.0/24".to_string(),
        country_code: None,
        city: None,
        latitude: None,
        longitude: None,
        success: true,
        blocked: false,
        device_cookie: false,
        risk_score: None,
        reasons: None,
        properties: None,
        observed_at: unix_seconds(SystemTime::now()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_joins_city_and_country() {
        let mut attempt = minimal_attempt();
        attempt.city = Some("Antwerp".to_string());
        attempt.country_code = Some("BE".to_string());
        assert_eq!(attempt.place(), "Antwerp, BE");
        attempt.city = None;
        assert_eq!(attempt.place(), "BE");
        attempt.country_code = None;
        assert_eq!(attempt.place(), "Unknown");
    }

    #[test]
    fn unix_seconds_round_trips() {
        let now = SystemTime::now();
        let back = from_unix_seconds(unix_seconds(now));
        assert!(back <= now);
        assert!(now.duration_since(back).unwrap() < Duration::from_secs(2));
        assert_eq!(unix_seconds(UNIX_EPOCH), 0);
    }
}
