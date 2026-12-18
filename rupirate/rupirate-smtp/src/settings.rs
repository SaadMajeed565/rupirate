use std::fmt;
use std::time::Duration;

use crate::error::SmtpError;

/// How the connection to the SMTP server is encrypted.
///
/// The mode is a requirement, never a preference: when it asks for TLS
/// and the server cannot provide it, sending fails instead of falling
/// back to plaintext. That is the TLS downgrade protection — a server
/// (or a machine in the middle) that strips the `STARTTLS` extension
/// gets an error, not your password.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsMode {
    /// No encryption. Only sensible for a local development server
    /// (Mailpit, MailHog) or a trusted private network. Credentials
    /// are refused on a plaintext connection to a non-loopback host
    /// unless you explicitly allow it.
    None,
    /// Plaintext connect, then upgrade with `STARTTLS` before any
    /// credential or message is sent. The usual submission mode on
    /// port 587, and the default.
    #[default]
    StartTls,
    /// TLS from the first byte (SMTPS), the usual mode on port 465.
    ImplicitTls,
}

impl TlsMode {
    /// Parse the `MAIL_ENCRYPTION` spelling Laravel PHP uses, plus the
    /// explicit names: `tls`/`starttls`, `ssl`/`implicit`, and
    /// `none`/empty for plaintext. Anything else is an error, so a
    /// typo cannot silently downgrade the connection.
    pub fn parse(value: &str) -> Result<Self, SmtpError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "none" | "plain" => Ok(Self::None),
            "tls" | "starttls" => Ok(Self::StartTls),
            "ssl" | "implicit" | "smtps" => Ok(Self::ImplicitTls),
            other => Err(SmtpError::config(format!(
                "unknown MAIL_ENCRYPTION value `{other}`; use `tls`, `ssl`, or `none`"
            ))),
        }
    }

    /// The conventional port for this mode: 25, 587, or 465.
    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::None => 25,
            Self::StartTls => 587,
            Self::ImplicitTls => 465,
        }
    }

    /// Whether this mode encrypts the connection before credentials
    /// or message data are sent.
    #[must_use]
    pub const fn is_encrypted(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Which SMTP AUTH mechanism to use when credentials are set.
///
/// `Auto` picks the strongest mechanism the server advertises, in the
/// order PLAIN, LOGIN, CRAM-MD5. XOAUTH2 is never picked by `Auto`,
/// because its "password" is an OAuth access token, not a password;
/// select it explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthMechanism {
    /// PLAIN if offered, else LOGIN, else CRAM-MD5.
    #[default]
    Auto,
    /// `AUTH PLAIN` (RFC 4616). Send only over TLS, which this crate
    /// enforces for non-loopback hosts.
    Plain,
    /// `AUTH LOGIN`, the two-step username/password exchange some
    /// older servers still require.
    Login,
    /// `AUTH CRAM-MD5` (RFC 2195): the password itself never crosses
    /// the wire, only an HMAC-MD5 of the server challenge.
    CramMd5,
    /// `AUTH XOAUTH2` (Google/Microsoft): the password field holds an
    /// OAuth 2.0 access token, sent as a bearer token.
    XOAuth2,
}

impl AuthMechanism {
    /// Parse the `MAIL_AUTH` spelling: `auto`, `plain`, `login`,
    /// `cram-md5`, or `xoauth2`. Anything else is an error.
    pub fn parse(value: &str) -> Result<Self, SmtpError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Ok(Self::Auto),
            "plain" => Ok(Self::Plain),
            "login" => Ok(Self::Login),
            "cram-md5" | "cram_md5" => Ok(Self::CramMd5),
            "xoauth2" => Ok(Self::XOAuth2),
            other => Err(SmtpError::config(format!(
                "unknown MAIL_AUTH value `{other}`; use `auto`, `plain`, `login`, `cram-md5`, or `xoauth2`"
            ))),
        }
    }

    /// The wire name of the mechanism, as advertised in `EHLO`.
    #[must_use]
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Plain => "PLAIN",
            Self::Login => "LOGIN",
            Self::CramMd5 => "CRAM-MD5",
            Self::XOAuth2 => "XOAUTH2",
        }
    }
}

/// The username and password (or XOAUTH2 access token) for AUTH.
///
/// The `Debug` output never includes the password, and error messages
/// from this crate scrub it out even if a server echoes it back.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    username: String,
    password: String,
}

impl Credentials {
    /// Credentials for `username`. For XOAUTH2, `password` is the
    /// OAuth access token.
    pub fn new(username: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            username: username.into(),
            password: password.into(),
        }
    }

    /// The username.
    #[must_use]
    pub fn username(&self) -> &str {
        &self.username
    }

    pub(crate) fn password(&self) -> &str {
        &self.password
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"[redacted]")
            .finish()
    }
}

