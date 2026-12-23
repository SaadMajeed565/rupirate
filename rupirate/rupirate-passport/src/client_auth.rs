//! JWT client authentication (RFC 7523): `private_key_jwt` and
//! `client_secret_jwt`.
//!
//! A client authenticates at the token endpoint (and at the
//! revocation, introspection, PAR, and device-code endpoints) with
//! a signed JWT — `client_assertion_type =
//! urn:ietf:params:oauth:client-assertion-type:jwt-bearer` and
//! `client_assertion = <JWT>` — instead of a client secret. The
//! assertion claims `iss = sub = client_id`, `aud` the token
//! endpoint URL (the full URL or the path), `exp` at most 5 minutes
//! out, and a single-use `jti`.
//!
//! `private_key_jwt` verifies the signature against the client's
//! registered public key (inline `jwks` or `jwks_uri`, RS256 or
//! ES256). `client_secret_jwt` verifies an HS256 signature with the
//! RAW client secret as the HMAC key (RFC 7523 §2.2) — which is
//! possible because secrets are stored encrypted (AES-256-GCM) when
//! `PASSPORT_SECRET_ENCRYPTION_KEY` is set. Without that key the
//! method is not advertised in discovery/metadata, and an assertion
//! presented anyway is rejected with a clear error. A secret stored
//! hashed (created before encryption was enabled) must be rotated
//! before `client_secret_jwt` works for that client.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde_json::Value;

use crate::models::ClientAssertionJtiRow;
use crate::passport::{hash_token, now_unix, Passport, PassportError, MAX_JWT_LEN};

/// The client assertion type (RFC 7523 §2.2).
pub const CLIENT_ASSERTION_TYPE: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";

/// The longest a client assertion may live: 5 minutes from `iat`
/// (RFC 7523 §3, "the authorization server SHOULD reject assertions
/// with an expiration time that is unreasonably far in the future").
const MAX_ASSERTION_LIFETIME_SECONDS: i64 = 300;

/// How far in the future a client assertion's `iat` may be, for
/// clock skew: 60 seconds — the same window DPoP allows for a
/// future `iat` (see `DPOP_IAT_FUTURE_SECONDS`).
const MAX_ASSERTION_IAT_FUTURE_SECONDS: i64 = 60;

fn invalid(message: impl Into<String>) -> PassportError {
    log::warn!("passport: client assertion rejected: {}", message.into());
    PassportError::InvalidClient
}

