//! Verify-only client for resource servers (the `verify-only`
//! Cargo feature): validate JWT access tokens against a JWKS, and
//! introspect tokens at the authorization server — with no
//! database, no migrations, no server code, and no framework
//! dependency.
//!
//! A resource server that only needs to check tokens depends on the
//! crate like this:
//!
//! ```toml
//! [dependencies]
//! rupirate-passport = { version = "0.5", default-features = false, features = ["verify-only"] }
//! ```
//!
//! Then verify a bearer token against the authorization server's
//! JWKS:
//!
//! ```no_run
//! use rupirate_passport::verify::JwtVerifier;
//!
//! let verifier = JwtVerifier::from_jwks_url("https://auth.example.com/.well-known/jwks.json")
//!     .unwrap()
//!     .with_issuer("https://auth.example.com");
//! let claims = verifier.verify_access_token("eyJ...").unwrap();
//! assert_eq!(claims.client_id, "42");
//! ```
//!
//! Or introspect an opaque token (RFC 7662) at the server:
//!
//! ```no_run
//! use rupirate_passport::verify::IntrospectionClient;
//!
//! let client = IntrospectionClient::new(
//!     "https://auth.example.com/oauth/introspect",
//!     "my-client-id",
//!     "my-client-secret",
//! );
//! let result = client.introspect("opaque-token").unwrap();
//! assert!(result.active);
//! ```
//!
//! Caveats: this module verifies RS256 JWTs only (the server signs
//! with RS256); a JWKS fetched over plain `http://` is only safe on
//! a trusted network — use `https://` in production. The verifier
//! checks the signature, `exp`, and (when configured) `iss` and
//! `aud`; revocation is NOT checked locally — a revoked JWT still
//! verifies until it expires, so call introspection when
//! revocation must be fresh.

use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};

/// Why token verification failed. The token itself is never
/// included in the message.
#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    /// The token's signature does not verify against any key in the
    /// JWKS, or the token is malformed.
    #[error("invalid token: {0}")]
    InvalidToken(String),
    /// The token has expired (`exp` is in the past).
    #[error("the token has expired")]
    Expired,
    /// The token's `iss` is not the expected issuer.
    #[error("wrong issuer: {0}")]
    WrongIssuer(String),
    /// The token's `aud` is not the expected audience.
    #[error("wrong audience: {0}")]
    WrongAudience(String),
    /// The JWKS could not be read (bad JSON, no RSA keys, or a
    /// fetch failure).
    #[error("invalid JWKS: {0}")]
    InvalidJwks(String),
    /// The introspection endpoint could not be reached or answered
    /// with something unusable.
    #[error("introspection failed: {0}")]
    Introspection(String),
}

/// A verified JWT access token's claims (what the server puts in
/// one — see `AccessTokenClaims` in the server).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedAccessToken {
    /// The issuer — this server.
    pub iss: String,
    /// The user, as a string, or `None` for client-credentials
    /// tokens.
    #[serde(default)]
    pub sub: Option<String>,
    /// The client the token was issued to, as a string.
    pub client_id: String,
    /// The token's scopes, space-delimited.
    #[serde(default)]
    pub scope: String,
    /// Unix seconds when the token expires.
    pub exp: i64,
    /// Unix seconds when the token was issued.
    pub iat: i64,
    /// The token's id — the row id in `oauth_access_tokens`.
    pub jti: String,
}

/// An introspection response (RFC 7662), as
/// [`IntrospectionClient::introspect`] returns it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntrospectionResponse {
    /// Whether the token is currently valid.
    pub active: bool,
    /// The client the token was issued to.
    #[serde(default)]
    pub client_id: Option<i64>,
    /// The user the token acts for.
    #[serde(default)]
    pub user_id: Option<i64>,
    /// The token's scopes, space-delimited.
    #[serde(default)]
    pub scope: Option<String>,
    /// Unix seconds when the token expires.
    #[serde(default)]
    pub exp: Option<i64>,
    /// `Bearer`, or `DPoP` for a DPoP-bound token.
    #[serde(default)]
    pub token_type: Option<String>,
}

