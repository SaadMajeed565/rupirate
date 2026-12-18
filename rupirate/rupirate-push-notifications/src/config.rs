#[cfg(any(feature = "fcm", feature = "apns", feature = "webpush"))]
use std::sync::Arc;
use std::time::Duration;

use laravel::config::Section;

use crate::error::{ProviderKind, PushError, Result};
use crate::push::Push;

/// Configuration for the push notifications package, read from the
/// environment.
///
/// Every provider is optional: configure the ones you send
/// through. A half-configured provider (some of its settings set,
/// the rest missing) fails the boot with the missing setting
/// named, rather than failing the first send. There is
/// deliberately no `Debug` implementation: the section holds
/// credentials.
#[derive(Clone, Section)]
pub struct PushConfig {
    /// The FCM service account JSON document. When set, the FCM
    /// driver is configured from it and the `PUSH_FCM_*` parts
    /// below are ignored.
    #[env("PUSH_FCM_SERVICE_ACCOUNT_JSON", default = "")]
    pub fcm_service_account_json: String,

    /// The Firebase project id, when configuring FCM from parts.
    #[env("PUSH_FCM_PROJECT_ID", default = "")]
    pub fcm_project_id: String,

    /// The service account client email, when configuring FCM from
    /// parts.
    #[env("PUSH_FCM_CLIENT_EMAIL", default = "")]
    pub fcm_client_email: String,

    /// The service account private key PEM, when configuring FCM
    /// from parts.
    #[env("PUSH_FCM_PRIVATE_KEY", default = "")]
    pub fcm_private_key: String,

    /// The APNs `.p8` private key contents.
    #[env("PUSH_APNS_PRIVATE_KEY", default = "")]
    pub apns_private_key: String,

    /// The APNs key id (10 characters).
    #[env("PUSH_APNS_KEY_ID", default = "")]
    pub apns_key_id: String,

    /// The Apple team id (10 characters).
    #[env("PUSH_APNS_TEAM_ID", default = "")]
    pub apns_team_id: String,

    /// The app bundle id, sent as the APNs topic.
    #[env("PUSH_APNS_BUNDLE_ID", default = "")]
    pub apns_bundle_id: String,

    /// `production` (default) or `sandbox`.
    #[env("PUSH_APNS_ENVIRONMENT", default = "production")]
    pub apns_environment: String,

    /// The VAPID private key: PKCS#8 PEM or base64url DER.
    #[env("PUSH_VAPID_PRIVATE_KEY", default = "")]
    pub vapid_private_key: String,

    /// The VAPID public key browsers subscribe with. Derived from
    /// the private key when empty; when set, it must match.
    #[env("PUSH_VAPID_PUBLIC_KEY", default = "")]
    pub vapid_public_key: String,

    /// The VAPID subject: a `mailto:` address or `https:` URL.
    #[env("PUSH_VAPID_SUBJECT", default = "")]
    pub vapid_subject: String,

    /// Comma-separated allowed Web Push endpoint host suffixes.
    /// Empty accepts any public `https` host.
    #[env("PUSH_WEBPUSH_ALLOWED_HOSTS", default = "")]
    pub webpush_allowed_hosts: String,

    /// How long one provider call may take, in seconds.
    #[env("PUSH_TIMEOUT_SECONDS", default = 10)]
    pub timeout_seconds: u64,
}