impl Passport {
    /// Authenticate a client with a JWT assertion (RFC 7523 §2.2).
    /// `token_endpoint_url` is the full URL of the token endpoint
    /// the assertion was presented to; the assertion's `aud` must
    /// be that URL or its path (`{prefix}/token`).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().authenticate_jwt()` instead"
    )]
    pub async fn authenticate_client_jwt(
        &self,
        assertion: &str,
        token_endpoint_url: &str,
    ) -> Result<crate::models::Client, PassportError> {
        if assertion.len() > MAX_JWT_LEN {
            log::warn!("passport: client assertion too long");
            return Err(invalid("the client assertion is too long"));
        }
        let header =
            decode_header(assertion).map_err(|_| invalid("the client assertion is malformed"))?;
        let alg = header.alg;
        if !matches!(alg, Algorithm::RS256 | Algorithm::ES256 | Algorithm::HS256) {
            return Err(invalid(
                "the client assertion's alg is not RS256, ES256, or HS256",
            ));
        }
        // The claims, decoded without verification first, so the
        // client can be found and its keys loaded.
        let payload = assertion
            .split('.')
            .nth(1)
            .ok_or_else(|| invalid("the client assertion is malformed"))?;
        let claims_json = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| invalid("the client assertion is malformed"))?;
        let claims: Value = serde_json::from_slice(&claims_json)
            .map_err(|_| invalid("the client assertion is malformed"))?;
        let iss = claims
            .get("iss")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("the client assertion has no iss"))?;
        let sub = claims
            .get("sub")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("the client assertion has no sub"))?;
        if iss != sub {
            return Err(invalid("the client assertion's iss and sub do not match"));
        }
        let client_id: i64 = iss
            .parse()
            .map_err(|_| invalid("the client assertion's iss is not a client id"))?;
        let aud = claims
            .get("aud")
            .ok_or_else(|| invalid("the client assertion has no aud"))?;
        let aud_ok = match aud {
            Value::String(aud) => self.assertion_aud_ok(aud, token_endpoint_url),
            Value::Array(values) => values.iter().any(|value| {
                value
                    .as_str()
                    .is_some_and(|aud| self.assertion_aud_ok(aud, token_endpoint_url))
            }),
            _ => false,
        };
        if !aud_ok {
            return Err(invalid(
                "the client assertion's aud is not the token endpoint",
            ));
        }
        let exp = claims
            .get("exp")
            .and_then(Value::as_i64)
            .ok_or_else(|| invalid("the client assertion has no exp"))?;
        let now = now_unix();
        if exp <= now {
            return Err(invalid("the client assertion has expired"));
        }
        if let Some(iat) = claims.get("iat").and_then(Value::as_i64) {
            // `checked_sub`: `iat` is attacker-controlled and read
            // before the signature is verified, so a hostile value
            // must not panic a debug build. An overflow means the
            // lifetime is astronomically longer than 5 minutes, so
            // it is a rejection, not a pass.
            if exp
                .checked_sub(iat)
                .is_none_or(|lived| lived > MAX_ASSERTION_LIFETIME_SECONDS)
            {
                return Err(invalid("the client assertion lives longer than 5 minutes"));
            }
            // `jsonwebtoken`'s `Validation` never checks `iat` (it
            // validates `exp` and `nbf` only), so an assertion made
            // in the future would otherwise verify: reject one
            // beyond the clock-skew allowance.
            if iat > now.saturating_add(MAX_ASSERTION_IAT_FUTURE_SECONDS) {
                return Err(invalid("the client assertion's iat is in the future"));
            }
        } else if exp.saturating_sub(now) > MAX_ASSERTION_LIFETIME_SECONDS {
            return Err(invalid("the client assertion lives longer than 5 minutes"));
        }
        let jti = claims
            .get("jti")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("the client assertion has no jti"))?;
        if jti.is_empty() || jti.len() > 128 {
            return Err(invalid("the client assertion's jti is empty or too long"));
        }
        let Some(client) = self
            .find_client(client_id)
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        else {
            log::warn!("passport: client assertion for unknown client {client_id}");
            return Err(invalid("the client is unknown"));
        };
        if client.revoked {
            log::warn!("passport: client assertion for revoked client {client_id}");
            return Err(invalid("the client is revoked"));
        }
        // The registered auth method is a contract: HS256 is
        // `client_secret_jwt`, RS256/ES256 is `private_key_jwt`,
        // and a client registered for one (or for `none` /
        // `client_secret_basic`) does not authenticate by the
        // other.
        let method_ok = match client.token_endpoint_auth_method.as_deref() {
            None => true,
            Some("client_secret_jwt") => alg == Algorithm::HS256,
            Some("private_key_jwt") => alg != Algorithm::HS256,
            Some(_) => false,
        };
        if !method_ok {
            return Err(invalid(
                "the client assertion does not match the registered auth method",
            ));
        }
        // The same per-client lockout as secret authentication: a
        // locked client is refused before its signature is even
        // checked, with the same `invalid_client` as any other
        // failure, so `client_secret_jwt` cannot be used to guess
        // the secret around the lockout.
        if self.client_auth_locked_until(client_id).await?.is_some() {
            log::warn!("passport: client assertion refused for client {client_id} (locked out)");
            self.record_audit(
                "auth_failed",
                Some(client_id),
                None,
                None,
                serde_json::json!({"reason": "locked"}),
            )
            .await;
            return Err(invalid("the client is locked out"));
        }
        // Verify the signature against the client's registered keys
        // (private_key_jwt) or its secret hash (client_secret_jwt).
        // A bad signature counts toward the lockout exactly like a
        // wrong secret; a malformed assertion rejected above does
        // not, because it cannot be attributed to a client yet.
        if let Err(error) = self.verify_client_signed_jwt(assertion, &client).await {
            self.record_client_auth_failure(client_id).await?;
            self.record_audit(
                "auth_failed",
                Some(client_id),
                None,
                None,
                serde_json::json!({"reason": "assertion signature"}),
            )
            .await;
            return Err(error);
        }
        // Single use: claim the `jti` only after the signature
        // verifies, so a failed assertion is not burned.
        self.claim_client_assertion_jti(jti, exp).await?;
        self.clear_client_auth_failures(client_id).await?;
        Ok(client)
    }

    /// Whether `aud` names the token endpoint: the full URL, or
    /// its path.
    fn assertion_aud_ok(&self, aud: &str, token_endpoint_url: &str) -> bool {
        if aud == token_endpoint_url {
            return true;
        }
        let path = format!("{}/token", self.prefix());
        if aud == path {
            return true;
        }
        // The issuer-based URL is the same endpoint under the
        // configured issuer.
        if aud == format!("{}{}", self.issuer().trim_end_matches('/'), path) {
            return true;
        }
        false
    }

    /// Verify a JWT a client signed (a client assertion, RFC 7523,
    /// or a JAR request object, RFC 9101) against the client's
    /// registered keys (RS256/ES256, inline `jwks` or `jwks_uri`) or
    /// its raw secret (HS256 — decrypted from the encrypted store,
    /// see the module docs). Returns the
    /// verified claims. Expiry is enforced; `iss`/`aud` are the
    /// caller's job, because they differ per flow.
    pub(crate) async fn verify_client_signed_jwt(
        &self,
        jwt: &str,
        client: &crate::models::Client,
    ) -> Result<Value, PassportError> {
        let header = decode_header(jwt).map_err(|_| invalid("the JWT is malformed"))?;
        let alg = header.alg;
        if !matches!(alg, Algorithm::RS256 | Algorithm::ES256 | Algorithm::HS256) {
            return Err(invalid("the JWT's alg is not RS256, ES256, or HS256"));
        }
        // The registered auth method binds the signing algorithm
        // here too, not only at the token endpoint: a
        // `private_key_jwt` client must not sign a JAR request
        // object (or an assertion) with HS256 and its retained
        // secret, a `client_secret_jwt` client must not switch
        // to a registered key, and a `none` client signs
        // nothing. Unregistered (`None`) and secret-basic/post
        // clients keep the HS256 JAR form they have always had.
        let method_ok = match client.token_endpoint_auth_method.as_deref() {
            Some("private_key_jwt") => alg != Algorithm::HS256,
            Some("client_secret_jwt") => alg == Algorithm::HS256,
            Some("none") => false,
            _ => true,
        };
        if !method_ok {
            return Err(invalid(
                "the JWT's alg does not match the registered auth method",
            ));
        }
        if alg == Algorithm::HS256 {
            let Some(row) = self.find_client_row_for_auth(client.id).await? else {
                return Err(invalid("the client is unknown"));
            };
            let Some(stored) = row.secret.as_deref() else {
                return Err(invalid("the client has no secret for HS256"));
            };
            // RFC 7523 §2.2: the HMAC key is the RAW client secret.
            // That is only possible when the secret is stored
            // encrypted (AES-256-GCM, `PASSPORT_SECRET_ENCRYPTION_KEY`):
            // a hashed secret cannot be decrypted, so a standard
            // client signing with the raw secret would fail against
            // it. Rotate the secret after enabling the encryption key
            // and it works; without the key the method is not
            // advertised at all (see `token_endpoint_auth_methods_supported`).
            let Some(raw) = self.decrypt_client_secret(stored) else {
                if stored.starts_with("enc:v1:") {
                    log::warn!(
                        "passport: client_secret_jwt for client {} failed: the secret is encrypted but the encryption key cannot decrypt it",
                        client.id
                    );
                    return Err(invalid(
                        "client_secret_jwt failed: the server cannot decrypt this client's secret (check PASSPORT_SECRET_ENCRYPTION_KEY)",
                    ));
                }
                if self.secret_encryption_enabled() {
                    log::warn!(
                        "passport: client_secret_jwt for client {} failed: the secret is stored hashed — rotate it after enabling the encryption key",
                        client.id
                    );
                    return Err(invalid(
                        "client_secret_jwt failed: this client's secret is stored hashed — rotate the secret now that secret encryption is enabled",
                    ));
                }
                log::warn!(
                    "passport: client_secret_jwt for client {} failed: secret encryption is not configured",
                    client.id
                );
                return Err(invalid(
                    "client_secret_jwt is not available: set PASSPORT_SECRET_ENCRYPTION_KEY and rotate the client secret",
                ));
            };
            let decoding = DecodingKey::from_secret(raw.as_bytes());
            let mut validation = Validation::new(Algorithm::HS256);
            validation.validate_aud = false;
            validation.required_spec_claims = std::collections::HashSet::new();
            return decode::<Value>(jwt, &decoding, &validation)
                .map(|data| data.claims)
                .map_err(|_| {
                    log::warn!("passport: HS256 client JWT failed for client {}", client.id);
                    invalid("the JWT's signature does not verify")
                });
        }
        let jwks = self.client_jwks_json(client).await?;
        let Some(keys) = jwks.get("keys").and_then(Value::as_array) else {
            return Err(invalid("the client has no registered public keys"));
        };
        // Bounded work per assertion: a client that registers a
        // thousand keys (or one enormous RSA modulus) must not
        // make every authentication attempt verify against all
        // of them. When the assertion names a `kid`, only that
        // key is tried.
        let kid = header.kid.as_deref();
        for key in keys.iter().take(16) {
            if let Some(kid) = kid {
                if key.get("kid").and_then(Value::as_str) != Some(kid) {
                    continue;
                }
            }
            let decoding = match (alg, key.get("kty").and_then(Value::as_str)) {
                (Algorithm::RS256, Some("RSA")) => {
                    let (Some(n), Some(e)) = (
                        key.get("n").and_then(Value::as_str),
                        key.get("e").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    // 1024 base64url chars is a 6144-bit modulus;
                    // anything larger is verification-cost abuse,
                    // and a huge exponent likewise.
                    if n.len() > 1024 || e.len() > 16 {
                        continue;
                    }
                    DecodingKey::from_rsa_components(n, e).ok()
                }
                (Algorithm::ES256, Some("EC")) => {
                    if key.get("crv").and_then(Value::as_str) != Some("P-256") {
                        continue;
                    }
                    let (Some(x), Some(y)) = (
                        key.get("x").and_then(Value::as_str),
                        key.get("y").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    if x.len() > 64 || y.len() > 64 {
                        continue;
                    }
                    DecodingKey::from_ec_components(x, y).ok()
                }
                _ => continue,
            };
            let Some(decoding) = decoding else {
                continue;
            };
            let mut validation = Validation::new(alg);
            validation.validate_aud = false;
            validation.required_spec_claims = std::collections::HashSet::new();
            if let Ok(data) = decode::<Value>(jwt, &decoding, &validation) {
                return Ok(data.claims);
            }
        }
        log::warn!(
            "passport: client JWT signature failed for client {}",
            client.id
        );
        Err(invalid("the JWT's signature does not verify"))
    }

    /// The client's JWKS document: inline when registered, else
    /// fetched from its `jwks_uri` (best-effort, 5 second timeout).
    async fn client_jwks_json(
        &self,
        client: &crate::models::Client,
    ) -> Result<Value, PassportError> {
        if let Some(jwks) = client.jwks.as_deref() {
            if jwks.len() > 64 * 1024 {
                return Err(invalid("the client's registered jwks is too large"));
            }
            return serde_json::from_str(jwks)
                .map_err(|_| invalid("the client's registered jwks is not valid JSON"));
        }
        let Some(uri) = client.jwks_uri.as_deref() else {
            return Err(invalid("the client has no registered public keys"));
        };
        // No redirects, no transport retry (see
        // `server_fetch_client`), and the cap is enforced while
        // streaming, not after buffering an unbounded body.
        let response = crate::passport::server_fetch_client()
            .get(uri)
            .timeout(std::time::Duration::from_secs(5))
            .redact_url()
            .stream()
            .await
            .map_err(|error| {
                log::warn!(
                    "passport: could not fetch the JWKS for client {} from {uri}: {error}",
                    client.id
                );
                invalid("the client's JWKS could not be fetched")
            })?;
        use laravel::stream::StreamExt as _;
        let mut body: Vec<u8> = Vec::new();
        let mut chunks = response.chunks();
        while let Some(chunk) = chunks.next().await {
            let chunk = chunk.map_err(|_| invalid("the client's JWKS could not be fetched"))?;
            if body.len() + chunk.len() > 64 * 1024 {
                return Err(invalid("the client's fetched JWKS is too large"));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|_| invalid("the client's JWKS is not valid JSON"))
    }

    /// The client row, for the stored secret hash (client_secret_jwt).
    async fn find_client_row_for_auth(
        &self,
        id: i64,
    ) -> Result<Option<crate::models::ClientRow>, PassportError> {
        self.find_client_row(id)
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))
    }

    /// Claim a client assertion's `jti` (RFC 7523 §3): record it so
    /// the assertion cannot be replayed. Returns an error when the
    /// `jti` was already claimed and is still within its window.
    async fn claim_client_assertion_jti(&self, jti: &str, exp: i64) -> Result<(), PassportError> {
        let id = hash_token(jti);
        let now = now_unix();
        if let Some(seen) = laravel::db::table("oauth_client_assertion_jtis")
            .filter(laravel::db::col("id").eq(id.clone()))
            .first::<ClientAssertionJtiRow>()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        {
            if seen.expires_at > now {
                return Err(invalid("the client assertion was already used"));
            }
            laravel::db::query!(
                "DELETE FROM oauth_client_assertion_jtis WHERE id = {id} AND expires_at <= {now}"
            )
            .delete()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?;
        }
        match laravel::db::table("oauth_client_assertion_jtis")
            .insert(laravel::db::values! { id: id.clone(), expires_at: exp })
            .await
        {
            Ok(_) => Ok(()),
            Err(error) => {
                let claimed = laravel::db::table("oauth_client_assertion_jtis")
                    .filter(laravel::db::col("id").eq(id))
                    .first::<ClientAssertionJtiRow>()
                    .await
                    .map_err(|error| PassportError::Storage(error.to_string()))?;
                if claimed.is_some() {
                    Err(invalid("the client assertion was already used"))
                } else {
                    Err(PassportError::Storage(error.to_string()))
                }
            }
        }
    }
}