/// Verifies RS256 JWT access tokens against a JWKS (from a URL or a
/// static JWKS document). No database, no server: the verifier
/// holds the public keys in memory.
pub struct JwtVerifier {
    /// `(kid, key)` pairs, in JWKS order.
    keys: Vec<(String, DecodingKey)>,
    /// The expected `iss`, when configured.
    issuer: Option<String>,
    /// The expected `aud`, when configured.
    audience: Option<String>,
}

impl JwtVerifier {
    /// Build from a JWKS document (the JSON the server publishes at
    /// `/.well-known/jwks.json`).
    pub fn from_jwks_json(jwks: &str) -> Result<Self, VerifyError> {
        let parsed: serde_json::Value = serde_json::from_str(jwks)
            .map_err(|error| VerifyError::InvalidJwks(format!("not valid JSON: {error}")))?;
        let keys = parsed
            .get("keys")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| VerifyError::InvalidJwks("no `keys` array".to_string()))?;
        let mut out = Vec::new();
        for key in keys {
            let (Some(n), Some(e)) = (
                key.get("n").and_then(serde_json::Value::as_str),
                key.get("e").and_then(serde_json::Value::as_str),
            ) else {
                continue;
            };
            let kid = key
                .get("kid")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let decoding = DecodingKey::from_rsa_components(n, e)
                .map_err(|error| VerifyError::InvalidJwks(format!("unusable RSA key: {error}")))?;
            out.push((kid, decoding));
        }
        if out.is_empty() {
            return Err(VerifyError::InvalidJwks(
                "no usable RSA keys in the JWKS".to_string(),
            ));
        }
        Ok(Self {
            keys: out,
            issuer: None,
            audience: None,
        })
    }

    /// Build by fetching the JWKS from a URL (usually the server's
    /// `/.well-known/jwks.json`). A blocking HTTP GET with a
    /// 10-second timeout. Use `https://` in production.
    pub fn from_jwks_url(url: &str) -> Result<Self, VerifyError> {
        let response = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|error| {
                VerifyError::InvalidJwks(format!("cannot build an HTTP client: {error}"))
            })?
            .get(url)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|error| {
                VerifyError::InvalidJwks(format!("cannot fetch the JWKS from {url}: {error}"))
            })?;
        let text = response.text().map_err(|error| {
            VerifyError::InvalidJwks(format!("cannot read the JWKS from {url}: {error}"))
        })?;
        Self::from_jwks_json(&text)
    }

    /// Expect this `iss` on every token (the authorization server's
    /// issuer URL). Without it, any issuer whose key is in the JWKS
    /// verifies — the JWKS is the trust anchor either way, but
    /// pinning the issuer stops a token from another issuer that
    /// shares the key set.
    pub fn with_issuer(mut self, issuer: &str) -> Self {
        self.issuer = Some(issuer.to_owned());
        self
    }

    /// Expect this `aud` on every token (a resource indicator, RFC
    /// 8707, when the token carries one).
    pub fn with_audience(mut self, audience: &str) -> Self {
        self.audience = Some(audience.to_owned());
        self
    }

    /// Verify a JWT and return its claims as `T`. The signature is
    /// checked against the key whose `kid` matches the token's
    /// header first, then every other key; `exp` is always checked,
    /// and `iss`/`aud` when configured. A token with a bad
    /// signature, a wrong issuer, or an expired `exp` is an error —
    /// never a claim.
    pub fn verify<T: serde::de::DeserializeOwned>(&self, token: &str) -> Result<T, VerifyError> {
        if token.len() > 8192 {
            return Err(VerifyError::InvalidToken(
                "the token is too long".to_string(),
            ));
        }
        let header = jsonwebtoken::decode_header(token)
            .map_err(|error| VerifyError::InvalidToken(format!("malformed JWT: {error}")))?;
        if header.alg != Algorithm::RS256 {
            return Err(VerifyError::InvalidToken(format!(
                "unsupported alg `{:?}` (only RS256)",
                header.alg
            )));
        }
        // The key the token names first, then the rest — a rotated
        // key still verifies until it leaves the JWKS.
        let mut ordered: Vec<&DecodingKey> = Vec::new();
        if let Some(kid) = header.kid.as_deref() {
            for (held_kid, key) in &self.keys {
                if held_kid == kid {
                    ordered.push(key);
                }
            }
        }
        for (_, key) in &self.keys {
            if !ordered.iter().any(|held| std::ptr::eq(*held, key)) {
                ordered.push(key);
            }
        }
        let mut last_error: Option<VerifyError> = None;
        for key in ordered {
            let mut validation = Validation::new(Algorithm::RS256);
            // Strict expiry: no leeway — a token past `exp` is
            // expired, even by a second.
            validation.leeway = 0;
            validation.validate_aud = self.audience.is_some();
            if let Some(issuer) = self.issuer.as_deref() {
                validation.set_issuer(&[issuer]);
                // `jsonwebtoken` only checks `iss` when the token
                // carries one: without this, a token with NO `iss`
                // passes a configured issuer check.
                validation.required_spec_claims.insert("iss".to_owned());
            }
            if let Some(audience) = self.audience.as_deref() {
                validation.set_audience(&[audience]);
                // Same for `aud`: a token with no audience must not
                // pass a configured audience check.
                validation.required_spec_claims.insert("aud".to_owned());
            }
            match jsonwebtoken::decode::<T>(token, key, &validation) {
                Ok(data) => return Ok(data.claims),
                Err(error) => {
                    let kind = error.kind();
                    let message = error.to_string();
                    last_error = Some(match kind {
                        jsonwebtoken::errors::ErrorKind::ExpiredSignature => VerifyError::Expired,
                        jsonwebtoken::errors::ErrorKind::InvalidIssuer => {
                            VerifyError::WrongIssuer(message)
                        }
                        jsonwebtoken::errors::ErrorKind::InvalidAudience => {
                            VerifyError::WrongAudience(message)
                        }
                        _ => VerifyError::InvalidToken(message),
                    });
                }
            }
        }
        Err(last_error
            .unwrap_or_else(|| VerifyError::InvalidToken("no key verifies the token".to_string())))
    }

    /// Verify a JWT access token and return its claims.
    pub fn verify_access_token(&self, token: &str) -> Result<VerifiedAccessToken, VerifyError> {
        self.verify(token)
    }
}

