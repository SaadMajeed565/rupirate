//! Firebase Cloud Messaging, HTTP v1 API.
//!
//! Authentication is the service-account OAuth2 flow: a short-lived
//! RS256 JWT signed with the service account key is exchanged for
//! an access token at Google's fixed token endpoint, and the token
//! is cached until shortly before it expires. The send endpoint is
//! fixed per project. Neither URL is configurable, so there is no
//! setting a typo or an attacker can point at an internal address.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::{safe_reason, DeliveryReceipt, PushProvider, MAX_PROVIDER_PAYLOAD_BYTES};
use crate::error::{ProviderKind, PushError, Result};
use crate::message::{Priority, PushMessage};
use crate::secret::{unix_now, Secret};
use crate::target::{encode_base64url, PushTarget};
use crate::transport::{FrameworkTransport, ProviderCall, PushTransport};

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";

/// The FCM driver. Build it from a service account JSON document
/// (the file Firebase gives you) or from its parts.
pub struct FcmProvider {
    project_id: String,
    client_email: String,
    private_key: Secret,
    transport: Arc<dyn PushTransport>,
    timeout: Duration,
    cached_token: Mutex<Option<CachedToken>>,
}

struct CachedToken {
    token: Secret,
    expires_at: u64,
}

impl std::fmt::Debug for FcmProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FcmProvider")
            .field("project_id", &self.project_id)
            .field("client_email", &self.client_email)
            .field("private_key", &"[redacted]")
            .finish()
    }
}

