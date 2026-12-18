use std::fmt;

/// Which provider a target or an error belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    /// Firebase Cloud Messaging (Android, and iOS/web through FCM).
    Fcm,
    /// Apple Push Notification service, direct.
    Apns,
    /// Web Push with VAPID, to browser push services.
    WebPush,
}

impl ProviderKind {
    /// The stable lowercase name: `fcm`, `apns`, or `webpush`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fcm => "fcm",
            Self::Apns => "apns",
            Self::WebPush => "webpush",
        }
    }

    /// Parse a provider name from configuration. Case-insensitive;
    /// `web-push` and `web_push` also parse as Web Push.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "fcm" | "firebase" => Some(Self::Fcm),
            "apns" | "apple" => Some(Self::Apns),
            "webpush" | "web-push" | "web_push" => Some(Self::WebPush),
            _ => None,
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Everything that can go wrong in this package.
///
/// Messages name the setting, limit, or provider reason that
/// failed. They never contain credentials, provider tokens, device
/// tokens, or subscription keys: provider response bodies are
/// reduced to their documented reason code before they reach an
/// error, and secrets are scrubbed from any text that is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushError {
    /// A setting or credential is missing or malformed. The message
    /// names the setting, never its value.
    Configuration(String),
    /// The message or target failed validation before anything was
    /// sent: an oversized payload, a malformed device token, a
    /// refused subscription endpoint.
    InvalidMessage(String),
    /// No driver is configured for the target's provider.
    ProviderNotConfigured { provider: ProviderKind },
    /// The provider rejected the credentials: a bad service
    /// account, an expired or wrong APNs key, a refused VAPID
    /// signature. Fail-closed: nothing was delivered, and retrying
    /// with the same credentials will not help.
    Authentication {
        provider: ProviderKind,
        reason: String,
    },
    /// The device token or subscription is dead: the app was
    /// uninstalled, the token rotated, the subscription expired.
    /// Prune it from your store; this package's subscription
    /// registry does that for you.
    Gone {
        provider: ProviderKind,
        reason: String,
    },
    /// The provider refused this message permanently (a malformed
    /// payload it names, a topic mismatch). Retrying the same
    /// message will not help.
    Rejected {
        provider: ProviderKind,
        reason: String,
    },
    /// The provider is rate-limiting or temporarily unavailable.
    /// Retry later; `retry_after_seconds` carries the provider's
    /// hint when it sent one.
    Unavailable {
        provider: ProviderKind,
        reason: String,
        retry_after_seconds: Option<u64>,
    },
    /// The request never reached the provider, or its answer could
    /// not be read. The message may or may not have been accepted;
    /// push has no exactly-once guarantee either way.
    Transport { provider: ProviderKind },
}

impl PushError {
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::Configuration(message.into())
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidMessage(message.into())
    }

    /// Whether retrying later could plausibly succeed.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Unavailable { .. } | Self::Transport { .. })
    }

    /// Whether the target should be pruned from the subscription
    /// store.
    #[must_use]
    pub fn should_prune(&self) -> bool {
        matches!(self, Self::Gone { .. })
    }

    /// The provider this error belongs to, when it has one.
    #[must_use]
    pub fn provider(&self) -> Option<ProviderKind> {
        match self {
            Self::Configuration(_) | Self::InvalidMessage(_) => None,
            Self::ProviderNotConfigured { provider }
            | Self::Authentication { provider, .. }
            | Self::Gone { provider, .. }
            | Self::Rejected { provider, .. }
            | Self::Unavailable { provider, .. }
            | Self::Transport { provider } => Some(*provider),
        }
    }

    /// The HTTP status this error maps to when it reaches a handler
    /// or the notification queue. The framework's queued channel
    /// delivery retries unless the error carries a 4xx status other
    /// than 408, 409, or 429, so permanent failures map to 422 and
    /// transient ones to 503 or 429.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::Configuration(_) | Self::ProviderNotConfigured { .. } => 503,
            Self::InvalidMessage(_)
            | Self::Gone { .. }
            | Self::Rejected { .. }
            | Self::Authentication { .. } => 422,
            Self::Unavailable {
                retry_after_seconds,
                ..
            } => {
                if retry_after_seconds.is_some() {
                    429
                } else {
                    503
                }
            }
            Self::Transport { .. } => 503,
        }
    }

    /// Turn this error into the framework error type, keeping the
    /// status from [`status`](Self::status).
    pub fn into_laravel_error(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}

impl fmt::Display for PushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(message) | Self::InvalidMessage(message) => {
                write!(f, "{message}")
            }
            Self::ProviderNotConfigured { provider } => write!(
                f,
                "no {provider} driver is configured; set its credentials or remove the target"
            ),
            Self::Authentication { provider, reason } => {
                write!(f, "{provider} rejected the credentials: {reason}")
            }
            Self::Gone { provider, reason } => {
                write!(
                    f,
                    "the {provider} target is gone and should be pruned: {reason}"
                )
            }
            Self::Rejected { provider, reason } => {
                write!(f, "{provider} rejected the message: {reason}")
            }
            Self::Unavailable {
                provider,
                reason,
                retry_after_seconds,
            } => match retry_after_seconds {
                Some(seconds) => {
                    write!(
                        f,
                        "{provider} is unavailable: {reason}; retry after {seconds}s"
                    )
                }
                None => write!(f, "{provider} is unavailable: {reason}"),
            },
            Self::Transport { provider } => {
                write!(f, "the {provider} request could not be completed")
            }
        }
    }
}

impl std::error::Error for PushError {}

/// Shorthand used across the crate.
pub type Result<T> = std::result::Result<T, PushError>;
