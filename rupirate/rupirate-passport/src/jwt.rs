//! RS256 JWT signing and verification for the passport server.
//!
//! One RSA-2048 key signs ID tokens (OIDC) and, when
//! `access_token_format` is `jwt`, JWT access tokens. The key comes
//! from config (`jwt_private_key_pem` / `jwt_public_key_pem`) or,
//! when none is configured, an ephemeral keypair generated on first
//! use — the ephemeral key changes on every restart, so production
//! must set a key. The public key is published as a JWKS at
//! `/.well-known/jwks.json`, and the `kid` is the RFC 7638 JWK
//! thumbprint, so a later key rotation is just a new `kid`.
//!
//! The keypair is generated lazily (on first use, not in
//! `Passport::new`): RSA-2048 generation costs ~100ms, and an app
//! that never mints a JWT should not pay it at startup — nor should
//! every test application. The effect is the same: the key exists
//! before the first signature, and the warning is logged when it is
//! generated.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::traits::PublicKeyParts;
use rsa::{PrivateKey, PublicKey};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::passport::PassportError;

/// The signing keypair: PEM-encoded private and public keys, the `kid`
/// (the RFC 7638 JWK thumbprint), and the JWK's `n` and `e`
/// (base64url, no padding).
pub(crate) struct JwtKeys {
    /// PKCS#8 PEM of the private key (what `EncodingKey` signs with).
    pub private_pem: String,
    /// SubjectPublicKeyInfo PEM of the public key (what `DecodingKey`
    /// verifies with, and what the JWKS publishes).
    pub public_pem: String,
    /// The `kid`: the RFC 7638 thumbprint of the public JWK.
    pub kid: String,
    /// The RSA modulus, base64url.
    pub n: String,
    /// The RSA exponent, base64url.
    pub e: String,
}

impl JwtKeys {
    /// Build from a parsed public key: derive `n`, `e`, the `kid`,
    /// and the public PEM. The private PEM is filled in by the caller
    /// (empty for a verification-only keypair, which never signs).
    fn from_public_key(public: &PublicKey, private_pem: String) -> Result<Self, PassportError> {
        let n = URL_SAFE_NO_PAD.encode(public.n_bytes());
        let e = URL_SAFE_NO_PAD.encode(public.e_bytes());
        let public_pem = public
            .to_public_key_pem(rsa::pkcs8::LineEnding::LF)
            .map_err(|error| PassportError::Storage(format!("cannot encode public key: {error}")))?
            .to_string();
        Ok(Self {
            private_pem,
            public_pem,
            kid: jwk_thumbprint(&n, &e),
            n,
            e,
        })
    }
}

/// Generate a fresh RSA-2048 keypair. `rsa` 0.10 key generation
/// takes a `rand_core` 0.10 `TryCryptoRng`; `getrandom`'s `SysRng`
/// (the `sys_rng` feature) is exactly that, backed by the OS RNG —
/// no separate `rand` dependency is needed for this.
pub(crate) fn generate_keypair() -> Result<JwtKeys, PassportError> {
    let private = PrivateKey::new(&mut getrandom::SysRng, 2048)
        .map_err(|error| PassportError::Storage(format!("cannot generate RSA key: {error}")))?;
    let private_pem = private
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .map_err(|error| PassportError::Storage(format!("cannot encode private key: {error}")))?
        .to_string();
    JwtKeys::from_public_key(&PublicKey::from(&private), private_pem)
}

/// Load a keypair from configured PEMs. The private key must be a
/// PKCS#8 (or PKCS#1) PEM; the public key a SubjectPublicKeyInfo PEM.
/// When only a private key is given, the public key is derived from
/// it; when only a public key is given, the keypair verifies but
/// cannot sign.
pub(crate) fn load_keypair(private_pem: &str, public_pem: &str) -> Result<JwtKeys, PassportError> {
    if !private_pem.is_empty() {
        // PKCS#8 first (what `openssl genpkey` and the key
        // generation in this crate produce), then PKCS#1 (what
        // `openssl genrsa` produces and what older deployments
        // already have configured).
        let private = PrivateKey::from_pkcs8_pem(private_pem)
            .or_else(|_| PrivateKey::from_pkcs1_pem(private_pem))
            .map_err(|error| {
                PassportError::Storage(format!(
                    "jwt_private_key_pem is not a valid PKCS#8 or PKCS#1 PEM: {error}"
                ))
            })?;
        return JwtKeys::from_public_key(&PublicKey::from(&private), private_pem.to_owned());
    }
    if !public_pem.is_empty() {
        let public = PublicKey::from_public_key_pem(public_pem).map_err(|error| {
            PassportError::Storage(format!("jwt_public_key_pem is not a valid PEM: {error}"))
        })?;
        return JwtKeys::from_public_key(&public, String::new());
    }
    Err(PassportError::Storage("no JWT key configured".to_string()))
}

/// Load a verification-only keypair from a public-key PEM: it
/// verifies tokens signed with it, but can never sign (its private
/// PEM is empty). Used for the additional public keys a rotation
/// keeps around.
pub(crate) fn load_public_key(public_pem: &str) -> Result<JwtKeys, PassportError> {
    load_keypair("", public_pem)
}