/// Everything needed to reach one SMTP server.
///
/// This is the per-mailer settings type: give one to a mailer with
/// [`SmtpMailer::config`](crate::SmtpMailer::config) when several
/// mailers send through different servers, or let the provider build
/// it from the `MAIL_*` environment variables for the default `smtp`
/// mailer. Build it with [`SmtpSettings::new`] and the builder
/// methods, then hand it over; [`SmtpTransport::new`](crate::SmtpTransport::new)
/// validates it and fails fast on a bad value.
#[derive(Clone)]
pub struct SmtpSettings {
    host: String,
    port: Option<u16>,
    tls: TlsMode,
    credentials: Option<Credentials>,
    auth: AuthMechanism,
    ehlo_domain: String,
    timeout: Duration,
    reuse_connections: bool,
    verify_tls: bool,
    tls_server_name: Option<String>,
    tls_ca_pem: Option<Vec<u8>>,
    allow_insecure_auth: bool,
    max_message_bytes: usize,
}

/// Default cap on one message, MIME included: 32 MiB. The framework
/// already caps attachments at 25 MiB; this leaves room for encoding.
pub const DEFAULT_MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

impl SmtpSettings {
    /// Settings for `host` with the defaults: STARTTLS on port 587, no
    /// credentials, automatic AUTH, a 30 second timeout, connection
    /// reuse on, and TLS certificates verified against the Mozilla
    /// root store.
    pub fn new(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: None,
            tls: TlsMode::StartTls,
            credentials: None,
            auth: AuthMechanism::Auto,
            ehlo_domain: "localhost".into(),
            timeout: Duration::from_secs(30),
            reuse_connections: true,
            verify_tls: true,
            tls_server_name: None,
            tls_ca_pem: None,
            allow_insecure_auth: false,
            max_message_bytes: DEFAULT_MAX_MESSAGE_BYTES,
        }
    }

    /// Set the port. Without this, the port follows the TLS mode
    /// (587 for STARTTLS, 465 for implicit TLS, 25 for plaintext).
    #[must_use]
    pub const fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Set the TLS mode. It is a requirement: if the server cannot
    /// provide it, sending fails rather than downgrading.
    #[must_use]
    pub const fn tls(mut self, tls: TlsMode) -> Self {
        self.tls = tls;
        self
    }

    /// Authenticate with this username and password (or, for
    /// XOAUTH2, access token).
    #[must_use]
    pub fn credentials(mut self, username: impl Into<String>, password: impl Into<String>) -> Self {
        self.credentials = Some(Credentials::new(username, password));
        self
    }

    /// Set credentials built elsewhere.
    #[must_use]
    pub fn with_credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Choose the AUTH mechanism instead of `Auto`.
    #[must_use]
    pub const fn auth(mut self, auth: AuthMechanism) -> Self {
        self.auth = auth;
        self
    }

    /// The domain sent in `EHLO`. Servers may check it; set it to
    /// your application's public hostname in production. An IP
    /// literal in brackets, such as `[203.0.113.7]`, is also valid.
    #[must_use]
    pub fn ehlo_domain(mut self, domain: impl Into<String>) -> Self {
        self.ehlo_domain = domain.into();
        self
    }

    /// How long connecting, and each command reply, may take.
    /// The default is 30 seconds.
    #[must_use]
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Whether one connection is kept and reused across sends
    /// (validated with `RSET` before each reuse). On by default;
    /// turn it off for a server that dislikes long-lived connections.
    #[must_use]
    pub const fn reuse_connections(mut self, reuse: bool) -> Self {
        self.reuse_connections = reuse;
        self
    }

    /// Verify the server's TLS certificate. On by default.
    ///
    /// Turning this off accepts any certificate, including a
    /// man-in-the-middle's. It exists for local development servers
    /// with self-signed certificates; never disable it in production.
    #[must_use]
    pub const fn verify_tls(mut self, verify: bool) -> Self {
        self.verify_tls = verify;
        self
    }

    /// The name the TLS certificate must be valid for, when it
    /// differs from the host you connect to (for example connecting
    /// to an IP whose certificate names the hostname).
    #[must_use]
    pub fn tls_server_name(mut self, name: impl Into<String>) -> Self {
        self.tls_server_name = Some(name.into());
        self
    }

    /// Trust these PEM-encoded CA certificates instead of the
    /// Mozilla root store, for an internal server with a private CA.
    /// Verification stays on; only the trust anchor changes.
    #[must_use]
    pub fn tls_ca_pem(mut self, pem: impl Into<Vec<u8>>) -> Self {
        self.tls_ca_pem = Some(pem.into());
        self
    }

    /// Allow sending credentials over a plaintext connection to a
    /// non-loopback host. Off by default, because PLAIN and LOGIN
    /// put the password on the wire in base64, which is not
    /// encryption. Loopback hosts never need this.
    #[must_use]
    pub const fn allow_insecure_auth(mut self, allow: bool) -> Self {
        self.allow_insecure_auth = allow;
        self
    }

    /// Cap one message at this many bytes, MIME included. A larger
    /// message fails before connecting. The default is 32 MiB.
    #[must_use]
    pub const fn max_message_bytes(mut self, bytes: usize) -> Self {
        self.max_message_bytes = bytes;
        self
    }

    /// The host to connect to.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port to connect to: the explicit port, or the TLS mode's
    /// conventional port.
    #[must_use]
    pub fn port_number(&self) -> u16 {
        self.port.unwrap_or_else(|| self.tls.default_port())
    }

    /// The TLS mode.
    #[must_use]
    pub const fn tls_mode(&self) -> TlsMode {
        self.tls
    }

    /// The credentials, if any.
    #[must_use]
    pub const fn credentials_ref(&self) -> Option<&Credentials> {
        self.credentials.as_ref()
    }

    /// The AUTH mechanism choice.
    #[must_use]
    pub const fn auth_mechanism(&self) -> AuthMechanism {
        self.auth
    }

    /// The `EHLO` domain.
    #[must_use]
    pub fn ehlo(&self) -> &str {
        &self.ehlo_domain
    }

    /// The connect and per-reply timeout.
    #[must_use]
    pub const fn timeout_duration(&self) -> Duration {
        self.timeout
    }

    /// Whether connections are reused across sends.
    #[must_use]
    pub const fn reuses_connections(&self) -> bool {
        self.reuse_connections
    }

    /// Whether TLS certificates are verified.
    #[must_use]
    pub const fn verifies_tls(&self) -> bool {
        self.verify_tls
    }

    /// The TLS server name override, if any.
    #[must_use]
    pub fn tls_name(&self) -> Option<&str> {
        self.tls_server_name.as_deref()
    }

    /// The custom CA bundle in PEM form, if any.
    #[must_use]
    pub fn tls_ca(&self) -> Option<&[u8]> {
        self.tls_ca_pem.as_deref()
    }

    /// Whether plaintext AUTH to a non-loopback host is allowed.
    #[must_use]
    pub const fn allows_insecure_auth(&self) -> bool {
        self.allow_insecure_auth
    }

    /// The message size cap in bytes.
    #[must_use]
    pub const fn message_byte_cap(&self) -> usize {
        self.max_message_bytes
    }

    /// Whether the host is this machine: `localhost`, a `127.0.0.0/8`
    /// address, or `::1`. Plaintext AUTH is allowed to loopback
    /// without the explicit opt-in.
    #[must_use]
    pub fn host_is_loopback(&self) -> bool {
        let host = self.host.trim().trim_matches(['[', ']']);
        if host.eq_ignore_ascii_case("localhost") {
            return true;
        }
        match host.parse::<std::net::IpAddr>() {
            Ok(ip) => ip.is_loopback(),
            Err(_) => false,
        }
    }

    /// Check every value and fail with a clear message on the first
    /// problem. [`SmtpTransport::new`](crate::SmtpTransport::new)
    /// calls this, so a bad setting fails when the transport is
    /// built, not halfway through a send.
    pub fn validate(&self) -> Result<(), SmtpError> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err(SmtpError::config("SMTP host is empty; set MAIL_HOST"));
        }
        if host != self.host || !valid_host(host) {
            return Err(SmtpError::config(format!(
                "SMTP host `{}` is not a hostname or IP address",
                scrub_for_message(host)
            )));
        }
        if self.port == Some(0) {
            return Err(SmtpError::config("SMTP port is 0; set MAIL_PORT"));
        }
        if self.timeout.is_zero() || self.timeout > Duration::from_secs(600) {
            return Err(SmtpError::config(
                "SMTP timeout must not be zero or over 600 seconds",
            ));
        }
        if self.max_message_bytes == 0 {
            return Err(SmtpError::config("SMTP max message size is 0"));
        }
        validate_ehlo_domain(&self.ehlo_domain)?;
        if let Some(name) = &self.tls_server_name {
            if !valid_host(name.trim_end_matches('.')) {
                return Err(SmtpError::config(
                    "TLS server name is not a hostname or IP address",
                ));
            }
        }
        if let Some(credentials) = &self.credentials {
            if credentials.username().is_empty() {
                return Err(SmtpError::config(
                    "SMTP username is empty; set MAIL_USERNAME or remove the credentials",
                ));
            }
            if credentials.password().is_empty() {
                return Err(SmtpError::config(
                    "SMTP password is empty; set MAIL_PASSWORD or remove the credentials",
                ));
            }
            // A CR or LF in a credential would inject extra protocol
            // commands into the AUTH exchange.
            for value in [credentials.username(), credentials.password()] {
                if value.chars().any(|c| c.is_control()) {
                    return Err(SmtpError::config(
                        "SMTP credentials must not contain control characters",
                    ));
                }
            }
            if !self.tls.is_encrypted() && !self.host_is_loopback() && !self.allow_insecure_auth {
                return Err(SmtpError::config(format!(
                    "refusing to send SMTP credentials in plaintext to {}; \
                     use MAIL_ENCRYPTION=tls or ssl, or explicitly allow insecure auth",
                    self.host
                )));
            }
        }
        Ok(())
    }
}