impl FcmProvider {
    /// Build the driver from the service account JSON document.
    /// The document is parsed for `project_id`, `client_email`, and
    /// `private_key`; anything else in it is ignored. The key is
    /// parsed now so a malformed credential fails at construction.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] naming the missing or malformed
    /// field, without echoing credential material.
    pub fn from_service_account_json(json: &str) -> Result<Self> {
        if json.len() > 65_536 {
            return Err(PushError::config(
                "the FCM service account JSON is too large",
            ));
        }
        let document: Value = serde_json::from_str(json)
            .map_err(|_| PushError::config("the FCM service account JSON is malformed"))?;
        let field = |name: &str| -> Result<String> {
            document
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| {
                    PushError::config(format!(
                        "the FCM service account JSON has no `{name}` string"
                    ))
                })
        };
        Self::new(
            field("project_id")?,
            field("client_email")?,
            field("private_key")?,
        )
    }

    /// Build the driver from its parts.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] for a malformed project id,
    /// client email, or private key.
    pub fn new(
        project_id: impl Into<String>,
        client_email: impl Into<String>,
        private_key_pem: impl Into<String>,
    ) -> Result<Self> {
        let project_id = project_id.into();
        let client_email = client_email.into();
        let private_key_pem = private_key_pem.into();
        if project_id.is_empty()
            || project_id.len() > 128
            || !project_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(PushError::config(
                "the FCM project id must be letters, digits, `-`, or `_`",
            ));
        }
        if !client_email.contains('@')
            || client_email.chars().any(|c| c.is_control() || c == ' ')
            || client_email.len() > 320
        {
            return Err(PushError::config("the FCM client email is malformed"));
        }
        // Parse now: a bad key is a configuration error here, not a
        // failed send later. The parsed key is dropped; signing
        // re-parses from the secret so the key material lives in
        // exactly one wrapper.
        parse_rsa_key(&private_key_pem)?;
        Ok(Self {
            project_id,
            client_email,
            private_key: Secret::new(private_key_pem),
            transport: Arc::new(FrameworkTransport::new()),
            timeout: Duration::from_secs(10),
            cached_token: Mutex::new(None),
        })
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

    /// The Firebase project this driver sends for.
    #[must_use]
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    async fn access_token(&self) -> Result<Secret> {
        let now = unix_now();
        {
            let cache = self.cached_token.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = cache.as_ref() {
                if cached.expires_at > now + 60 {
                    return Ok(cached.token.clone());
                }
            }
        }
        let assertion = self.sign_assertion(now)?;
        let form = format!(
            "grant_type={}&assertion={}",
            url_encode("urn:ietf:params:oauth:grant-type:jwt-bearer"),
            url_encode(&assertion)
        );
        let answer = self
            .transport
            .send(ProviderCall {
                provider: ProviderKind::Fcm,
                url: TOKEN_URL.to_string(),
                headers: Vec::new(),
                body: form.into_bytes(),
                content_type: "application/x-www-form-urlencoded",
                timeout: self.timeout,
            })
            .await?;
        if answer.status != 200 {
            // A refused token exchange is a credential problem:
            // fail closed, and do not retry with the same key.
            let reason = error_reason(&answer.body)
                .unwrap_or_else(|| format!("token endpoint answered {}", answer.status));
            return Err(PushError::Authentication {
                provider: ProviderKind::Fcm,
                reason: safe_reason(&reason),
            });
        }
        let document: Value =
            serde_json::from_slice(&answer.body).map_err(|_| PushError::Authentication {
                provider: ProviderKind::Fcm,
                reason: "the token endpoint answer was not readable".to_string(),
            })?;
        let token = document
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| PushError::Authentication {
                provider: ProviderKind::Fcm,
                reason: "the token endpoint returned no access token".to_string(),
            })?
            .to_string();
        let lifetime = document
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3600)
            .clamp(60, 86_400);
        let secret = Secret::new(token);
        let mut cache = self.cached_token.lock().unwrap_or_else(|e| e.into_inner());
        *cache = Some(CachedToken {
            token: secret.clone(),
            expires_at: now + lifetime,
        });
        Ok(secret)
    }

    fn sign_assertion(&self, now: u64) -> Result<String> {
        let header = json!({ "alg": "RS256", "typ": "JWT" });
        let claims = json!({
            "iss": self.client_email,
            "scope": SCOPE,
            "aud": TOKEN_URL,
            "iat": now,
            "exp": now + 3600,
        });
        let signing_input = format!(
            "{}.{}",
            encode_base64url(header.to_string().as_bytes()),
            encode_base64url(claims.to_string().as_bytes())
        );
        let key = parse_rsa_key(self.private_key.expose())?;
        use rsa::signature::{SignatureEncoding, Signer};
        let signing_key = rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(key);
        let signature = signing_key
            .try_sign(signing_input.as_bytes())
            .map_err(|_| PushError::config("the FCM private key could not sign"))?;
        Ok(format!(
            "{signing_input}.{}",
            encode_base64url(&signature.to_vec())
        ))
    }

    fn payload(&self, token: &str, message: &PushMessage) -> Result<Vec<u8>> {
        let mut inner = serde_json::Map::new();
        inner.insert("token".to_string(), json!(token));
        if !message.is_silent() {
            let mut notification = serde_json::Map::new();
            if let Some(title) = message.title_text() {
                notification.insert("title".to_string(), json!(title));
            }
            if let Some(body) = message.body_text() {
                notification.insert("body".to_string(), json!(body));
            }
            if let Some(image) = message.image() {
                notification.insert("image".to_string(), json!(image));
            }
            inner.insert("notification".to_string(), Value::Object(notification));
        }
        let mut data: serde_json::Map<String, Value> = message
            .data_entries()
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect();
        if let Some(action) = message.action() {
            data.insert("click_action".to_string(), json!(action));
        }
        if !data.is_empty() {
            inner.insert("data".to_string(), Value::Object(data));
        }
        let mut android = serde_json::Map::new();
        android.insert(
            "priority".to_string(),
            json!(match message.priority_value() {
                Priority::High => "HIGH",
                Priority::Low | Priority::Normal => "NORMAL",
            }),
        );
        if let Some(ttl) = message.ttl() {
            android.insert("ttl".to_string(), json!(format!("{ttl}s")));
        }
        if let Some(collapse) = message.collapse_key() {
            android.insert("collapse_key".to_string(), json!(collapse));
        }
        inner.insert("android".to_string(), Value::Object(android));
        // iOS devices reached through FCM read the APNs section.
        let mut aps = serde_json::Map::new();
        if let Some(badge) = message.badge_count() {
            aps.insert("badge".to_string(), json!(badge));
        }
        if let Some(sound) = message.sound_name() {
            aps.insert("sound".to_string(), json!(sound));
        }
        if message.is_silent() {
            aps.insert("content-available".to_string(), json!(1));
        }
        if !aps.is_empty() {
            inner.insert(
                "apns".to_string(),
                json!({ "payload": { "aps": Value::Object(aps) } }),
            );
        }
        let body = serde_json::to_vec(&json!({ "message": Value::Object(inner) }))
            .expect("serializing a JSON value built in memory");
        if body.len() > MAX_PROVIDER_PAYLOAD_BYTES {
            return Err(PushError::invalid(format!(
                "the FCM payload is {} bytes; FCM accepts at most {MAX_PROVIDER_PAYLOAD_BYTES}",
                body.len()
            )));
        }
        Ok(body)
    }
}

