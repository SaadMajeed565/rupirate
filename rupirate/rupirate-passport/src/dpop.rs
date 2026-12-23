//! DPoP (RFC 9449): sender-constraining tokens with proof of
//! possession.
//!
//! A DPoP proof is a JWT in the `DPoP` header of a request, signed
//! by a key the client holds. The proof carries the public key in
//! its header (`jwk`), the HTTP method (`htm`) and target URI
//! (`htu`) it is for, a creation time (`iat`), and a unique id
//! (`jti`). When a proof is presented with an access token (resource
//! access), it also carries `ath`, the hash of that token.
//!
//! The authorization server binds an issued access token to the
//! proof's key: the token's row records the key's RFC 7638 SHA-256
//! thumbprint as `cnf.jkt`, the token response says
//! `token_type: DPoP`, and introspection reports the same `cnf`.
//! A resource server then requires a fresh proof for the same key
//! on every request.
//!
//! `ath` — verified against the RFC text (RFC 9449 §4.2, §4.3 check
//! 12) — is the hash of the *access token*, and it is only checked
//! on resource access, where a token is presented. It is NOT the
//! hash of the authorization code, and it is NOT checked at the
//! token endpoint: the RFC binds the authorization code to the key
//! with the `dpop_jkt` authorize parameter (§10) instead, which
//! this crate implements (see DOCUMENTATION.md's DPoP section). At
//! the token endpoint a proof carries only `jti`, `htm`, `htu`, and
//! `iat`.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::jwt::{ec_jwk_thumbprint, jwk_thumbprint};
use crate::models::DpopJtiRow;
use crate::passport::{
    hash_token, now_unix, Passport, PassportError, MAX_CREDENTIAL_LEN, MAX_JWT_LEN,
};

/// How far in the past a DPoP proof's `iat` may be (RFC 9449 §4.3
/// check 11, §11.1): 300 seconds.
pub const DPOP_IAT_PAST_SECONDS: i64 = 300;
/// How far in the future a DPoP proof's `iat` may be, for clock
/// skew (RFC 9449 §11.1): 60 seconds.
pub const DPOP_IAT_FUTURE_SECONDS: i64 = 60;
/// How long a used proof's `jti` is remembered (RFC 9449 §11.1):
/// the full window in which a proof could still be accepted
/// (300 seconds past + 60 seconds future).
pub const DPOP_JTI_TTL_SECONDS: i64 = DPOP_IAT_PAST_SECONDS + DPOP_IAT_FUTURE_SECONDS;

/// A validated DPoP proof (RFC 9449 §4.2).
#[derive(Debug, Clone)]
pub struct DpopProof {
    /// The RFC 7638 SHA-256 thumbprint of the proof's public key —
    /// the value a token is bound to as `cnf.jkt`.
    pub jkt: String,
    /// The proof's unique id.
    pub jti: String,
    /// The proof's creation time, in Unix seconds.
    pub iat: i64,
    /// The HTTP method the proof is for.
    pub htm: String,
    /// The HTTP target URI the proof is for (no query or fragment).
    pub htu: String,
    /// The hash of the access token, when the proof was presented
    /// with one (resource access, RFC 9449 §4.3 check 12).
    pub ath: Option<String>,
}

/// The base64url SHA-256 hash of a value — the `ath` claim
/// (RFC 9449 §4.2).
pub(crate) fn dpop_hash(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}

/// The private-key members a JWK must not carry (RFC 9449 §4.3
/// check 7). The embedded JWK is a public key; a proof that smuggles
/// a private key in it is rejected. `d` is the RSA/EC private
/// exponent; the rest are RSA private primes and CRT values.
const PRIVATE_JWK_MEMBERS: [&str; 7] = ["d", "p", "q", "dp", "dq", "qi", "oth"];

/// A DPoP proof is invalid, with a fixed prefix so the caller can
/// tell a proof failure from a storage failure.
fn invalid(message: impl Into<String>) -> PassportError {
    PassportError::InvalidDpopProof(message.into())
}

