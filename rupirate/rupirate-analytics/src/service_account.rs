//! Google service-account credentials and the OAuth JWT grant.
//!
//! Upstream authenticates with a service-account JSON file and exchanges
//! a signed JWT for a short-lived access token. This module does the same
//! in Rust: it parses the JSON (from a file path or inline text), signs
//! an RS256 JWT with the account's private key, and POSTs it to Google's
//! token endpoint. The token is cached in memory until shortly before it
//! expires, so a report burst costs one token exchange.
//!
//! The private key never leaves this module: error messages name the
//! failure, never the key material.

use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use serde::Serialize;

/// The Google OAuth scope for read-only Analytics Data API access.
const ANALYTICS_READONLY_SCOPE: &str = "https://www.googleapis.com/auth/analytics.readonly";
/// Google's token endpoint, used when neither the config nor the JSON
/// file names another one.
pub const DEFAULT_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// How long a signed JWT stays valid, in seconds.
const ASSERTION_LIFETIME_SECS: i64 = 3600;

/// A parsed Google service-account JSON file: the fields the JWT grant
/// needs. `token_uri` is optional; when present it is the token endpoint
/// the JSON file itself names.
#[derive(Clone)]
pub struct ServiceAccountCredentials {
    pub client_email: String,
    private_key: String,
    pub token_uri: Option<String>,
}

impl std::fmt::Debug for ServiceAccountCredentials {
    /// Redacted: the private key must never reach a log line through a
    /// stray `{:?}`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceAccountCredentials")
            .field("client_email", &self.client_email)
            .field("private_key", &"[redacted]")
            .field("token_uri", &self.token_uri)
            .finish()
    }
}

/// Largest service-account JSON accepted, inline or from a file. A real
/// Google key file is a few kilobytes.
pub(crate) const MAX_CREDENTIALS_BYTES: usize = 1024 * 1024;

impl ServiceAccountCredentials {
    /// Parse service-account JSON text. Requires `client_email` and
    /// `private_key`; `token_uri` is optional.
    pub fn from_json_str(json: &str) -> laravel::Result<Self> {
        if json.len() > MAX_CREDENTIALS_BYTES {
            return Err(laravel::Error::msg(
                "Analytics service account credentials are larger than 1 MiB",
            ));
        }
        let value: serde_json::Value = serde_json::from_str(json).map_err(|_| {
            laravel::Error::msg("Analytics service account credentials are not valid JSON")
        })?;
        Self::from_json_value(&value)
    }

    pub fn from_json_value(value: &serde_json::Value) -> laravel::Result<Self> {
        if let Some(kind) = value.get("type") {
            if kind.as_str() != Some("service_account") {
                return Err(laravel::Error::msg(
                    "Analytics service account credentials type is not service_account",
                ));
            }
        }
        let token_uri = value
            .get("token_uri")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        if let Some(uri) = &token_uri {
            crate::endpoint::validate_token_uri(uri, "Analytics service account token_uri")?;
        }
        let client_email = value
            .get("client_email")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                laravel::Error::msg(
                    "Analytics service account credentials are missing client_email",
                )
            })?;
        let private_key = value
            .get("private_key")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                laravel::Error::msg("Analytics service account credentials are missing private_key")
            })?;
        // Fail fast on a key that cannot sign at all, before any request.
        // The error names the failure only; the key itself never appears
        // in a message.
        EncodingKey::from_rsa_pem(private_key.as_bytes()).map_err(|_| {
            laravel::Error::msg("Analytics service account private_key is not a valid RSA PEM key")
        })?;
        if !client_email.contains('@')
            || client_email
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(laravel::Error::msg(
                "Analytics service account client_email is not an email address",
            ));
        }
        Ok(Self {
            client_email: client_email.to_string(),
            private_key: private_key.to_string(),
            token_uri,
        })
    }

    /// Build the signed JWT assertion for `token_url`: RS256, issued now,
    /// valid for one hour, scoped to read-only Analytics access.
    pub fn assertion(&self, token_url: &str) -> laravel::Result<String> {
        let now = chrono::Utc::now().timestamp();
        #[derive(Serialize)]
        struct Claims<'a> {
            iss: &'a str,
            scope: &'a str,
            aud: &'a str,
            iat: i64,
            exp: i64,
        }
        let claims = Claims {
            iss: &self.client_email,
            scope: ANALYTICS_READONLY_SCOPE,
            aud: token_url,
            iat: now,
            exp: now + ASSERTION_LIFETIME_SECS,
        };
        let key = EncodingKey::from_rsa_pem(self.private_key.as_bytes()).map_err(|_| {
            laravel::Error::msg("Analytics service account private_key is not a valid RSA PEM key")
        })?;
        encode(&Header::new(Algorithm::RS256), &claims, &key).map_err(|e| {
            laravel::Error::msg(format!(
                "Analytics could not sign the service account assertion: {e}"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_fields_and_bad_json() {
        assert!(ServiceAccountCredentials::from_json_str("not json").is_err());
        assert!(ServiceAccountCredentials::from_json_str(r#"{"private_key": "x"}"#).is_err());
        assert!(ServiceAccountCredentials::from_json_str(r#"{"client_email": "a@b.c"}"#).is_err());
        assert!(ServiceAccountCredentials::from_json_str(
            r#"{"client_email": "a@b.c", "private_key": "not a pem key"}"#
        )
        .is_err());
    }

    #[test]
    fn rejects_wrong_type_and_foreign_token_uri() {
        for json in [
            r#"{"type": "authorized_user", "client_email": "a@b.c", "private_key": "x"}"#,
            r#"{"type": "service_account", "client_email": "a@b.c", "private_key": "x", "token_uri": "https://evil.example/token"}"#,
        ] {
            assert!(
                ServiceAccountCredentials::from_json_str(json).is_err(),
                "{json}"
            );
        }
    }
}
