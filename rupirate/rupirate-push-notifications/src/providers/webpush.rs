//! Web Push with VAPID (RFC 8292) and encrypted payloads
//! (RFC 8291, `aes128gcm` content encoding).
//!
//! The subscription endpoint is the one URL in this package that
//! comes from a client, so it is validated as an SSRF surface
//! before every send: `https` only, no credentials, no private or
//! local host, redirects never followed, and an optional
//! allowed-hosts list for applications that only accept the known
//! browser push services.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::{DeliveryReceipt, PushProvider};
use crate::error::{ProviderKind, PushError, Result};
use crate::message::{Priority, PushMessage};
use crate::secret::{unix_now, EcPrivateKey, VapidKeys};
use crate::target::{PushTarget, WebPushSubscription};
use crate::transport::{FrameworkTransport, ProviderCall, PushTransport};

/// The largest plaintext payload: push services must accept a 4096
/// byte body, and the `aes128gcm` header, tag, and delimiter take
/// 103 of those bytes.
pub const MAX_WEBPUSH_PLAINTEXT_BYTES: usize = 3993;

/// The Web Push driver.
pub struct WebPushProvider {
    keys: VapidKeys,
    signing_key: EcPrivateKey,
    subject: String,
    allowed_hosts: Vec<String>,
    transport: Arc<dyn PushTransport>,
    timeout: Duration,
}

impl std::fmt::Debug for WebPushProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebPushProvider")
            .field("public_key", &self.keys.public_key())
            .field("subject", &self.subject)
            .field("private_key", &"[redacted]")
            .finish()
    }
}

impl WebPushProvider {
    /// Build the driver from a VAPID key pair and a subject: a
    /// `mailto:` address or an `https:` URL the push service can
    /// contact about your traffic. Push services refuse VAPID
    /// tokens without one.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] for a malformed subject or key.
    pub fn new(keys: VapidKeys, subject: impl Into<String>) -> Result<Self> {
        let subject = subject.into();
        let valid_subject = (subject.starts_with("mailto:")
            && subject.len() > "mailto:".len()
            && subject.contains('@'))
            || subject.starts_with("https://");
        if !valid_subject
            || subject.len() > 512
            || subject.chars().any(|c| c.is_control() || c == ' ')
        {
            return Err(PushError::config(
                "the VAPID subject must be a mailto: address or an https: URL",
            ));
        }
        let signing_key =
            EcPrivateKey::parse(keys.private_key().expose(), "PUSH_VAPID_PRIVATE_KEY")?;
        Ok(Self {
            keys,
            signing_key,
            subject,
            allowed_hosts: Vec::new(),
            transport: Arc::new(FrameworkTransport::new()),
            timeout: Duration::from_secs(10),
        })
    }

    /// Restrict subscription endpoints to these host suffixes, such
    /// as `fcm.googleapis.com`, `push.services.mozilla.com`, and
    /// `web.push.apple.com`. A host matches when it equals a suffix
    /// or ends with `.` plus the suffix. Empty (the default) accepts
    /// any public `https` host that passes endpoint validation.
    #[must_use]
    pub fn with_allowed_hosts(mut self, hosts: Vec<String>) -> Self {
        self.allowed_hosts = hosts
            .into_iter()
            .map(|host| host.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|host| !host.is_empty())
            .collect();
        self
    }

    /// Send through a different transport, such as
    /// [`PushFake`](crate::PushFake) in tests.
    #[must_use]
    pub fn with_transport(mut self, transport: Arc<dyn PushTransport>) -> Self {
        self.transport = transport;
        self
    }

