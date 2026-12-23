//! Apple Push Notification service, token-based authentication.
//!
//! The provider token is an ES256 JWT signed with your `.p8` key,
//! cached and refreshed inside Apple's window (a new token at most
//! every 20 minutes, never older than 60). Endpoints are Apple's
//! fixed production and sandbox hosts; the environment is a typed
//! choice, not a configurable URL. APNs requires HTTP/2, so this
//! driver defaults to [`Http2Transport`].

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::{safe_reason, DeliveryReceipt, PushProvider, MAX_PROVIDER_PAYLOAD_BYTES};
use crate::error::{ProviderKind, PushError, Result};
use crate::message::{Priority, PushMessage};
use crate::secret::{unix_now, EcPrivateKey, Secret};
use crate::target::PushTarget;
use crate::transport::{Http2Transport, ProviderCall, PushTransport};

/// Which APNs environment a driver sends to. Device tokens are
/// environment-specific: a sandbox token sent to production is
/// refused as a bad token, which is why this is explicit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ApnsEnvironment {
    /// `api.push.apple.com`, for App Store and TestFlight builds.
    #[default]
    Production,
    /// `api.sandbox.push.apple.com`, for development builds.
    Sandbox,
}

impl ApnsEnvironment {
    fn host(self) -> &'static str {
        match self {
            Self::Production => "api.push.apple.com",
            Self::Sandbox => "api.sandbox.push.apple.com",
        }
    }

    /// Parse `production` or `sandbox` from configuration.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] for anything else.
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "production" | "prod" => Ok(Self::Production),
            "sandbox" | "development" | "dev" => Ok(Self::Sandbox),
            _ => Err(PushError::config(
                "PUSH_APNS_ENVIRONMENT must be `production` or `sandbox`",
            )),
        }
    }
}

/// The APNs driver.
pub struct ApnsProvider {
    key: EcPrivateKey,
    key_id: String,
    team_id: String,
    bundle_id: String,
    environment: ApnsEnvironment,
    transport: Arc<dyn PushTransport>,
    timeout: Duration,
    cached_token: Mutex<Option<CachedToken>>,
}

struct CachedToken {
    token: Secret,
    issued_at: u64,
}

impl std::fmt::Debug for ApnsProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApnsProvider")
            .field("key_id", &self.key_id)
            .field("team_id", &self.team_id)
            .field("bundle_id", &self.bundle_id)
            .field("environment", &self.environment)
            .field("private_key", &"[redacted]")
            .finish()
    }
}

impl ApnsProvider {
    /// Build the driver from the `.p8` key contents, its key id,
    /// your team id, and the app bundle id (the APNs topic).
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] naming the malformed part,
    /// without echoing key material.
    pub fn new(
        private_key_p8: impl Into<String>,
        key_id: impl Into<String>,
        team_id: impl Into<String>,
        bundle_id: impl Into<String>,
    ) -> Result<Self> {
        let key_id = key_id.into();
        let team_id = team_id.into();
        let bundle_id = bundle_id.into();
        for (name, value) in [("key id", &key_id), ("team id", &team_id)] {
            if value.len() != 10 || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(PushError::config(format!(
                    "the APNs {name} must be 10 alphanumeric characters"
                )));
            }
        }
        if bundle_id.is_empty()
            || bundle_id.len() > 255
            || !bundle_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            return Err(PushError::config(
                "the APNs bundle id must be letters, digits, `.`, `-`, or `_`",
            ));
        }
        let key = EcPrivateKey::parse(&private_key_p8.into(), "PUSH_APNS_PRIVATE_KEY")?;
        Ok(Self {
            key,
            key_id,
            team_id,
            bundle_id,
            environment: ApnsEnvironment::Production,
            transport: Arc::new(Http2Transport::new()),
            timeout: Duration::from_secs(10),
            cached_token: Mutex::new(None),
        })
    }

    /// Send to the sandbox or production environment. Default
    /// production.
    #[must_use]
    pub fn with_environment(mut self, environment: ApnsEnvironment) -> Self {
        self.environment = environment;
        self
    }

    /// Send through a different transport, such as
    /// [`PushFake`](crate::PushFake) in tests. A real transport
    /// must speak HTTP/2 to APNs.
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

    /// The bundle id this driver sends as the APNs topic.
    #[must_use]
    pub fn bundle_id(&self) -> &str {
        &self.bundle_id
    }

    fn provider_token(&self, force_refresh: bool) -> Secret {
        let now = unix_now();
        let mut cache = self.cached_token.lock().unwrap_or_else(|e| e.into_inner());
        if !force_refresh {
            if let Some(cached) = cache.as_ref() {
                // Apple refuses tokens older than 60 minutes and
                // throttles new ones inside 20 minutes; refresh at
                // 50 to stay inside both rules.
                if now.saturating_sub(cached.issued_at) < 50 * 60 {
                    return cached.token.clone();
                }
            }
        }
        let token = self.key.sign_jwt(
            &json!({ "alg": "ES256", "kid": self.key_id }),
            &json!({ "iss": self.team_id, "iat": now }),
        );
        let secret = Secret::new(token);
        *cache = Some(CachedToken {
            token: secret.clone(),
            issued_at: now,
        });
        secret
    }

    fn payload(&self, message: &PushMessage) -> Result<Vec<u8>> {
        let mut aps = serde_json::Map::new();
        if !message.is_silent() {
            let mut alert = serde_json::Map::new();
            if let Some(title) = message.title_text() {
                alert.insert("title".to_string(), json!(title));
            }
            if let Some(body) = message.body_text() {
                alert.insert("body".to_string(), json!(body));
            }
            aps.insert("alert".to_string(), Value::Object(alert));
        } else {
            aps.insert("content-available".to_string(), json!(1));
        }
        if let Some(badge) = message.badge_count() {
            aps.insert("badge".to_string(), json!(badge));
        }
        if let Some(sound) = message.sound_name() {
            aps.insert("sound".to_string(), json!(sound));
        }
        if message.image().is_some() {
            // Rich media needs the notification service extension;
            // mutable-content is what wakes it.
            aps.insert("mutable-content".to_string(), json!(1));
        }
        let mut root = serde_json::Map::new();
        root.insert("aps".to_string(), Value::Object(aps));
        for (key, value) in message.data_entries() {
            root.insert(key.clone(), json!(value));
        }
        if let Some(action) = message.action() {
            root.insert("click_action".to_string(), json!(action));
        }
        if let Some(image) = message.image() {
            root.insert("image_url".to_string(), json!(image));
        }
        let body = serde_json::to_vec(&Value::Object(root))
            .expect("serializing a JSON value built in memory");
        if body.len() > MAX_PROVIDER_PAYLOAD_BYTES {
            return Err(PushError::invalid(format!(
                "the APNs payload is {} bytes; APNs accepts at most {MAX_PROVIDER_PAYLOAD_BYTES}",
                body.len()
            )));
        }
        Ok(body)
    }

    async fn send_once(
        &self,
        token: &str,
        message: &PushMessage,
        body: &[u8],
        force_refresh: bool,
    ) -> Result<crate::transport::ProviderAnswer> {
        let provider_token = self.provider_token(force_refresh);
        let mut headers = vec![
            (
                "authorization".to_string(),
                format!("bearer {}", provider_token.expose()),
            ),
            ("apns-topic".to_string(), self.bundle_id.clone()),
            (
                "apns-push-type".to_string(),
                if message.is_silent() {
                    "background".to_string()
                } else {
                    "alert".to_string()
                },
            ),
            (
                "apns-priority".to_string(),
                match (message.is_silent(), message.priority_value()) {
                    (true, _) => "5".to_string(),
                    (false, Priority::High) => "10".to_string(),
                    (false, Priority::Normal) => "10".to_string(),
                    (false, Priority::Low) => "5".to_string(),
                },
            ),
        ];
        if let Some(ttl) = message.ttl() {
            headers.push((
                "apns-expiration".to_string(),
                (unix_now() + ttl).to_string(),
            ));
        }
        if let Some(collapse) = message.collapse_key() {
            headers.push(("apns-collapse-id".to_string(), collapse.to_string()));
        }
        self.transport
            .send(ProviderCall {
                provider: ProviderKind::Apns,
                url: format!("https://{}/3/device/{token}", self.environment.host()),
                headers,
                body: body.to_vec(),
                content_type: "application/json",
                timeout: self.timeout,
            })
            .await
    }
}

