//! The device cookie: a `suspicious_login_device` cookie that marks
//! a browser as a known device for a user, even when the user agent
//! changes.
//!
//! The value is a plain JSON payload (`user_id`, device, random
//! token). It carries no secret: the `web` group's `EncryptCookies`
//! middleware encrypts every cookie on the way out and decrypts it on
//! the way back, so only the application can mint or read one. Never
//! exempt this cookie from encryption, and never trust it on a route
//! outside the `web` group: there it travels in the clear and anyone
//! can forge it.
//!
//! The cookie lasts 365 days, is HttpOnly, SameSite=Lax, and Secure
//! on HTTPS requests. Recognition checks the payload shape and that
//! the user id matches; a cookie for another user, or a malformed
//! one, counts as no cookie.

use laravel::cookie::{Cookie, SameSite};
use laravel::http::Request;
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};

/// Cookie name. Keep it in sync with `LoginContext::from_request`.
pub const COOKIE_NAME: &str = "suspicious_login_device";

/// Days the device cookie lasts.
pub const COOKIE_DAYS: i64 = 365;

/// The cookie payload. `v` lets the format change later without old
/// cookies being mistaken for new ones.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct DeviceCookiePayload {
    v: u32,
    u: String,
    d: String,
    t: String,
}

/// Build the cookie value for a user and device. The token is a fresh
/// random UUID per issue; it is not checked server-side, because the
/// cookie's integrity comes from the framework's encryption.
pub fn issue(user_id: &str, device: &str) -> String {
    let payload = DeviceCookiePayload {
        v: 1,
        u: user_id.to_string(),
        d: device.to_string(),
        t: laravel::str::uuid().to_string(),
    };
    serde_json::to_string(&payload).unwrap_or_default()
}

/// Read a cookie value back. Returns the device when the payload is
/// well formed and belongs to this user, `None` otherwise.
pub fn recognize(cookie_value: &str, user_id: &str) -> Option<String> {
    let payload: DeviceCookiePayload = serde_json::from_str(cookie_value).ok()?;
    if payload.v != 1 || payload.u != user_id {
        return None;
    }
    if payload.d.is_empty() || payload.t.is_empty() {
        return None;
    }
    Some(payload.d)
}

/// Build the response cookie for a login. Set it on the login
/// response (or any response after a successful login) so the next
/// login from this browser carries it.
pub fn cookie_for(request: &Request, user_id: &str, device: &str) -> Cookie {
    Cookie::new(COOKIE_NAME, issue(user_id, device))
        .max_age(COOKIE_DAYS.days())
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(request.is_secure())
}

/// Helpers on the `DeviceCookie` name, for callers that prefer a type
/// to free functions.
pub struct DeviceCookie;

impl DeviceCookie {
    /// See [`issue`].
    pub fn issue(user_id: &str, device: &str) -> String {
        issue(user_id, device)
    }

    /// See [`recognize`].
    pub fn recognize(cookie_value: &str, user_id: &str) -> Option<String> {
        recognize(cookie_value, user_id)
    }

    /// See [`cookie_for`].
    pub fn cookie_for(request: &Request, user_id: &str, device: &str) -> Cookie {
        cookie_for(request, user_id, device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_round_trips_for_the_same_user() {
        let value = issue("user-1", "Chrome on macOS");
        assert_eq!(
            recognize(&value, "user-1").as_deref(),
            Some("Chrome on macOS")
        );
        // Another user's cookie does not count.
        assert_eq!(recognize(&value, "user-2"), None);
        // Garbage does not count.
        assert_eq!(recognize("not json", "user-1"), None);
        assert_eq!(recognize("", "user-1"), None);
        // Two issues mint different tokens.
        assert_ne!(issue("user-1", "Chrome on macOS"), value);
    }

    #[test]
    fn tampered_payloads_are_rejected() {
        let mut payload = issue("user-1", "Chrome on macOS");
        payload.push_str("tampered");
        assert_eq!(recognize(&payload, "user-1"), None);
        let wrong_version = serde_json::json!({
            "v": 2, "u": "user-1", "d": "Chrome on macOS", "t": "x"
        })
        .to_string();
        assert_eq!(recognize(&wrong_version, "user-1"), None);
        let empty_device = serde_json::json!({
            "v": 1, "u": "user-1", "d": "", "t": "x"
        })
        .to_string();
        assert_eq!(recognize(&empty_device, "user-1"), None);
        let empty_token = serde_json::json!({
            "v": 1, "u": "user-1", "d": "Chrome on macOS", "t": ""
        })
        .to_string();
        assert_eq!(recognize(&empty_token, "user-1"), None);
    }
}
