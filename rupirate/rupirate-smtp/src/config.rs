use std::time::Duration;

use laravel::config::Section;

use crate::error::SmtpError;
use crate::settings::{AuthMechanism, SmtpSettings, TlsMode};

/// Configuration for the SMTP package, read from the environment.
///
/// The variable names follow Laravel PHP's mail configuration, so an
/// existing `.env` carries over: set `MAIL_MAILER=smtp`, `MAIL_HOST`,
/// `MAIL_PORT`, `MAIL_USERNAME`, `MAIL_PASSWORD`, and
/// `MAIL_ENCRYPTION` (`tls` for STARTTLS, `ssl` for implicit TLS,
/// `none` for a local development server). The `MAIL_SMTP_*`
/// variables are this package's additions.
///
/// Applications override the section in `src/config/` like any other
/// section, or give one mailer its own
/// [`SmtpSettings`](crate::SmtpSettings) with
/// [`SmtpMailer::config`](crate::SmtpMailer::config).
///
/// There is deliberately no `Debug` implementation: the section holds
/// the password.
#[derive(Clone, Section)]
pub struct SmtpConfig {
    /// The SMTP server hostname or IP address.
    #[env("MAIL_HOST", default = "127.0.0.1")]
    pub host: String,

    /// The SMTP server port. `0` means the conventional port for the
    /// encryption mode (587 for `tls`, 465 for `ssl`, 25 for `none`).
    #[env("MAIL_PORT", default = 0)]
    pub port: u16,

    /// The AUTH username. Empty means no authentication.
    #[env("MAIL_USERNAME", default = "")]
    pub username: String,

    /// The AUTH password, or the OAuth access token for XOAUTH2.
    #[env("MAIL_PASSWORD", default = "")]
    pub password: String,

    /// `tls` (STARTTLS), `ssl` (implicit TLS), or `none`. The mode
    /// is required, never a preference: if the server cannot do it,
    /// sending fails instead of downgrading to plaintext.
    #[env("MAIL_ENCRYPTION", default = "tls")]
    pub encryption: String,

    /// The AUTH mechanism: `auto`, `plain`, `login`, `cram-md5`, or
    /// `xoauth2`.
    #[env("MAIL_AUTH", default = "auto")]
    pub auth: String,

    /// The domain sent in `EHLO`. Set it to your application's
    /// public hostname in production; empty sends `localhost`.
    #[env("MAIL_EHLO_DOMAIN", default = "")]
    pub ehlo_domain: String,

    /// How long connecting, and each command reply, may take, in
    /// seconds.
    #[env("MAIL_SMTP_TIMEOUT", default = 30)]
    pub timeout_seconds: u64,

    /// Whether one connection is kept and reused across sends.
    #[env("MAIL_SMTP_REUSE", default = true)]
    pub reuse_connections: bool,

    /// Whether the server's TLS certificate is verified. Turning
    /// this off accepts any certificate; it exists for local
    /// development servers with self-signed certificates.
    #[env("MAIL_SMTP_VERIFY_TLS", default = true)]
    pub verify_tls: bool,

    /// Allow credentials over plaintext to a non-loopback host. Off
    /// by default; see
    /// [`SmtpSettings::allow_insecure_auth`](crate::SmtpSettings::allow_insecure_auth).
    #[env("MAIL_SMTP_ALLOW_INSECURE_AUTH", default = false)]
    pub allow_insecure_auth: bool,

    /// The largest message, MIME included, in bytes.
    #[env("MAIL_SMTP_MAX_MESSAGE_BYTES", default = 33554432)]
    pub max_message_bytes: usize,
}

impl SmtpConfig {
    /// Turn the section into validated settings. A username without
    /// a password (or the reverse) is an error, not a silent
    /// unauthenticated send.
    pub fn settings(&self) -> Result<SmtpSettings, SmtpError> {
        let mut settings = SmtpSettings::new(self.host.clone())
            .tls(TlsMode::parse(&self.encryption)?)
            .auth(AuthMechanism::parse(&self.auth)?)
            .timeout(Duration::from_secs(self.timeout_seconds))
            .reuse_connections(self.reuse_connections)
            .verify_tls(self.verify_tls)
            .allow_insecure_auth(self.allow_insecure_auth)
            .max_message_bytes(self.max_message_bytes);
        if self.port != 0 {
            settings = settings.port(self.port);
        }
        if !self.ehlo_domain.trim().is_empty() {
            settings = settings.ehlo_domain(self.ehlo_domain.trim());
        }
        match (self.username.is_empty(), self.password.is_empty()) {
            (true, true) => {}
            (false, false) => {
                settings = settings.credentials(self.username.clone(), self.password.clone());
            }
            (false, true) => {
                return Err(SmtpError::config(
                    "MAIL_USERNAME is set but MAIL_PASSWORD is empty",
                ));
            }
            (true, false) => {
                return Err(SmtpError::config(
                    "MAIL_PASSWORD is set but MAIL_USERNAME is empty",
                ));
            }
        }
        settings.validate()?;
        Ok(settings)
    }
}