/// A hostname, an IP address, or a bracketed IP literal. Underscores
/// are allowed because internal names use them; anything that could
/// smuggle a port, a path, or a protocol command is not.
fn valid_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return inner.parse::<std::net::IpAddr>().is_ok();
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['.', '-'])
        && !host.ends_with('.')
        && !host.contains("..")
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
}

fn validate_ehlo_domain(domain: &str) -> Result<(), SmtpError> {
    let invalid = || {
        SmtpError::config(format!(
            "EHLO domain `{}` is not a hostname or [IP] literal",
            scrub_for_message(domain)
        ))
    };
    if domain.is_empty() || domain.len() > 255 {
        return Err(invalid());
    }
    if let Some(inner) = domain.strip_prefix('[').and_then(|d| d.strip_suffix(']')) {
        // [203.0.113.7] or [IPv6:2001:db8::1]
        let ip = inner.strip_prefix("IPv6:").unwrap_or(inner);
        if ip.parse::<std::net::IpAddr>().is_err() {
            return Err(invalid());
        }
        return Ok(());
    }
    if domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
        || !domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
    {
        return Err(invalid());
    }
    Ok(())
}

/// Keep a user-supplied value printable and short in an error message.
pub(crate) fn scrub_for_message(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .take(80)
        .collect()
}