/// Parse the additional-public-keys config value into keypairs: a
/// JSON array of PEM strings, or PEM blocks concatenated with
/// newlines. An unparseable block is skipped with a warning — one
/// bad key must not take the whole JWKS down — and an empty value
/// parses to no keys.
pub(crate) fn parse_additional_public_keys(value: &str) -> Vec<JwtKeys> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut pems: Vec<String> = Vec::new();
    if trimmed.starts_with('[') {
        if let Ok(parsed) = serde_json::from_str::<Vec<String>>(trimmed) {
            pems = parsed;
        } else {
            log::warn!(
                "passport: jwt_additional_public_keys_pem is not a valid JSON array — ignoring it"
            );
            return Vec::new();
        }
    } else {
        // Split concatenated PEM blocks on the BEGIN marker.
        for block in trimmed.split("-----BEGIN PUBLIC KEY-----") {
            let block = block.trim();
            if block.is_empty() {
                continue;
            }
            let Some(body) = block.strip_suffix("-----END PUBLIC KEY-----") else {
                log::warn!(
                    "passport: skipping a malformed public key block in jwt_additional_public_keys_pem"
                );
                continue;
            };
            pems.push(format!(
                "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
                body.trim()
            ));
        }
    }
    let mut keys = Vec::new();
    for pem in pems {
        match load_public_key(&pem) {
            Ok(key) => keys.push(key),
            Err(error) => {
                log::warn!("passport: skipping an unusable additional public key: {error}")
            }
        }
    }
    keys
}

/// The RFC 7638 thumbprint of an RSA JWK: base64url(SHA-256 of the
/// canonical `{"e":"...","kty":"RSA","n":"..."}` JSON, members in
/// lexicographic order, no whitespace). Used as the `kid` and, for
/// DPoP, as the `cnf.jkt` binding.
pub(crate) fn jwk_thumbprint(n: &str, e: &str) -> String {
    let canonical = format!("{{\"e\":\"{e}\",\"kty\":\"RSA\",\"n\":\"{n}\"}}");
    URL_SAFE_NO_PAD.encode(Sha256::digest(canonical.as_bytes()))
}

/// The RFC 7638 thumbprint of a P-256 EC JWK: base64url(SHA-256
/// of the canonical `{"crv":"P-256","kty":"EC","x":"...","y":"..."}`
/// JSON, members in lexicographic order, no whitespace). Used as
/// the `cnf.jkt` binding for ES256 DPoP proofs.
pub(crate) fn ec_jwk_thumbprint(x: &str, y: &str) -> String {
    let canonical = format!("{{\"crv\":\"P-256\",\"kty\":\"EC\",\"x\":\"{x}\",\"y\":\"{y}\"}}");
    URL_SAFE_NO_PAD.encode(Sha256::digest(canonical.as_bytes()))
}

/// The public key as a JWK (JSON Web Key), for the JWKS document.
pub(crate) fn jwk_json(keys: &JwtKeys) -> serde_json::Value {
    serde_json::json!({
        "kty": "RSA",
        "use": "sig",
        "kid": keys.kid,
        "n": keys.n,
        "e": keys.e,
    })
}

/// Sign `claims` as an RS256 JWT, with the key's `kid` in the header.
pub(crate) fn sign_jwt<T: Serialize>(keys: &JwtKeys, claims: &T) -> Result<String, PassportError> {
    if keys.private_pem.is_empty() {
        return Err(PassportError::Storage(
            "cannot sign a JWT: only a public key is configured".to_string(),
        ));
    }
    let encoding = EncodingKey::from_rsa_pem(keys.private_pem.as_bytes())
        .map_err(|error| PassportError::Storage(format!("cannot load signing key: {error}")))?;
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(keys.kid.clone());
    jsonwebtoken::encode(&header, claims, &encoding)
        .map_err(|error| PassportError::Storage(format!("cannot sign JWT: {error}")))
}

/// Verify an RS256 JWT's signature and expiry, and its `iss` when
/// `issuer` is given. Returns the decoded claims. The caller checks
/// `aud` (and `sub`) itself — the expected audience depends on the
/// flow (the client id for an ID token, anything for a DPoP proof).
/// When `issuer` is given, `iss` is required: `jsonwebtoken` only
/// checks `iss` when the token carries one, so a token with no `iss`
/// would otherwise pass. Callers that verify tokens without an
/// issuer (DPoP proofs) pass `None` and check nothing here.
pub(crate) fn verify_jwt<T: DeserializeOwned>(
    keys: &JwtKeys,
    token: &str,
    issuer: Option<&str>,
) -> Result<T, PassportError> {
    let decoding = DecodingKey::from_rsa_pem(keys.public_pem.as_bytes()).map_err(|error| {
        PassportError::Storage(format!("cannot load verification key: {error}"))
    })?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.validate_aud = false;
    if let Some(issuer) = issuer {
        validation.set_issuer(&[issuer]);
        validation.required_spec_claims.insert("iss".to_owned());
    }
    jsonwebtoken::decode::<T>(token, &decoding, &validation)
        .map(|data| data.claims)
        .map_err(|error| PassportError::InvalidGrant(format!("invalid JWT: {error}")))
}
