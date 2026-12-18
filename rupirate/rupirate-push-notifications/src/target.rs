use serde::{Deserialize, Serialize};

use crate::error::{ProviderKind, PushError, Result};

/// A device token for FCM or APNs, validated on construction.
///
/// The token itself is a credential of sorts: anyone holding it can
/// target that device through your provider account. `Debug` shows
/// only its length, and error messages never contain it.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceToken(String);

impl std::fmt::Debug for DeviceToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DeviceToken([{} chars])", self.0.len())
    }
}

impl DeviceToken {
    /// Validate a token. FCM tokens are long opaque strings; APNs
    /// tokens are hex. Both are accepted here as printable ASCII
    /// without whitespace or URL-breaking characters, 16 to 4096
    /// characters; the provider remains the authority on whether
    /// the token is live.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for an empty, oversized, or
    /// malformed token. The token is not echoed in the error.
    pub fn new(token: impl Into<String>) -> Result<Self> {
        let token = token.into();
        let valid = (16..=4096).contains(&token.len())
            && token
                .chars()
                .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '<' | '>' | '\\'));
        if !valid {
            return Err(PushError::invalid(
                "the device token is malformed: expected 16 to 4096 printable characters without whitespace",
            ));
        }
        Ok(Self(token))
    }

    /// The token text, for storage and for the provider call. Do
    /// not log it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A short fingerprint for logs and dedupe keys: the first 12
    /// hex characters of the token's SHA-256. Not reversible, safe
    /// to print.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.0)
    }
}

/// A browser Web Push subscription, as `PushSubscription.toJSON()`
/// produces it: the push service endpoint plus the subscription's
/// public key and auth secret.
///
/// The endpoint is a URL your server will POST to, which makes it
/// a server-side request forgery vector when it comes from a
/// client. Construction validates it: `https` only, no
/// credentials, no private, loopback, link-local, or local-name
/// host. Hostnames are not resolved here, so a public name that
/// resolves to a private address is not caught; the Web Push
/// driver also accepts an allowed-hosts list for a stricter
/// policy. Redirects are never followed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPushSubscription {
    endpoint: String,
    p256dh: String,
    auth: String,
}

impl std::fmt::Debug for WebPushSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The endpoint path is a capability URL; show the origin
        // only, and never the keys.
        f.debug_struct("WebPushSubscription")
            .field("origin", &self.origin())
            .field("keys", &"[redacted]")
            .finish()
    }
}