impl PushProvider for ApnsProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Apns
    }

    fn send<'a>(
        &'a self,
        target: &'a PushTarget,
        message: &'a PushMessage,
    ) -> Pin<Box<dyn Future<Output = Result<DeliveryReceipt>> + Send + 'a>> {
        Box::pin(async move {
            let PushTarget::Apns { token } = target else {
                return Err(PushError::invalid(
                    "the APNs driver can only send to an APNs target",
                ));
            };
            target.validate()?;
            // APNs device tokens are hex. A non-hex token is a
            // caller bug (often an FCM token in the APNs list), and
            // failing here names it instead of pruning a live
            // registration on Apple's BadDeviceToken.
            if !token.as_str().chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(PushError::invalid(
                    "the APNs device token is not hex; check it is not an FCM token",
                ));
            }
            message.validate()?;
            let body = self.payload(message)?;
            let mut answer = self
                .send_once(token.as_str(), message, &body, false)
                .await?;
            // One refresh-and-retry when Apple says the provider
            // token expired: bounded, and only for that reason.
            if answer.status == 403
                && apns_reason(&answer.body).as_deref() == Some("ExpiredProviderToken")
            {
                answer = self.send_once(token.as_str(), message, &body, true).await?;
            }
            match answer.status {
                200 => Ok(DeliveryReceipt {
                    provider: ProviderKind::Apns,
                    message_id: answer.header("apns-id").map(str::to_string),
                    target_identity: target.identity(),
                }),
                410 => Err(PushError::Gone {
                    provider: ProviderKind::Apns,
                    reason: safe_reason(
                        &apns_reason(&answer.body).unwrap_or_else(|| "Unregistered".to_string()),
                    ),
                }),
                403 => Err(PushError::Authentication {
                    provider: ProviderKind::Apns,
                    reason: safe_reason(
                        &apns_reason(&answer.body)
                            .unwrap_or_else(|| "InvalidProviderToken".to_string()),
                    ),
                }),
                429 | 500..=599 => Err(PushError::Unavailable {
                    provider: ProviderKind::Apns,
                    reason: safe_reason(
                        &apns_reason(&answer.body)
                            .unwrap_or_else(|| format!("APNs answered {}", answer.status)),
                    ),
                    retry_after_seconds: answer.retry_after_seconds(),
                }),
                _ => {
                    let reason = apns_reason(&answer.body)
                        .unwrap_or_else(|| format!("APNs answered {}", answer.status));
                    if reason == "BadDeviceToken" || reason == "DeviceTokenNotForTopic" {
                        Err(PushError::Gone {
                            provider: ProviderKind::Apns,
                            reason: safe_reason(&reason),
                        })
                    } else {
                        Err(PushError::Rejected {
                            provider: ProviderKind::Apns,
                            reason: safe_reason(&reason),
                        })
                    }
                }
            }
        })
    }
}

/// Apple's documented `reason` code from an error body. Only the
/// code is read.
fn apns_reason(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(body)
        .ok()?
        .get("reason")?
        .as_str()
        .map(str::to_string)
}
