//! Credential handling. Secrets live in wrappers whose `Debug`
//! never prints them, and signing happens here so drivers never
//! touch raw key material.

use std::fmt;

#[cfg(any(feature = "apns", feature = "webpush"))]
use crate::error::{PushError, Result};
#[cfg(any(feature = "apns", feature = "webpush"))]
use crate::target::{decode_base64url, encode_base64url};

/// A secret string: a service-account key, a provider token.
/// `Debug` and `Display` are redacted; the value is reachable only
/// through [`expose`](Secret::expose), which makes every use
/// greppable.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wrap a secret value.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret value. Do not log it, and do not put it in an
    /// error message.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Whether the secret is empty or whitespace.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Seconds since the Unix epoch, for JWT claims.
#[cfg(any(feature = "apns", feature = "webpush", feature = "fcm"))]
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// A P-256 private key for ES256 signing (APNs provider tokens,
/// VAPID). Parsed once at construction so a bad key fails then,
/// with the setting named, not on the first send.
#[cfg(any(feature = "apns", feature = "webpush"))]
pub(crate) struct EcPrivateKey {
    key_pair: ring::signature::EcdsaKeyPair,
    #[cfg(feature = "webpush")]
    public_key: Vec<u8>,
}

#[cfg(any(feature = "apns", feature = "webpush"))]
impl EcPrivateKey {
    /// Parse a key in the shapes providers hand out: PKCS#8 PEM
    /// (the APNs `.p8` file) or base64url PKCS#8 DER (what
    /// [`VapidKeys::generate`] returns). A raw 32-byte scalar is
    /// refused: it carries no public key, and deriving one is not
    /// something this package hand-rolls. `setting` names the
    /// configuration value in errors; the key itself never appears
    /// in one.
    pub(crate) fn parse(value: &str, setting: &str) -> Result<Self> {
        let der = decode_key_material(value).ok_or_else(|| {
            PushError::config(format!(
                "{setting} is not a readable P-256 private key (expected PKCS#8 PEM or base64url DER)"
            ))
        })?;
        let rng = ring::rand::SystemRandom::new();
        let key_pair = ring::signature::EcdsaKeyPair::from_pkcs8(
            &ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &der,
            &rng,
        )
        .map_err(|_| PushError::config(format!("{setting} is not a valid P-256 private key")))?;
        #[cfg(feature = "webpush")]
        let public_key = {
            use ring::signature::KeyPair;
            key_pair.public_key().as_ref().to_vec()
        };
        Ok(Self {
            key_pair,
            #[cfg(feature = "webpush")]
            public_key,
        })
    }

    /// Generate a fresh key pair, returning the private key as
    /// base64url PKCS#8 DER and the public key as the base64url
    /// uncompressed point browsers expect as the VAPID
    /// `applicationServerKey`.
    #[cfg(feature = "webpush")]
    pub(crate) fn generate() -> Result<(String, String)> {
        let rng = ring::rand::SystemRandom::new();
        let document = ring::signature::EcdsaKeyPair::generate_pkcs8(
            &ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &rng,
        )
        .map_err(|_| PushError::config("key generation failed: no system randomness"))?;
        let key = Self::parse(&encode_base64url(document.as_ref()), "generated key")?;
        Ok((
            encode_base64url(document.as_ref()),
            encode_base64url(&key.public_key),
        ))
    }

    /// The uncompressed public point, 65 bytes.
    #[cfg(feature = "webpush")]
    pub(crate) fn public_key_bytes(&self) -> &[u8] {
        &self.public_key
    }

    /// Sign a JWT: base64url header, claims, and the fixed-width
    /// ES256 signature, dot-joined.
    pub(crate) fn sign_jwt(
        &self,
        header: &serde_json::Value,
        claims: &serde_json::Value,
    ) -> String {
        let signing_input = format!(
            "{}.{}",
            encode_base64url(header.to_string().as_bytes()),
            encode_base64url(claims.to_string().as_bytes())
        );
        let rng = ring::rand::SystemRandom::new();
        let signature = self
            .key_pair
            .sign(&rng, signing_input.as_bytes())
            .expect("ES256 signing with a parsed key and system randomness");
        format!("{signing_input}.{}", encode_base64url(signature.as_ref()))
    }
}

/// Decode PEM armor or base64url DER into PKCS#8 DER.
#[cfg(any(feature = "apns", feature = "webpush"))]
fn decode_key_material(value: &str) -> Option<Vec<u8>> {
    let trimmed = value.trim();
    if trimmed.contains("-----BEGIN") {
        let body: String = trimmed
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect::<Vec<_>>()
            .join("");
        use base64::Engine;
        return base64::engine::general_purpose::STANDARD
            .decode(body.trim())
            .ok();
    }
    decode_base64url(trimmed)
}

/// A VAPID key pair for Web Push, generated or loaded.
///
/// Generate one pair per application and keep it stable: browsers
/// bind subscriptions to the public key, so rotating it
/// invalidates every existing subscription.
#[cfg(feature = "webpush")]
#[derive(Clone)]
pub struct VapidKeys {
    private_key: Secret,
    public_key: String,
}

#[cfg(feature = "webpush")]
impl fmt::Debug for VapidKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VapidKeys")
            .field("private_key", &"[redacted]")
            .field("public_key", &self.public_key)
            .finish()
    }
}

#[cfg(feature = "webpush")]
impl VapidKeys {
    /// Generate a fresh pair. Store the private key as a secret and
    /// ship the public key to the browser.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] when system randomness is
    /// unavailable.
    pub fn generate() -> Result<Self> {
        let (private_key, public_key) = EcPrivateKey::generate()?;
        Ok(Self {
            private_key: Secret::new(private_key),
            public_key,
        })
    }

    /// Load a pair from configuration. The private key may be
    /// PKCS#8 PEM or base64url DER. When
    /// `public_key` is empty it is derived from the private key;
    /// when given, it must match the derived key, so a mismatched
    /// pair fails here instead of at the push service.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] naming the setting that is
    /// wrong, without echoing key material.
    pub fn from_parts(
        private_key: impl Into<String>,
        public_key: impl Into<String>,
    ) -> Result<Self> {
        let private_key = private_key.into();
        let public_key = public_key.into();
        let parsed = EcPrivateKey::parse(&private_key, "PUSH_VAPID_PRIVATE_KEY")?;
        let derived = encode_base64url(parsed.public_key_bytes());
        if !public_key.trim().is_empty() && public_key.trim() != derived {
            return Err(PushError::config(
                "PUSH_VAPID_PUBLIC_KEY does not match PUSH_VAPID_PRIVATE_KEY",
            ));
        }
        Ok(Self {
            private_key: Secret::new(private_key),
            public_key: derived,
        })
    }

    /// The base64url public key: the browser's
    /// `applicationServerKey` and the `k=` value in the VAPID
    /// authorization header.
    #[must_use]
    pub fn public_key(&self) -> &str {
        &self.public_key
    }

    /// The private key, for storing a generated pair. Treat it as
    /// a credential.
    #[must_use]
    pub fn private_key(&self) -> &Secret {
        &self.private_key
    }
}