impl WebPushSubscription {
    /// Build a subscription from its parts, validating each one.
    /// `p256dh` is the base64url uncompressed P-256 public key (65
    /// bytes), `auth` the base64url auth secret (16 bytes).
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] naming the part that failed,
    /// without echoing it.
    pub fn new(
        endpoint: impl Into<String>,
        p256dh: impl Into<String>,
        auth: impl Into<String>,
    ) -> Result<Self> {
        let subscription = Self {
            endpoint: endpoint.into(),
            p256dh: p256dh.into(),
            auth: auth.into(),
        };
        subscription.validate()?;
        Ok(subscription)
    }

    /// Parse the JSON a browser produces:
    /// `{"endpoint": "...", "keys": {"p256dh": "...", "auth": "..."}}`.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for malformed JSON or any part
    /// that fails validation.
    pub fn from_json(json: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Raw {
            endpoint: String,
            keys: Keys,
        }
        #[derive(Deserialize)]
        struct Keys {
            p256dh: String,
            auth: String,
        }
        if json.len() > 8192 {
            return Err(PushError::invalid("the subscription JSON is too large"));
        }
        let raw: Raw = serde_json::from_str(json)
            .map_err(|_| PushError::invalid("the subscription JSON is malformed"))?;
        Self::new(raw.endpoint, raw.keys.p256dh, raw.keys.auth)
    }

    /// Re-validate a subscription that came from storage, where it
    /// may have been written before validation existed or edited by
    /// hand. Drivers call this before every send.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] naming the part that failed.
    pub fn validate(&self) -> Result<()> {
        validate_endpoint(&self.endpoint)?;
        let key = decode_base64url(&self.p256dh).ok_or_else(|| {
            PushError::invalid("the subscription p256dh key is not valid base64url")
        })?;
        if key.len() != 65 || key.first() != Some(&0x04) {
            return Err(PushError::invalid(
                "the subscription p256dh key must be a 65 byte uncompressed P-256 point",
            ));
        }
        let auth = decode_base64url(&self.auth).ok_or_else(|| {
            PushError::invalid("the subscription auth secret is not valid base64url")
        })?;
        if !(16..=64).contains(&auth.len()) {
            return Err(PushError::invalid(
                "the subscription auth secret must be 16 to 64 bytes",
            ));
        }
        Ok(())
    }

    /// The push service endpoint. Treat the full URL as a
    /// capability: do not log it.
    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The endpoint origin, `https://host`, which is also the VAPID
    /// audience.
    #[must_use]
    pub fn origin(&self) -> String {
        let rest = self.endpoint.strip_prefix("https://").unwrap_or("");
        let authority = rest.split(['/', '?']).next().unwrap_or("");
        format!("https://{authority}")
    }

    /// The host part of the endpoint, for allowed-hosts checks.
    #[must_use]
    pub fn host(&self) -> String {
        let rest = self.endpoint.strip_prefix("https://").unwrap_or("");
        let authority = rest.split(['/', '?']).next().unwrap_or("");
        if let Some(bracketed) = authority.strip_prefix('[') {
            bracketed.split(']').next().unwrap_or("").to_string()
        } else {
            authority
                .split(':')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        }
    }

    /// The base64url public key, for storage.
    #[must_use]
    pub fn p256dh(&self) -> &str {
        &self.p256dh
    }

    /// The base64url auth secret, for storage. It is a secret: it
    /// authenticates payload encryption for this subscription.
    #[must_use]
    pub fn auth(&self) -> &str {
        &self.auth
    }

    /// A short fingerprint for logs and dedupe keys, from the
    /// endpoint. Safe to print.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.endpoint)
    }

    #[cfg(feature = "webpush")]
    pub(crate) fn public_key_bytes(&self) -> Vec<u8> {
        decode_base64url(&self.p256dh).unwrap_or_default()
    }

    #[cfg(feature = "webpush")]
    pub(crate) fn auth_bytes(&self) -> Vec<u8> {
        decode_base64url(&self.auth).unwrap_or_default()
    }
}

/// Where one push message goes. The provider is part of the
/// target, so a message can never be sent to the wrong service by
/// mixing up token lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "provider", rename_all = "lowercase")]
pub enum PushTarget {
    /// An FCM registration token.
    Fcm {
        /// The device token.
        token: DeviceToken,
    },
    /// An APNs device token.
    Apns {
        /// The device token.
        token: DeviceToken,
    },
    /// A browser Web Push subscription.
    #[serde(rename = "webpush")]
    WebPush {
        /// The subscription.
        subscription: WebPushSubscription,
    },
}

impl PushTarget {
    /// An FCM target from a registration token.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for a malformed token.
    pub fn fcm(token: impl Into<String>) -> Result<Self> {
        Ok(Self::Fcm {
            token: DeviceToken::new(token)?,
        })
    }

    /// An APNs target from a device token.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for a malformed token.
    pub fn apns(token: impl Into<String>) -> Result<Self> {
        Ok(Self::Apns {
            token: DeviceToken::new(token)?,
        })
    }

    /// A Web Push target from a subscription.
    #[must_use]
    pub fn webpush(subscription: WebPushSubscription) -> Self {
        Self::WebPush { subscription }
    }

    /// Which provider delivers to this target.
    #[must_use]
    pub fn provider(&self) -> ProviderKind {
        match self {
            Self::Fcm { .. } => ProviderKind::Fcm,
            Self::Apns { .. } => ProviderKind::Apns,
            Self::WebPush { .. } => ProviderKind::WebPush,
        }
    }

    /// A stable identity for dedupe and pruning: provider plus
    /// fingerprint. Safe to log and to use as a store key.
    #[must_use]
    pub fn identity(&self) -> String {
        let fingerprint = match self {
            Self::Fcm { token } | Self::Apns { token } => token.fingerprint(),
            Self::WebPush { subscription } => subscription.fingerprint(),
        };
        format!("{}:{fingerprint}", self.provider().name())
    }

