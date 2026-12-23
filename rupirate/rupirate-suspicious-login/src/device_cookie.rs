//! The device cookie: a `suspicious_login_device` cookie that marks
//! a browser as a known device for a user, even when the user agent
//! changes.
//!
//! The value is a plain JSON payload (`user_id`, device, random
//! token, issued-at). It carries no secret: the `web` group's
//! `EncryptCookies` middleware encrypts every cookie on the way out
//! and decrypts it on the way back, so only the application can mint
//! or read one. Never exempt this cookie from encryption, and never
//! trust it on a route outside the `web` group: there it travels in
//! the clear and anyone can forge a known-device cookie for any user.
//!
//! When that guarantee is not available, use the signed form
//! ([`issue_signed`] / [`recognize_signed`], HMAC-SHA256 with an
//! application key) and hand the same key to the monitor with
//! `with_device_cookie_key`: unsigned or wrongly signed cookies then
//! count as no cookie.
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
    /// Issued-at, Unix seconds. Required: a cookie without it has
    /// no expiry and is not recognized.
    #[serde(default)]
    iat: i64,
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> Vec<u8> {
    use sha2::Digest as _;
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let digest = sha2::Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let inner: Vec<u8> = key_block
        .iter()
        .map(|b| b ^ 0x36)
        .chain(message.iter().copied())
        .collect();
    let inner_hash = sha2::Sha256::digest(&inner);
    let outer: Vec<u8> = key_block
        .iter()
        .map(|b| b ^ 0x5c)
        .chain(inner_hash.iter().copied())
        .collect();
    sha2::Sha256::digest(&outer).to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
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
        iat: now_unix(),
    };
    serde_json::to_string(&payload).unwrap_or_default()
}

/// Read a cookie value back. Returns the device when the payload is
/// well formed and belongs to this user, `None` otherwise.
pub fn recognize(cookie_value: &str, user_id: &str) -> Option<String> {
    if cookie_value.len() > 4096 {
        return None;
    }
    let payload: DeviceCookiePayload = serde_json::from_str(cookie_value).ok()?;
    if payload.v != 1 || payload.u != user_id {
        return None;
    }
    if payload.d.is_empty()
        || payload.d.len() > 255
        || payload.t.len() < 16
        || payload.t.len() > 128
    {
        return None;
    }
    // Expiry is enforced from the payload too, not only by the
    // browser honouring Max-Age: a replayed year-old cookie, one
    // dated in the future, or one with no issued-at at all (which
    // would otherwise be immortal) counts as no cookie.
    if payload.iat <= 0 {
        return None;
    }
    let age = now_unix() - payload.iat;
    if !(-300..=COOKIE_DAYS * 86_400).contains(&age) {
        return None;
    }
    Some(payload.d)
}

/// Issue a signed cookie value: `payload.hmac_hex`. The key should be
/// a stable application secret of at least 16 bytes.
pub fn issue_signed(key: &[u8], user_id: &str, device: &str) -> String {
    assert!(
        key.len() >= 16,
        "device cookie key must be at least 16 bytes"
    );
    let payload = issue(user_id, device);
    let signature = hex(&hmac_sha256(key, payload.as_bytes()));
    format!("{payload}.{signature}")
}

/// Recognize a signed cookie. Unsigned values, a wrong key, a
/// tampered payload, and expired cookies all return `None`.
pub fn recognize_signed(key: &[u8], cookie_value: &str, user_id: &str) -> Option<String> {
    if key.len() < 16 {
        // A short key is forgeable by guessing; refuse rather than
        // honour cookies signed with it.
        return None;
    }
    let (payload, signature) = cookie_value.rsplit_once('.')?;
    let expected = hex(&hmac_sha256(key, payload.as_bytes()));
    if !constant_time_eq(expected.as_bytes(), signature.as_bytes()) {
        return None;
    }
    // Signed cookies must carry an issued-at so expiry can be checked.
    let parsed: DeviceCookiePayload = serde_json::from_str(payload).ok()?;
    if parsed.iat <= 0 {
        return None;
    }
    recognize(payload, user_id)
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

    /// See [`issue_signed`].
    pub fn issue_signed(key: &[u8], user_id: &str, device: &str) -> String {
        issue_signed(key, user_id, device)
    }

    /// See [`recognize_signed`].
    pub fn recognize_signed(key: &[u8], cookie_value: &str, user_id: &str) -> Option<String> {
        recognize_signed(key, cookie_value, user_id)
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

    #[test]
    fn cookie_without_issued_at_is_not_immortal() {
        // SECURITY PoC: iat missing/0 was accepted forever (replay).
        let no_iat =
            serde_json::json!({"v":1,"u":"user-1","d":"Chrome","t":"0123456789abcdef"}).to_string();
        assert_eq!(recognize(&no_iat, "user-1"), None);
        let zero_iat =
            serde_json::json!({"v":1,"u":"user-1","d":"Chrome","t":"0123456789abcdef","iat":0})
                .to_string();
        assert_eq!(recognize(&zero_iat, "user-1"), None);
    }
}
