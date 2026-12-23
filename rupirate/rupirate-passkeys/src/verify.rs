//! The WebAuthn verification steps, shared by both ceremonies.
//!
//! Everything here treats the browser response as hostile: sizes are
//! capped before decoding, parsing is strict about structure and
//! trailing bytes, and every check fails closed with a reason code
//! for logs. Signature verification itself is ring's; no primitive
//! is implemented here.

use ring::digest::{digest, SHA256};
use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1, ED25519};
use serde::Deserialize;
use subtle::ConstantTimeEq;

use crate::cbor::{self, Value};
use crate::config::{RelyingParty, UserVerification};
use crate::credential::{Algorithm, KNOWN_TRANSPORTS};
use crate::encoding;
use crate::error::PasskeyError;

pub(crate) const MAX_CREDENTIAL_ID_BYTES: usize = 1023;
const MAX_CLIENT_DATA_BYTES: usize = 8 * 1024;
const MAX_AUTH_DATA_BYTES: usize = 16 * 1024;
const MAX_SIGNATURE_BYTES: usize = 1024;

fn failed(reason: &'static str) -> PasskeyError {
    PasskeyError::VerificationFailed(reason)
}

/// Refuse an oversized response document before it is cloned and
/// deserialized. A real response is a few kilobytes (the largest
/// field, the attestation object, is capped at 64 KiB before
/// base64); the serialized size is counted without allocating a
/// copy.
pub(crate) fn check_response_size(response: &serde_json::Value) -> Result<(), PasskeyError> {
    struct Counter(usize);
    impl std::io::Write for Counter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(buf.len());
            if self.0 > 128 * 1024 {
                return Err(std::io::Error::other("response too large"));
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, response).map_err(|_| failed("response_too_large"))?;
    Ok(())
}

/// The browser's `PublicKeyCredential` JSON, registration flavour.
#[derive(Debug, Deserialize)]
pub(crate) struct RegistrationResponse {
    pub(crate) id: String,
    #[serde(rename = "rawId", default)]
    pub(crate) raw_id: Option<String>,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) response: RegistrationBody,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RegistrationBody {
    #[serde(rename = "clientDataJSON")]
    pub(crate) client_data_json: String,
    #[serde(rename = "attestationObject")]
    pub(crate) attestation_object: String,
    #[serde(default)]
    pub(crate) transports: Option<Vec<String>>,
}

/// The browser's `PublicKeyCredential` JSON, authentication flavour.
#[derive(Debug, Deserialize)]
pub(crate) struct AuthenticationResponse {
    pub(crate) id: String,
    #[serde(rename = "rawId", default)]
    pub(crate) raw_id: Option<String>,
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) response: AuthenticationBody,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AuthenticationBody {
    #[serde(rename = "clientDataJSON")]
    pub(crate) client_data_json: String,
    #[serde(rename = "authenticatorData")]
    pub(crate) authenticator_data: String,
    pub(crate) signature: String,
    #[serde(rename = "userHandle", default)]
    pub(crate) user_handle: Option<String>,
}

/// Checks shared by both response shapes: type, ID spelling, and
/// that `rawId`, when present, is the same credential as `id`.
pub(crate) fn checked_credential_id(
    id: &str,
    raw_id: Option<&str>,
    kind: &str,
) -> Result<Vec<u8>, PasskeyError> {
    if kind != "public-key" {
        return Err(failed("credential_type"));
    }
    if let Some(raw_id) = raw_id {
        if raw_id != id {
            return Err(failed("credential_id_mismatch"));
        }
    }
    match encoding::decode(id, MAX_CREDENTIAL_ID_BYTES) {
        Some(bytes) if !bytes.is_empty() => Ok(bytes),
        _ => Err(failed("credential_id_encoding")),
    }
}

#[derive(Debug, Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(rename = "crossOrigin", default)]
    cross_origin: Option<bool>,
}

/// Verify `clientDataJSON` against the ceremony: type, the exact
/// single-use challenge, an allowed origin, and no cross-origin
/// embedding. Returns the raw bytes for hashing.
pub(crate) fn verify_client_data(
    encoded: &str,
    expected_type: &str,
    expected_challenge: &[u8],
    rp: &RelyingParty,
) -> Result<Vec<u8>, PasskeyError> {
    let raw = encoding::decode(encoded, MAX_CLIENT_DATA_BYTES)
        .ok_or_else(|| failed("client_data_encoding"))?;
    let data: ClientData = serde_json::from_slice(&raw).map_err(|_| failed("client_data_json"))?;
    if data.kind != expected_type {
        return Err(failed("client_data_type"));
    }
    let challenge =
        encoding::decode(&data.challenge, 64).ok_or_else(|| failed("challenge_encoding"))?;
    if challenge.len() != expected_challenge.len()
        || !bool::from(challenge.ct_eq(expected_challenge))
    {
        return Err(failed("challenge_mismatch"));
    }
    if data.cross_origin == Some(true) {
        return Err(failed("cross_origin"));
    }
    if !rp.origins.iter().any(|origin| origin == &data.origin) {
        return Err(failed("origin_mismatch"));
    }
    Ok(raw)
}