/// An introspection client (RFC 7662): POSTs to the authorization
/// server's introspection endpoint with client credentials, so an
/// opaque token (or a JWT whose revocation must be fresh) can be
/// checked. The response is authoritative — unlike local JWKS
/// verification, introspection sees revocations.
pub struct IntrospectionClient {
    endpoint: String,
    client_id: String,
    client_secret: String,
}

impl IntrospectionClient {
    /// Build for an introspection endpoint, with the client
    /// credentials the server registered for this resource server.
    pub fn new(endpoint: &str, client_id: &str, client_secret: &str) -> Self {
        Self {
            endpoint: endpoint.to_owned(),
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
        }
    }

    /// Introspect `token`: `active` plus its client, user, scopes,
    /// and expiry when it is valid. A network or server failure is
    /// an error, not `active: false` — failing open would admit a
    /// token the server never saw.
    pub fn introspect(&self, token: &str) -> Result<IntrospectionResponse, VerifyError> {
        let response = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|error| {
                VerifyError::Introspection(format!("cannot build an HTTP client: {error}"))
            })?
            .post(&self.endpoint)
            .form(&[
                ("token", token),
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
            ])
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|error| {
                VerifyError::Introspection(format!("introspection request failed: {error}"))
            })?;
        response.json::<IntrospectionResponse>().map_err(|error| {
            VerifyError::Introspection(format!("introspection response is not valid JSON: {error}"))
        })
    }
}