    /// How long one provider call may take. Default 10 seconds.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.clamp(Duration::from_secs(1), Duration::from_secs(60));
        self
    }

    /// The VAPID public key browsers subscribe with.
    #[must_use]
    pub fn public_key(&self) -> &str {
        self.keys.public_key()
    }

    fn check_endpoint(&self, subscription: &WebPushSubscription) -> Result<()> {
        subscription.validate()?;
        if !self.allowed_hosts.is_empty() {
            let host = subscription.host();
            let allowed = self
                .allowed_hosts
                .iter()
                .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")));
            if !allowed {
                return Err(PushError::invalid(
                    "the subscription endpoint host is not in the allowed push services list",
                ));
            }
        }
        Ok(())
    }

    fn plaintext(&self, message: &PushMessage) -> Result<Vec<u8>> {
        let mut root = serde_json::Map::new();
        if let Some(title) = message.title_text() {
            root.insert("title".to_string(), json!(title));
        }
        if let Some(body) = message.body_text() {
            root.insert("body".to_string(), json!(body));
        }
        if !message.data_entries().is_empty() {
            root.insert(
                "data".to_string(),
                Value::Object(
                    message
                        .data_entries()
                        .iter()
                        .map(|(key, value)| (key.clone(), json!(value)))
                        .collect(),
                ),
            );
        }
        if let Some(badge) = message.badge_count() {
            root.insert("badge".to_string(), json!(badge));
        }
        if let Some(image) = message.image() {
            root.insert("image".to_string(), json!(image));
        }
        if let Some(action) = message.action() {
            root.insert("click_action".to_string(), json!(action));
        }
        if message.is_silent() {
            root.insert("silent".to_string(), json!(true));
        }
        let plaintext = serde_json::to_vec(&Value::Object(root))
            .expect("serializing a JSON value built in memory");
        if plaintext.len() > MAX_WEBPUSH_PLAINTEXT_BYTES {
            return Err(PushError::invalid(format!(
                "the Web Push payload is {} bytes; at most {MAX_WEBPUSH_PLAINTEXT_BYTES} fit the encrypted body",
                plaintext.len()
            )));
        }
        Ok(plaintext)
    }

    fn vapid_authorization(&self, subscription: &WebPushSubscription) -> String {
        let token = self.signing_key.sign_jwt(
            &json!({ "typ": "JWT", "alg": "ES256" }),
            &json!({
                "aud": subscription.origin(),
                "exp": unix_now() + 12 * 3600,
                "sub": self.subject,
            }),
        );
        format!("vapid t={token}, k={}", self.keys.public_key())
    }
}

impl PushProvider for WebPushProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::WebPush
    }

    fn send<'a>(
        &'a self,
        target: &'a PushTarget,
        message: &'a PushMessage,
    ) -> Pin<Box<dyn Future<Output = Result<DeliveryReceipt>> + Send + 'a>> {
        Box::pin(async move {
            let PushTarget::WebPush { subscription } = target else {
                return Err(PushError::invalid(
                    "the Web Push driver can only send to a Web Push target",
                ));
            };
            self.check_endpoint(subscription)?;
            message.validate()?;
            let plaintext = self.plaintext(message)?;
            let body = encrypt_payload(subscription, &plaintext)?;
            let mut headers = vec![
                (
                    "authorization".to_string(),
                    self.vapid_authorization(subscription),
                ),
                ("content-encoding".to_string(), "aes128gcm".to_string()),
                (
                    "ttl".to_string(),
                    message.ttl().unwrap_or(28 * 24 * 3600).to_string(),
                ),
                (
                    "urgency".to_string(),
                    match message.priority_value() {
                        Priority::Low => "low",
                        Priority::Normal => "normal",
                        Priority::High => "high",
                    }
                    .to_string(),
                ),
            ];
            if let Some(collapse) = message.collapse_key() {
                headers.push(("topic".to_string(), collapse.to_string()));
            }
            let answer = self
                .transport
                .send(ProviderCall {
                    provider: ProviderKind::WebPush,
                    url: subscription.endpoint().to_string(),
                    headers,
                    body,
                    content_type: "application/octet-stream",
                    timeout: self.timeout,
                })
                .await?;
            match answer.status {
                200..=202 => Ok(DeliveryReceipt {
                    provider: ProviderKind::WebPush,
                    message_id: answer
                        .header("location")
                        .map(|location| location.chars().take(512).collect()),
                    target_identity: target.identity(),
                }),
                404 | 410 => Err(PushError::Gone {
                    provider: ProviderKind::WebPush,
                    reason: format!("the push service answered {}", answer.status),
                }),
                401 | 403 => Err(PushError::Authentication {
                    provider: ProviderKind::WebPush,
                    reason: format!(
                        "the push service refused the VAPID credentials ({})",
                        answer.status
                    ),
                }),
                413 => Err(PushError::Rejected {
                    provider: ProviderKind::WebPush,
                    reason: "the push service refused the payload size (413)".to_string(),
                }),
                429 | 500..=599 => Err(PushError::Unavailable {
                    provider: ProviderKind::WebPush,
                    reason: format!("the push service answered {}", answer.status),
                    retry_after_seconds: answer.retry_after_seconds(),
                }),
                _ => Err(PushError::Rejected {
                    provider: ProviderKind::WebPush,
                    reason: format!("the push service answered {}", answer.status),
                }),
            }
        })
    }
}