/// Parsed authenticator data.
pub(crate) struct AuthData {
    pub(crate) user_verified: bool,
    pub(crate) backup_eligible: bool,
    pub(crate) backup_state: bool,
    pub(crate) sign_count: u32,
    /// Attested credential data, registration only.
    pub(crate) attested: Option<AttestedCredential>,
}

pub(crate) struct AttestedCredential {
    pub(crate) credential_id: Vec<u8>,
    pub(crate) algorithm: Algorithm,
    pub(crate) public_key: Vec<u8>,
}

const FLAG_UP: u8 = 0x01;
const FLAG_UV: u8 = 0x04;
const FLAG_BE: u8 = 0x08;
const FLAG_BS: u8 = 0x10;
const FLAG_AT: u8 = 0x40;
const FLAG_ED: u8 = 0x80;
const KNOWN_FLAGS: u8 = FLAG_UP | FLAG_UV | FLAG_BE | FLAG_BS | FLAG_AT | FLAG_ED;

/// Parse and check authenticator data: RP ID hash, flags, counter,
/// and (for registration) the attested credential. Extensions are
/// skipped as one bounded CBOR item; anything trailing is refused.
pub(crate) fn parse_auth_data(
    raw: &[u8],
    rp: &RelyingParty,
    expect_attested: bool,
) -> Result<AuthData, PasskeyError> {
    if raw.len() < 37 || raw.len() > MAX_AUTH_DATA_BYTES {
        return Err(failed("auth_data_length"));
    }
    let expected_hash = digest(&SHA256, rp.rp_id.as_bytes());
    if !bool::from(raw[..32].ct_eq(expected_hash.as_ref())) {
        return Err(failed("rp_id_hash_mismatch"));
    }
    let flags = raw[32];
    if flags & !KNOWN_FLAGS != 0 {
        return Err(failed("auth_data_reserved_flags"));
    }
    let user_present = flags & FLAG_UP != 0;
    let user_verified = flags & FLAG_UV != 0;
    let backup_eligible = flags & FLAG_BE != 0;
    let backup_state = flags & FLAG_BS != 0;
    if !user_present {
        return Err(failed("user_presence_missing"));
    }
    if rp.user_verification == UserVerification::Required && !user_verified {
        return Err(failed("user_verification_missing"));
    }
    if backup_state && !backup_eligible {
        return Err(failed("backup_flags_inconsistent"));
    }
    let sign_count = u32::from_be_bytes([raw[33], raw[34], raw[35], raw[36]]);
    let mut rest = &raw[37..];
    let has_attested = flags & FLAG_AT != 0;
    if has_attested != expect_attested {
        return Err(failed("attested_credential_data_presence"));
    }
    let attested = if has_attested {
        // AAGUID (16), credential ID length (2), credential ID,
        // then the COSE public key.
        if rest.len() < 18 {
            return Err(failed("attested_credential_data_length"));
        }
        let id_len = usize::from(u16::from_be_bytes([rest[16], rest[17]]));
        if id_len == 0 || id_len > MAX_CREDENTIAL_ID_BYTES {
            return Err(failed("credential_id_length"));
        }
        let after_id = 18usize
            .checked_add(id_len)
            .ok_or_else(|| failed("attested_credential_data_length"))?;
        if rest.len() < after_id {
            return Err(failed("attested_credential_data_length"));
        }
        let credential_id = rest[18..after_id].to_vec();
        let (cose, consumed) =
            cbor::decode_prefix(&rest[after_id..]).ok_or_else(|| failed("cose_key_cbor"))?;
        let (algorithm, public_key) = parse_cose_key(&cose)?;
        rest = &rest[after_id + consumed..];
        Some(AttestedCredential {
            credential_id,
            algorithm,
            public_key,
        })
    } else {
        None
    };
    if flags & FLAG_ED != 0 {
        // One extensions map, then nothing.
        let (extensions, consumed) =
            cbor::decode_prefix(rest).ok_or_else(|| failed("extensions_cbor"))?;
        if extensions.as_map().is_none() || consumed != rest.len() {
            return Err(failed("extensions_shape"));
        }
    } else if !rest.is_empty() {
        return Err(failed("auth_data_trailing_bytes"));
    }
    Ok(AuthData {
        user_verified,
        backup_eligible,
        backup_state,
        sign_count,
        attested,
    })
}

/// The P-256 field prime, for refusing coordinates outside the field
/// before the key is ever stored. Point-on-curve is enforced by
/// ring at verification time; an off-curve point can be registered
/// only against the registrant's own account and can never produce
/// a verifying signature.
const P256_PRIME: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
];