impl PushProvider for FcmProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Fcm
    }

    fn send<'a>(
        &'a self,
        target: &'a PushTarget,
        message: &'a PushMessage,
    ) -> Pin<Box<dyn Future<Output = Result<DeliveryReceipt>> + Send + 'a>> {
        Box::pin(async move {
            let PushTarget::Fcm { token } = target else {
                return Err(PushError::invalid(
                    "the FCM driver can only send to an FCM target",
                ));
            };
            target.validate()?;
            message.validate()?;
            let body = self.payload(token.as_str(), message)?;
            let access_token = self.access_token().await?;
            let answer = self
                .transport
                .send(ProviderCall {
                    provider: ProviderKind::Fcm,
                    url: format!(
                        "https://fcm.googleapis.com/v1/projects/{}/messages:send",
                        self.project_id
                    ),
                    headers: vec![(
                        "authorization".to_string(),
                        format!("Bearer {}", access_token.expose()),
                    )],
                    body,
                    content_type: "application/json",
                    timeout: self.timeout,
                })
                .await?;
            match answer.status {
                200 => {
                    let message_id =
                        serde_json::from_slice::<Value>(&answer.body)
                            .ok()
                            .and_then(|document| {
                                document
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            });
                    Ok(DeliveryReceipt {
                        provider: ProviderKind::Fcm,
                        message_id,
                        target_identity: target.identity(),
                    })
                }
                401 | 403 => {
                    // The cached token may have been revoked early;
                    // drop it so the next send re-exchanges, but
                    // fail this send closed.
                    *self.cached_token.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    Err(PushError::Authentication {
                        provider: ProviderKind::Fcm,
                        reason: safe_reason(
                            &error_reason(&answer.body)
                                .unwrap_or_else(|| "credentials refused".to_string()),
                        ),
                    })
                }
                404 => Err(PushError::Gone {
                    provider: ProviderKind::Fcm,
                    reason: safe_reason(
                        &error_reason(&answer.body).unwrap_or_else(|| "UNREGISTERED".to_string()),
                    ),
                }),
                429 | 500..=599 => Err(PushError::Unavailable {
                    provider: ProviderKind::Fcm,
                    reason: safe_reason(
                        &error_reason(&answer.body)
                            .unwrap_or_else(|| format!("FCM answered {}", answer.status)),
                    ),
                    retry_after_seconds: answer.retry_after_seconds(),
                }),
                _ => {
                    let reason = error_reason(&answer.body)
                        .unwrap_or_else(|| format!("FCM answered {}", answer.status));
                    // INVALID_ARGUMENT about the token itself means
                    // the registration is dead, not the message.
                    if reason.contains("registration-token-not-registered")
                        || reason.contains("invalid-registration-token")
                    {
                        Err(PushError::Gone {
                            provider: ProviderKind::Fcm,
                            reason: safe_reason(&reason),
                        })
                    } else {
                        Err(PushError::Rejected {
                            provider: ProviderKind::Fcm,
                            reason: safe_reason(&reason),
                        })
                    }
                }
            }
        })
    }
}

fn parse_rsa_key(pem: &str) -> Result<rsa::PrivateKey> {
    use rsa::pkcs8::DecodePrivateKey;
    // Service account JSON carries literal \n escapes in the PEM.
    let normalized = pem.replace("\\n", "\n");
    rsa::PrivateKey::from_pkcs8_pem(&normalized)
        .map_err(|_| PushError::config("the FCM private key is not a readable PKCS#8 PEM key"))
}

/// The documented FCM error code from an error body, such as
/// `UNREGISTERED` or `QUOTA_EXCEEDED`. Only the code is read; the
/// human message, which can echo payload fragments, is not kept.
fn error_reason(body: &[u8]) -> Option<String> {
    let document: Value = serde_json::from_slice(body).ok()?;
    let details = document.get("error")?.get("details")?.as_array()?;
    for detail in details {
        if let Some(code) = detail.get("errorCode").and_then(Value::as_str) {
            return Some(code.to_string());
        }
    }
    document
        .get("error")?
        .get("status")?
        .as_str()
        .map(str::to_string)
        .or_else(|| document.get("error")?.as_str().map(str::to_string))
}

fn url_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}