/// RFC 8291 payload encryption with the `aes128gcm` content
/// encoding: ephemeral ECDH against the subscription key, HKDF
/// with the auth secret, one AES-128-GCM record.
fn encrypt_payload(subscription: &WebPushSubscription, plaintext: &[u8]) -> Result<Vec<u8>> {
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_128_GCM};
    use ring::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, ECDH_P256};
    use ring::hkdf::{Salt, HKDF_SHA256};
    use ring::rand::{SecureRandom, SystemRandom};

    let fail = || PushError::invalid("the subscription keys could not encrypt a payload");
    let rng = SystemRandom::new();
    let ephemeral = EphemeralPrivateKey::generate(&ECDH_P256, &rng).map_err(|_| fail())?;
    let server_public = ephemeral
        .compute_public_key()
        .map_err(|_| fail())?
        .as_ref()
        .to_vec();
    let client_public = subscription.public_key_bytes();
    let peer = UnparsedPublicKey::new(&ECDH_P256, &client_public);
    let shared_secret =
        agree_ephemeral(ephemeral, &peer, |secret| secret.to_vec()).map_err(|_| fail())?;

    // IKM: HKDF-Extract(auth_secret, ECDH secret), then Expand with
    // the WebPush info string binding both public keys.
    let mut info = b"WebPush: info\0".to_vec();
    info.extend_from_slice(&client_public);
    info.extend_from_slice(&server_public);
    let ikm = hkdf_expand(
        Salt::new(HKDF_SHA256, &subscription.auth_bytes()).extract(&shared_secret),
        &info,
        32,
    )?;

    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| fail())?;
    let prk = Salt::new(HKDF_SHA256, &salt).extract(&ikm);
    let cek = hkdf_expand(prk.clone(), b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce_bytes = hkdf_expand(prk, b"Content-Encoding: nonce\0", 12)?;

    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).map_err(|_| fail())?);
    let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes).map_err(|_| fail())?;
    // One record: plaintext, the 0x02 final-record delimiter, tag.
    let mut record = plaintext.to_vec();
    record.push(0x02);
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut record)
        .map_err(|_| fail())?;

    let mut body = Vec::with_capacity(16 + 4 + 1 + server_public.len() + record.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(server_public.len() as u8);
    body.extend_from_slice(&server_public);
    body.extend_from_slice(&record);
    Ok(body)
}

/// HKDF-Expand to a fixed length.
fn hkdf_expand(prk: ring::hkdf::Prk, info: &[u8], length: usize) -> Result<Vec<u8>> {
    struct Length(usize);
    impl ring::hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    let mut output = vec![0u8; length];
    prk.expand(&[info], Length(length))
        .and_then(|okm| okm.fill(&mut output))
        .map_err(|_| PushError::invalid("payload key derivation failed"))?;
    Ok(output)
}