fn parse_cose_key(cose: &Value) -> Result<(Algorithm, Vec<u8>), PasskeyError> {
    let entries = cose.as_map().ok_or_else(|| failed("cose_key_shape"))?;
    // Only the labels a credential public key carries: kty (1),
    // kid (2), alg (3), crv (-1), x (-2), y (-3).
    for (key, _) in entries {
        match key.as_int() {
            Some(1 | 2 | 3 | -1 | -2 | -3) => {}
            _ => return Err(failed("cose_key_labels")),
        }
    }
    if let Some(kid) = cose.get_int(2) {
        match kid.as_bytes() {
            Some(bytes) if bytes.len() <= 64 => {}
            _ => return Err(failed("cose_key_kid")),
        }
    }
    let kty = cose.get_int(1).and_then(Value::as_int);
    let alg = cose.get_int(3).and_then(Value::as_int);
    let crv = cose.get_int(-1).and_then(Value::as_int);
    let x = cose.get_int(-2).and_then(Value::as_bytes);
    match (kty, alg, crv, x) {
        (Some(2), Some(-7), Some(1), Some(x)) => {
            let y = cose
                .get_int(-3)
                .and_then(Value::as_bytes)
                .ok_or_else(|| failed("cose_key_coordinates"))?;
            if x.len() != 32 || y.len() != 32 || x >= &P256_PRIME[..] || y >= &P256_PRIME[..] {
                return Err(failed("cose_key_coordinates"));
            }
            let mut public_key = Vec::with_capacity(65);
            public_key.push(0x04);
            public_key.extend_from_slice(x);
            public_key.extend_from_slice(y);
            Ok((Algorithm::Es256, public_key))
        }
        (Some(1), Some(-8), Some(6), Some(x)) => {
            if x.len() != 32 || cose.get_int(-3).is_some() {
                return Err(failed("cose_key_coordinates"));
            }
            Ok((Algorithm::EdDsa, x.to_vec()))
        }
        (Some(_), Some(alg), _, _) if alg != -7 && alg != -8 => {
            Err(PasskeyError::UnsupportedAlgorithm)
        }
        _ => Err(failed("cose_key_shape")),
    }
}

/// Parse the attestation object. Only format `none` with an empty
/// attestation statement is accepted, which is what requesting
/// `attestation: "none"` produces; anything claiming an attestation
/// this package cannot verify is refused rather than trusted.
pub(crate) fn parse_attestation_object(encoded: &str) -> Result<Vec<u8>, PasskeyError> {
    let raw = encoding::decode(encoded, cbor::MAX_CBOR_BYTES)
        .ok_or_else(|| failed("attestation_encoding"))?;
    let object = cbor::decode(&raw).ok_or_else(|| failed("attestation_cbor"))?;
    let entries = object.as_map().ok_or_else(|| failed("attestation_shape"))?;
    if entries.len() != 3 {
        return Err(failed("attestation_shape"));
    }
    let fmt = object
        .get_text("fmt")
        .and_then(Value::as_text)
        .ok_or_else(|| failed("attestation_format"))?;
    if fmt != "none" {
        return Err(failed("attestation_format_unsupported"));
    }
    match object.get_text("attStmt") {
        Some(Value::Map(statement)) if statement.is_empty() => {}
        _ => return Err(failed("attestation_statement")),
    }
    let auth_data = object
        .get_text("authData")
        .and_then(Value::as_bytes)
        .ok_or_else(|| failed("attestation_auth_data"))?;
    Ok(auth_data.to_vec())
}

/// Verify an assertion signature over
/// `authenticatorData || SHA-256(clientDataJSON)`.
pub(crate) fn verify_signature(
    algorithm: Algorithm,
    public_key: &[u8],
    auth_data: &[u8],
    client_data: &[u8],
    signature_encoded: &str,
) -> Result<(), PasskeyError> {
    let signature = encoding::decode(signature_encoded, MAX_SIGNATURE_BYTES)
        .ok_or_else(|| failed("signature_encoding"))?;
    let client_hash = digest(&SHA256, client_data);
    let mut message = Vec::with_capacity(auth_data.len() + client_hash.as_ref().len());
    message.extend_from_slice(auth_data);
    message.extend_from_slice(client_hash.as_ref());
    let key = match algorithm {
        Algorithm::Es256 => UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, public_key),
        Algorithm::EdDsa => UnparsedPublicKey::new(&ED25519, public_key),
    };
    key.verify(&message, &signature)
        .map_err(|_| failed("signature_invalid"))
}

/// Clean the transports an authenticator reported: known values
/// only, deduplicated, capped. Unknown values are dropped rather
/// than stored, because transports are hints, not security data.
pub(crate) fn clean_transports(reported: Option<Vec<String>>) -> Vec<String> {
    let mut cleaned: Vec<String> = Vec::new();
    for transport in reported.unwrap_or_default().into_iter().take(64) {
        if KNOWN_TRANSPORTS.contains(&transport.as_str()) && !cleaned.contains(&transport) {
            cleaned.push(transport);
        }
    }
    cleaned
}