    /// Re-validate a target that came from storage or a queued job
    /// payload. Drivers call this before every send.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] for a malformed token or
    /// subscription.
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Fcm { token } | Self::Apns { token } => {
                DeviceToken::new(token.as_str()).map(|_| ())
            }
            Self::WebPush { subscription } => subscription.validate(),
        }
    }
}

/// The route a notifiable receives push on: its targets, and
/// optionally the owner id the subscription registry knows it by,
/// so dead targets can be pruned after a send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRoute {
    owner: Option<String>,
    targets: Vec<PushTarget>,
}

/// The most targets one route or one send carries.
pub const MAX_TARGETS: usize = 1000;

impl PushRoute {
    /// A route from a list of targets.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] when there are no targets or
    /// more than [`MAX_TARGETS`].
    pub fn new(targets: Vec<PushTarget>) -> Result<Self> {
        if targets.is_empty() {
            return Err(PushError::invalid("a push route needs at least one target"));
        }
        if targets.len() > MAX_TARGETS {
            return Err(PushError::invalid(format!(
                "a push route carries at most {MAX_TARGETS} targets"
            )));
        }
        Ok(Self {
            owner: None,
            targets,
        })
    }

    /// Name the owner the subscription registry stores these
    /// targets under, so the channel can prune dead ones.
    #[must_use]
    pub fn owner(mut self, owner: impl Into<String>) -> Self {
        self.owner = Some(owner.into());
        self
    }

    /// The owner id, when set.
    #[must_use]
    pub fn owner_id(&self) -> Option<&str> {
        self.owner.as_deref()
    }

    /// The targets.
    #[must_use]
    pub fn targets(&self) -> &[PushTarget] {
        &self.targets
    }
}

impl From<PushTarget> for PushRoute {
    fn from(target: PushTarget) -> Self {
        Self {
            owner: None,
            targets: vec![target],
        }
    }
}

/// Refuse anything but a plain public `https` endpoint: no other
/// scheme, no credentials, no fragment, and no private, loopback,
/// link-local, or local-name host.
pub(crate) fn validate_endpoint(endpoint: &str) -> Result<()> {
    let refuse =
        |why: &str| PushError::invalid(format!("the subscription endpoint is refused: {why}"));
    if endpoint.len() > 2048 {
        return Err(refuse("it is too long"));
    }
    if endpoint.chars().any(|c| c.is_control() || c == ' ') {
        return Err(refuse("it contains spaces or control characters"));
    }
    let Some(rest) = endpoint.strip_prefix("https://") else {
        return Err(refuse("only https endpoints are accepted"));
    };
    if rest.contains('#') {
        return Err(refuse("it must not carry a fragment"));
    }
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() {
        return Err(refuse("it has no host"));
    }
    if authority.contains('@') {
        return Err(refuse("it must not carry credentials"));
    }
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err(refuse("it has no host"));
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        let blocked = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_private()
                    || v4.is_loopback()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_documentation()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_unique_local()
                    || v6.is_unicast_link_local()
            }
        };
        if blocked {
            return Err(refuse("the host is a private or local address"));
        }
        return Ok(());
    }
    let lower = host.to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".home.arpa")
        || !lower.contains('.')
    {
        return Err(refuse("the host is a local name"));
    }
    if !lower
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err(refuse("the host contains invalid characters"));
    }
    Ok(())
}

pub(crate) fn decode_base64url(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let trimmed = text.trim_end_matches('=');
    engine.decode(trimmed).ok()
}

#[cfg(any(feature = "fcm", feature = "apns", feature = "webpush"))]
pub(crate) fn encode_base64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// First 12 hex characters of SHA-256. Used only for fingerprints
/// and dedupe identities, never for security decisions.
fn fingerprint(text: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(text.as_bytes());
    digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_fingerprint_matches_known_vector() {
        // SHA-256("abc") starts ba7816bf8f01.
        assert_eq!(fingerprint("abc"), "ba7816bf8f01");
        assert_eq!(fingerprint(""), "e3b0c44298fc");
    }
}