impl PushConfig {
    /// Build the push service with a driver per configured
    /// provider.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] for a half-configured provider
    /// or malformed credentials, naming the setting.
    pub fn push(&self) -> Result<Push> {
        #[allow(unused_variables)]
        let timeout = Duration::from_secs(self.timeout_seconds.clamp(1, 60));
        #[allow(unused_mut)]
        let mut push = Push::new();

        #[cfg(feature = "fcm")]
        {
            if !self.fcm_service_account_json.trim().is_empty() {
                let driver = crate::providers::fcm::FcmProvider::from_service_account_json(
                    &self.fcm_service_account_json,
                )?
                .with_timeout(timeout);
                push = push.with_provider(Arc::new(driver));
            } else if self.any_set(&[
                &self.fcm_project_id,
                &self.fcm_client_email,
                &self.fcm_private_key,
            ]) {
                self.require_all(
                    ProviderKind::Fcm,
                    &[
                        ("PUSH_FCM_PROJECT_ID", &self.fcm_project_id),
                        ("PUSH_FCM_CLIENT_EMAIL", &self.fcm_client_email),
                        ("PUSH_FCM_PRIVATE_KEY", &self.fcm_private_key),
                    ],
                )?;
                let driver = crate::providers::fcm::FcmProvider::new(
                    self.fcm_project_id.trim(),
                    self.fcm_client_email.trim(),
                    self.fcm_private_key.clone(),
                )?
                .with_timeout(timeout);
                push = push.with_provider(Arc::new(driver));
            }
        }
        #[cfg(not(feature = "fcm"))]
        if self.fcm_configured() {
            return Err(feature_disabled(ProviderKind::Fcm));
        }

        #[cfg(feature = "apns")]
        {
            if self.any_set(&[
                &self.apns_private_key,
                &self.apns_key_id,
                &self.apns_team_id,
                &self.apns_bundle_id,
            ]) {
                self.require_all(
                    ProviderKind::Apns,
                    &[
                        ("PUSH_APNS_PRIVATE_KEY", &self.apns_private_key),
                        ("PUSH_APNS_KEY_ID", &self.apns_key_id),
                        ("PUSH_APNS_TEAM_ID", &self.apns_team_id),
                        ("PUSH_APNS_BUNDLE_ID", &self.apns_bundle_id),
                    ],
                )?;
                let driver = crate::providers::apns::ApnsProvider::new(
                    self.apns_private_key.clone(),
                    self.apns_key_id.trim(),
                    self.apns_team_id.trim(),
                    self.apns_bundle_id.trim(),
                )?
                .with_environment(crate::providers::apns::ApnsEnvironment::parse(
                    &self.apns_environment,
                )?)
                .with_timeout(timeout);
                push = push.with_provider(Arc::new(driver));
            }
        }
        #[cfg(not(feature = "apns"))]
        if self.apns_configured() {
            return Err(feature_disabled(ProviderKind::Apns));
        }

        #[cfg(feature = "webpush")]
        {
            if self.any_set(&[&self.vapid_private_key, &self.vapid_subject]) {
                self.require_all(
                    ProviderKind::WebPush,
                    &[
                        ("PUSH_VAPID_PRIVATE_KEY", &self.vapid_private_key),
                        ("PUSH_VAPID_SUBJECT", &self.vapid_subject),
                    ],
                )?;
                let keys = crate::secret::VapidKeys::from_parts(
                    self.vapid_private_key.clone(),
                    self.vapid_public_key.trim(),
                )?;
                let allowed_hosts: Vec<String> = self
                    .webpush_allowed_hosts
                    .split(',')
                    .map(|host| host.trim().to_string())
                    .filter(|host| !host.is_empty())
                    .collect();
                let driver = crate::providers::webpush::WebPushProvider::new(
                    keys,
                    self.vapid_subject.trim(),
                )?
                .with_allowed_hosts(allowed_hosts)
                .with_timeout(timeout);
                push = push.with_provider(Arc::new(driver));
            }
        }
        #[cfg(not(feature = "webpush"))]
        if self.webpush_configured() {
            return Err(feature_disabled(ProviderKind::WebPush));
        }

        Ok(push)
    }

    /// The configured VAPID public key for browsers to subscribe
    /// with, when Web Push is configured.
    ///
    /// # Errors
    ///
    /// [`PushError::Configuration`] when the key pair is malformed.
    #[cfg(feature = "webpush")]
    pub fn vapid_public_key(&self) -> Result<Option<String>> {
        if self.vapid_private_key.trim().is_empty() {
            return Ok(None);
        }
        let keys = crate::secret::VapidKeys::from_parts(
            self.vapid_private_key.clone(),
            self.vapid_public_key.trim(),
        )?;
        Ok(Some(keys.public_key().to_string()))
    }

    #[allow(dead_code)]
    fn any_set(&self, values: &[&String]) -> bool {
        values.iter().any(|value| !value.trim().is_empty())
    }

    #[allow(dead_code)]
    fn require_all(&self, provider: ProviderKind, settings: &[(&str, &String)]) -> Result<()> {
        for (name, value) in settings {
            if value.trim().is_empty() {
                return Err(PushError::config(format!(
                    "{provider} is half-configured: {name} is required with the other {provider} settings"
                )));
            }
        }
        Ok(())
    }

    #[cfg(not(feature = "fcm"))]
    fn fcm_configured(&self) -> bool {
        self.any_set(&[
            &self.fcm_service_account_json,
            &self.fcm_project_id,
            &self.fcm_client_email,
            &self.fcm_private_key,
        ])
    }

    #[cfg(not(feature = "apns"))]
    fn apns_configured(&self) -> bool {
        self.any_set(&[
            &self.apns_private_key,
            &self.apns_key_id,
            &self.apns_team_id,
            &self.apns_bundle_id,
        ])
    }

    #[cfg(not(feature = "webpush"))]
    fn webpush_configured(&self) -> bool {
        self.any_set(&[&self.vapid_private_key, &self.vapid_subject])
    }
}

#[cfg(not(all(feature = "fcm", feature = "apns", feature = "webpush")))]
fn feature_disabled(provider: ProviderKind) -> PushError {
    PushError::config(format!(
        "{provider} is configured in the environment but its cargo feature is not enabled"
    ))
}