impl fmt::Debug for SmtpSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpSettings")
            .field("host", &self.host)
            .field("port", &self.port_number())
            .field("tls", &self.tls)
            .field("credentials", &self.credentials)
            .field("auth", &self.auth)
            .field("ehlo_domain", &self.ehlo_domain)
            .field("timeout", &self.timeout)
            .field("reuse_connections", &self.reuse_connections)
            .field("verify_tls", &self.verify_tls)
            .field("allow_insecure_auth", &self.allow_insecure_auth)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tls_spellings_parse_and_typos_fail() {
        assert_eq!(TlsMode::parse("tls").unwrap(), TlsMode::StartTls);
        assert_eq!(TlsMode::parse("SSL").unwrap(), TlsMode::ImplicitTls);
        assert_eq!(TlsMode::parse("").unwrap(), TlsMode::None);
        assert_eq!(TlsMode::parse("none").unwrap(), TlsMode::None);
        assert!(TlsMode::parse("start-tls-please").is_err());
    }

    #[test]
    fn port_follows_tls_mode() {
        assert_eq!(SmtpSettings::new("mail.example.com").port_number(), 587);
        assert_eq!(
            SmtpSettings::new("mail.example.com")
                .tls(TlsMode::ImplicitTls)
                .port_number(),
            465
        );
        assert_eq!(
            SmtpSettings::new("127.0.0.1")
                .tls(TlsMode::None)
                .port(1025)
                .port_number(),
            1025
        );
    }

    #[test]
    fn plaintext_credentials_to_remote_host_are_refused() {
        let settings = SmtpSettings::new("mail.example.com")
            .tls(TlsMode::None)
            .credentials("user", "secret");
        assert!(settings.validate().is_err());
        let allowed = settings.allow_insecure_auth(true);
        assert!(allowed.validate().is_ok());
        let local = SmtpSettings::new("127.0.0.1")
            .tls(TlsMode::None)
            .credentials("user", "secret");
        assert!(local.validate().is_ok());
    }

    #[test]
    fn debug_never_shows_the_password() {
        let settings = SmtpSettings::new("mail.example.com").credentials("user", "hunter2-secret");
        let debug = format!("{settings:?}");
        assert!(!debug.contains("hunter2-secret"), "{debug}");
        assert!(debug.contains("[redacted]"));
    }

    #[test]
    fn injection_shaped_values_are_refused() {
        assert!(SmtpSettings::new("mail.example.com\r\nMAIL FROM:<x@y.z>")
            .validate()
            .is_err());
        assert!(SmtpSettings::new("mail.example.com")
            .credentials("user\r\nDATA", "secret")
            .validate()
            .is_err());
        assert!(SmtpSettings::new("mail.example.com")
            .ehlo_domain("example.com\r\nQUIT")
            .validate()
            .is_err());
        assert!(SmtpSettings::new("mail.example.com")
            .ehlo_domain("[203.0.113.7]")
            .validate()
            .is_ok());
    }
}