impl Passport {
    /// Validate a DPoP proof (RFC 9449 §4.3), and record its `jti`
    /// so the proof cannot be replayed while it could still be
    /// accepted (§11.1).
    ///
    /// `method` and `url` are the HTTP method and target URI of the
    /// request the proof is attached to (`htu` is compared without
    /// query or fragment). `expected_ath` is the hash of the access
    /// token the proof is presented with — `Some` on resource
    /// access, `None` at the token endpoint, where no token is
    /// presented yet. RSA (`RS256`) and P-256 (`ES256`) proofs are
    /// accepted; the thumbprint is the RFC 7638 SHA-256 thumbprint
    /// of the proof's public key.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().validate_dpop_proof()` instead"
    )]
    pub async fn validate_dpop_proof(
        &self,
        proof: &str,
        method: &str,
        url: &str,
        expected_ath: Option<&str>,
    ) -> Result<DpopProof, PassportError> {
        if proof.len() > MAX_JWT_LEN {
            return Err(invalid("the DPoP proof is too long"));
        }
        // Checks 4–7: the header. `typ` must be `dpop+jwt`, the
        // algorithm an asymmetric one this server supports (RS256
        // or ES256), and the embedded JWK a public key (no private
        // members).
        let header = decode_header(proof).map_err(|_| invalid("the DPoP proof is malformed"))?;
        if header.typ.as_deref() != Some("dpop+jwt") {
            return Err(invalid("the DPoP proof's typ is not dpop+jwt"));
        }
        if header.alg != Algorithm::RS256 && header.alg != Algorithm::ES256 {
            return Err(invalid("the DPoP proof's alg is not RS256 or ES256"));
        }
        let jwk = header
            .jwk
            .ok_or_else(|| invalid("the DPoP proof has no jwk"))?;
        // The thumbprint, and the key the signature is verified
        // with: RSA (n, e) or P-256 EC (x, y).
        let (jkt, key) = match jwk.algorithm {
            jsonwebtoken::jwk::AlgorithmParameters::RSA(params) => {
                if header.alg != Algorithm::RS256 {
                    return Err(invalid("the DPoP proof's alg does not match its RSA jwk"));
                }
                let jkt = jwk_thumbprint(&params.n, &params.e);
                let key = DecodingKey::from_rsa_components(&params.n, &params.e)
                    .map_err(|_| invalid("the DPoP proof's jwk is not a usable RSA key"))?;
                (jkt, key)
            }
            jsonwebtoken::jwk::AlgorithmParameters::EllipticCurve(params) => {
                if header.alg != Algorithm::ES256 {
                    return Err(invalid("the DPoP proof's alg does not match its EC jwk"));
                }
                if params.curve != jsonwebtoken::jwk::EllipticCurve::P256 {
                    return Err(invalid("the DPoP proof's EC key is not P-256"));
                }
                let jkt = ec_jwk_thumbprint(&params.x, &params.y);
                let key = DecodingKey::from_ec_components(&params.x, &params.y)
                    .map_err(|_| invalid("the DPoP proof's jwk is not a usable EC key"))?;
                (jkt, key)
            }
            _ => {
                return Err(invalid(
                    "the DPoP proof's jwk is not an RSA or P-256 EC key",
                ))
            }
        };
        if jwk_contains_private_key(proof) {
            return Err(invalid("the DPoP proof's jwk contains a private key"));
        }
        // Check 6: the signature verifies with the embedded key.
        // A DPoP proof has no `exp` (it has `iat`), so the standard
        // exp/aud validation is off; the claims are checked by hand
        // below.
        let mut validation = Validation::new(header.alg);
        validation.validate_exp = false;
        validation.required_spec_claims = std::collections::HashSet::new();
        validation.validate_aud = false;
        let claims = decode::<Value>(proof, &key, &validation)
            .map_err(|_| invalid("the DPoP proof's signature does not verify"))?
            .claims;
        // Check 3: the required claims are present.
        let htm = claims
            .get("htm")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("the DPoP proof has no htm claim"))?;
        let htu = claims
            .get("htu")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("the DPoP proof has no htu claim"))?;
        let iat = claims
            .get("iat")
            .and_then(Value::as_i64)
            .ok_or_else(|| invalid("the DPoP proof has no iat claim"))?;
        let jti = claims
            .get("jti")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("the DPoP proof has no jti claim"))?;
        if jti.is_empty() || jti.len() > MAX_CREDENTIAL_LEN {
            return Err(invalid("the DPoP proof's jti is empty or too long"));
        }
        let ath = claims.get("ath").and_then(Value::as_str).map(str::to_owned);
        // Checks 8–9: the proof is for this request.
        if htm != method {
            return Err(invalid("the DPoP proof's htm does not match the request"));
        }
        if htu != url {
            return Err(invalid("the DPoP proof's htu does not match the request"));
        }
        // Check 11: the proof was created within the window.
        let now = now_unix();
        if iat < now - DPOP_IAT_PAST_SECONDS || iat > now + DPOP_IAT_FUTURE_SECONDS {
            return Err(invalid(
                "the DPoP proof's iat is outside the accepted window",
            ));
        }
        // Check 12: when a token is presented, the proof binds to it.
        if let Some(expected) = expected_ath {
            match ath.as_deref() {
                Some(ath) if ath == expected => {}
                _ => {
                    return Err(invalid(
                        "the DPoP proof's ath does not match the presented token",
                    ));
                }
            }
        }
        // DPoP-Nonce (RFC 9449 §4.3, draft-ietf-oauth-dpop): when
        // the proof carries a `nonce`, it must be one this server
        // issued and not yet used. A proof without a nonce is still
        // accepted — the server only demands a nonce after it sent
        // one (in a `DPoP-Nonce` header on an `invalid_dpop_proof`
        // or a 401).
        if let Some(nonce) = claims.get("nonce").and_then(Value::as_str) {
            self.claim_dpop_nonce(nonce).await?;
        }
        // Single use (§11.1): the `jti` must not have been seen
        // before. Only its hash is stored, for the window in which
        // the proof could still be accepted.
        self.claim_dpop_jti(jti, now).await?;
        Ok(DpopProof {
            jkt,
            jti: jti.to_owned(),
            iat,
            htm: htm.to_owned(),
            htu: htu.to_owned(),
            ath,
        })
    }

    /// Claim a DPoP proof's `jti` (RFC 9449 §11.1): record it so the
    /// proof cannot be replayed. Returns an error when the `jti` was
    /// already claimed and is still within its window. A failed
    /// insert is re-checked — a concurrent claim of the same `jti`
    /// is a replay, not a storage error — so the check is
    /// fail-closed.
    async fn claim_dpop_jti(&self, jti: &str, now: i64) -> Result<(), PassportError> {
        let id = hash_token(jti);
        let expires_at = now + DPOP_JTI_TTL_SECONDS;
        if let Some(seen) = laravel::db::table("oauth_dpop_jtis")
            .filter(laravel::db::col("id").eq(id.clone()))
            .first::<DpopJtiRow>()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        {
            if seen.expires_at > now {
                return Err(invalid("the DPoP proof was already used"));
            }
            // An expired entry: remove it so the fresh claim can be
            // inserted (the `id` is the primary key).
            laravel::db::query!(
                "DELETE FROM oauth_dpop_jtis WHERE id = {id} AND expires_at <= {now}"
            )
            .delete()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?;
        }
        match laravel::db::table("oauth_dpop_jtis")
            .insert(laravel::db::values! { id: id.clone(), expires_at: expires_at })
            .await
        {
            Ok(_) => Ok(()),
            Err(error) => {
                // A concurrent claim of the same `jti` fails the
                // insert on the primary key — that is a replay.
                let claimed = laravel::db::table("oauth_dpop_jtis")
                    .filter(laravel::db::col("id").eq(id))
                    .first::<DpopJtiRow>()
                    .await
                    .map_err(|error| PassportError::Storage(error.to_string()))?;
                if claimed.is_some() {
                    Err(invalid("the DPoP proof was already used"))
                } else {
                    Err(PassportError::Storage(error.to_string()))
                }
            }
        }
    }

    /// Validate the DPoP proof presented with a DPoP-bound token:
    /// the proof must be for this request (method and URL), its
    /// `ath` must be the hash of the token, and its key thumbprint
    /// must match the token's bound `cnf.jkt`. Call only when the
    /// token is DPoP-bound. Returns the validated proof, or a
    /// `PassportError`. Shared by the DPoP middleware and by
    /// UserInfo, which both reject a DPoP-bound token presented
    /// without a valid proof.
    pub(crate) async fn validate_dpop_for_token(
        &self,
        token: &str,
        bound_jkt: &str,
        proof: Option<&str>,
        method: &str,
        url: &str,
    ) -> Result<DpopProof, PassportError> {
        let Some(proof) = proof else {
            return Err(invalid("a DPoP proof is required"));
        };
        let expected_ath = dpop_hash(token);
        let validated = self
            .validate_dpop_proof(proof, method, url, Some(&expected_ath))
            .await?;
        if validated.jkt != bound_jkt {
            return Err(invalid(
                "the DPoP proof's key is not the key the token is bound to",
            ));
        }
        Ok(validated)
    }
}

/// Whether the proof's embedded JWK carries a private-key member
/// (RFC 9449 §4.3 check 7). The header is decoded from the JWT's
/// first segment and inspected as JSON, because the JWK type only
/// models the public members and would silently drop a `d`.
fn jwk_contains_private_key(proof: &str) -> bool {
    let Some(header_segment) = proof.split('.').next() else {
        return false;
    };
    let Ok(header_json) = URL_SAFE_NO_PAD.decode(header_segment) else {
        return false;
    };
    let Ok(header) = serde_json::from_slice::<Value>(&header_json) else {
        return false;
    };
    let Some(jwk) = header.get("jwk").and_then(Value::as_object) else {
        return false;
    };
    PRIVATE_JWK_MEMBERS
        .iter()
        .any(|member| jwk.contains_key(*member))
}
