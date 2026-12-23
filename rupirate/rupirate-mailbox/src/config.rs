use std::sync::Arc;

use laravel::config::Section;

use crate::drivers::MailboxDriver;
use crate::error::MailboxError;
use crate::request::Limits;

/// Configuration for the mailbox package.
///
/// Read from the environment when the provider's `config` hook
/// runs. Applications override it in `src/config/` like any
/// other section. Secrets are read here and handed to the driver
/// at boot; they are never logged, and this section deliberately
/// has no `Debug` implementation because it holds them.
#[derive(Clone, Section)]
pub struct MailboxConfig {
    /// The provider driver: `mailgun`, `postmark`, `sendgrid`,
    /// `ses`, or `resend`. Empty disables the mailbox endpoint:
    /// the application boots, and deliveries fail closed.
    #[env("MAILBOX_PROVIDER", default = "")]
    pub provider: String,

    /// The signing secret: Mailgun's webhook signing key or
    /// Resend's `whsec_` secret. Required for those providers;
    /// a named provider with no secret fails the boot.
    #[env("MAILBOX_SECRET", default = "")]
    pub secret: String,

    /// The basic-auth username from the webhook URL (Postmark,
    /// SendGrid).
    #[env("MAILBOX_USERNAME", default = "")]
    pub username: String,

    /// The basic-auth password from the webhook URL (Postmark,
    /// SendGrid).
    #[env("MAILBOX_PASSWORD", default = "")]
    pub password: String,

    /// The SNS topic ARN deliveries must come from (SES).
    /// Strongly recommended; see the SES driver documentation.
    #[env("MAILBOX_TOPIC_ARN", default = "")]
    pub topic_arn: String,

    /// Confirm SNS subscriptions automatically (SES). Off by
    /// default.
    #[env("MAILBOX_AUTO_CONFIRM_SUBSCRIPTION", default = false)]
    pub auto_confirm_subscription: bool,

    /// The built-in endpoint path.
    #[env("MAILBOX_PATH", default = "/mailbox/inbound")]
    pub path: String,

    /// Whether the built-in endpoint route is registered. Turn
    /// it off when your own handler receives deliveries (for
    /// example to extract Mailgun or SendGrid multipart fields).
    #[env("MAILBOX_ROUTE_ENABLED", default = true)]
    pub route_enabled: bool,

    /// The largest raw payload accepted, in bytes.
    #[env("MAILBOX_MAX_PAYLOAD_BYTES", default = 10485760)]
    pub max_payload_bytes: usize,

    /// The largest single attachment accepted, in bytes.
    #[env("MAILBOX_MAX_ATTACHMENT_BYTES", default = 10485760)]
    pub max_attachment_bytes: usize,
}

impl MailboxConfig {
    /// The configured provider driver, or `None` when the
    /// mailbox is disabled.
    ///
    /// # Errors
    ///
    /// [`MailboxError::Configuration`] for an unknown provider
    /// name, a provider whose feature is not enabled, or missing
    /// credentials for the named provider.
    #[allow(unreachable_code, unreachable_patterns)] // every arm diverges when no driver feature is enabled
    pub fn driver(&self) -> Result<Option<Arc<dyn MailboxDriver>>, MailboxError> {
        let name = self.provider.trim().to_ascii_lowercase();
        if name.is_empty() {
            return Ok(None);
        }
        let driver: Arc<dyn MailboxDriver> = match name.as_str() {
            #[cfg(feature = "mailgun")]
            "mailgun" => {
                if self.secret.trim().is_empty() {
                    return Err(MailboxError::Configuration(
                        "MAILBOX_SECRET is required for the mailgun provider",
                    ));
                }
                Arc::new(crate::drivers::Mailgun::new(&self.secret)?)
            }
            #[cfg(feature = "postmark")]
            "postmark" => Arc::new(crate::drivers::Postmark::new(
                &self.username,
                &self.password,
            )?),
            #[cfg(feature = "sendgrid")]
            "sendgrid" => Arc::new(crate::drivers::SendGrid::new(
                &self.username,
                &self.password,
            )?),
            #[cfg(feature = "ses")]
            "ses" => {
                if self.topic_arn.trim().is_empty() {
                    return Err(MailboxError::Configuration(
                        "MAILBOX_TOPIC_ARN is required for the ses provider",
                    ));
                }
                Arc::new(
                    crate::drivers::Ses::new()
                        .with_auto_confirm_subscription(self.auto_confirm_subscription)
                        .with_topic_arn(&self.topic_arn),
                )
            }
            #[cfg(feature = "resend")]
            "resend" => {
                if self.secret.trim().is_empty() {
                    return Err(MailboxError::Configuration(
                        "MAILBOX_SECRET is required for the resend provider",
                    ));
                }
                Arc::new(crate::drivers::Resend::new(&self.secret)?)
            }
            #[cfg(not(all(
                feature = "mailgun",
                feature = "postmark",
                feature = "sendgrid",
                feature = "ses",
                feature = "resend"
            )))]
            "mailgun" | "postmark" | "sendgrid" | "ses" | "resend" => {
                return Err(MailboxError::Configuration(
                    "the configured mailbox provider feature is not enabled",
                ));
            }
            _ => {
                return Err(MailboxError::Configuration(
                    "unknown MAILBOX_PROVIDER: use mailgun, postmark, sendgrid, ses, or resend",
                ));
            }
        };
        Ok(Some(driver))
    }

    /// The size limits from configuration.
    #[must_use]
    pub fn limits(&self) -> Limits {
        Limits {
            max_payload_bytes: self.max_payload_bytes,
            max_attachment_bytes: self.max_attachment_bytes,
            ..Limits::default()
        }
        .clamped()
    }

    /// The endpoint path, validated to a plain absolute path.
    ///
    /// # Errors
    ///
    /// [`MailboxError::Configuration`] for a path with a query,
    /// fragment, whitespace, or traversal segment.
    pub fn endpoint_path(&self) -> Result<String, MailboxError> {
        let path = self.path.trim();
        if path.is_empty()
            || !path.starts_with('/')
            || path.len() > 256
            || path.contains(['?', '#'])
            || path.chars().any(|c| c.is_control() || c.is_whitespace())
            || path.split('/').any(|segment| segment == "..")
        {
            return Err(MailboxError::Configuration(
                "MAILBOX_PATH must be a plain absolute path",
            ));
        }
        Ok(path.to_string())
    }
}
