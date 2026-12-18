//! Configuration: the relying party identity every ceremony is bound
//! to. The RP ID and the allowed origins are the security boundary of
//! WebAuthn, so both are validated fail-closed at boot.

use laravel::config::Section;

use crate::error::PasskeyError;

/// How strongly the authenticator must verify the user (PIN,
/// biometric) during a ceremony.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserVerification {
    /// The authenticator must verify the user, and a response
    /// without the user-verified flag is refused. The default, and
    /// the right setting for passwordless login: presence alone
    /// proves someone holds the device, not that it is the owner.
    Required,
    /// Ask for verification but accept presence only. Only for
    /// second-factor use next to a password.
    Preferred,
}

impl UserVerification {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Preferred => "preferred",
        }
    }
}

/// Configuration for the passkeys package, read from the environment.
///
/// Set `PASSKEYS_RP_ID` to your registrable domain (`example.com`,
/// no scheme, no port) and `PASSKEYS_ORIGINS` to the exact origins
/// your pages are served from (`https://example.com`, comma separated
/// for several). Every origin host must be the RP ID or a subdomain
/// of it, and HTTPS is required except on `localhost`. With neither
/// set the application boots and ceremonies fail closed; with only
/// one set the boot fails, because a half-configured relying party
/// is a mistake, not a mode.
#[derive(Clone, Section)]
pub struct PasskeysConfig {
    /// The relying party ID: the domain passkeys are bound to.
    /// Changing it later orphans every registered credential.
    #[env("PASSKEYS_RP_ID", default = "")]
    pub rp_id: String,

    /// The name authenticators show for this application. Empty
    /// uses `Passkeys`.
    #[env("PASSKEYS_RP_NAME", default = "")]
    pub rp_name: String,

    /// Comma separated exact origins allowed to run ceremonies,
    /// such as `https://example.com,https://www.example.com`.
    #[env("PASSKEYS_ORIGINS", default = "")]
    pub origins: String,

    /// How long the browser gives the user to complete a ceremony,
    /// in milliseconds. Sent to the authenticator as the timeout.
    #[env("PASSKEYS_TIMEOUT_MS", default = 60000)]
    pub timeout_ms: u64,

    /// How long a challenge stays valid on the server, in seconds.
    /// Challenges are single-use regardless of this window.
    #[env("PASSKEYS_CHALLENGE_TTL_SECONDS", default = 300)]
    pub challenge_ttl_seconds: u64,

    /// `required` (default) or `preferred`. See
    /// [`UserVerification`].
    #[env("PASSKEYS_USER_VERIFICATION", default = "required")]
    pub user_verification: String,

    /// The most credentials one account may register.
    #[env("PASSKEYS_MAX_CREDENTIALS_PER_USER", default = 10)]
    pub max_credentials_per_user: usize,
}

/// A validated relying party, ready to run ceremonies.
#[derive(Debug, Clone)]
pub(crate) struct RelyingParty {
    pub(crate) rp_id: String,
    pub(crate) rp_name: String,
    /// Normalized serialized origins, exactly as a browser reports
    /// them in `clientDataJSON`.
    pub(crate) origins: Vec<String>,
    pub(crate) timeout_ms: u64,
    pub(crate) challenge_ttl_seconds: u64,
    pub(crate) user_verification: UserVerification,
    pub(crate) max_credentials_per_user: usize,
}

impl PasskeysConfig {
    /// Whether a relying party is configured at all. Both halves
    /// unset means the package is installed but not switched on.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.rp_id.trim().is_empty() || !self.origins.trim().is_empty()
    }

    /// Validate and normalize. `Ok(None)` means not configured.
    ///
    /// # Errors
    ///
    /// Returns [`PasskeyError::InvalidConfiguration`] naming the
    /// first unsafe setting.
    pub(crate) fn validate(&self) -> Result<Option<RelyingParty>, PasskeyError> {
        let bad = |message: &str| Err(PasskeyError::InvalidConfiguration(message.to_owned()));
        if !self.is_configured() {
            return Ok(None);
        }
        let rp_id = self.rp_id.trim().to_ascii_lowercase();
        if rp_id.is_empty() {
            return bad("PASSKEYS_ORIGINS is set but PASSKEYS_RP_ID is empty");
        }
        if self.origins.trim().is_empty() {
            return bad("PASSKEYS_RP_ID is set but PASSKEYS_ORIGINS is empty");
        }
        if !is_valid_rp_id(&rp_id) {
            return bad(
                "PASSKEYS_RP_ID must be a domain such as example.com (no scheme, port, path, or IP address; punycode for internationalized names)",
            );
        }
        let mut origins = Vec::new();
        for raw in self.origins.split(',') {
            let raw = raw.trim();
            if raw.is_empty() {
                return bad("PASSKEYS_ORIGINS contains an empty origin");
            }
            match normalize_origin(raw, &rp_id) {
                Some(origin) => {
                    if !origins.contains(&origin) {
                        origins.push(origin);
                    }
                }
                None => {
                    return bad(
                        "every PASSKEYS_ORIGINS entry must be an https origin (http only on localhost) whose host is PASSKEYS_RP_ID or a subdomain of it, with no path, query, or credentials",
                    );
                }
            }
        }
        if origins.len() > 16 {
            return bad("PASSKEYS_ORIGINS allows at most 16 origins");
        }
        let rp_name = self.rp_name.trim();
        if rp_name.len() > 128 || rp_name.chars().any(char::is_control) {
            return bad("PASSKEYS_RP_NAME must be at most 128 bytes with no control characters");
        }
        if !(5_000..=600_000).contains(&self.timeout_ms) {
            return bad("PASSKEYS_TIMEOUT_MS must be between 5000 and 600000");
        }
        if !(30..=3600).contains(&self.challenge_ttl_seconds) {
            return bad("PASSKEYS_CHALLENGE_TTL_SECONDS must be between 30 and 3600");
        }
        let user_verification = match self.user_verification.trim().to_ascii_lowercase().as_str() {
            "required" => UserVerification::Required,
            "preferred" => UserVerification::Preferred,
            _ => return bad("PASSKEYS_USER_VERIFICATION must be required or preferred"),
        };
        if !(1..=100).contains(&self.max_credentials_per_user) {
            return bad("PASSKEYS_MAX_CREDENTIALS_PER_USER must be between 1 and 100");
        }
        Ok(Some(RelyingParty {
            rp_id,
            rp_name: if rp_name.is_empty() {
                "Passkeys".to_owned()
            } else {
                rp_name.to_owned()
            },
            origins,
            timeout_ms: self.timeout_ms,
            challenge_ttl_seconds: self.challenge_ttl_seconds,
            user_verification,
            max_credentials_per_user: self.max_credentials_per_user,
        }))
    }
}

fn is_valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_valid_rp_id(rp_id: &str) -> bool {
    if rp_id == "localhost" {
        return true;
    }
    if rp_id.len() > 253 || !rp_id.is_ascii() || rp_id.ends_with('.') {
        return false;
    }
    // An IP address is never a valid RP ID, and an all-numeric final
    // label means someone passed one (or a fragment of one).
    let labels: Vec<&str> = rp_id.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if labels
        .last()
        .is_some_and(|last| last.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    labels.iter().all(|label| is_valid_label(label))
}

/// Parse and normalize one origin, checking it belongs to the RP ID.
/// Returns the serialized form a browser reports: default ports
/// removed, scheme and host lowercase, no trailing slash.
fn normalize_origin(raw: &str, rp_id: &str) -> Option<String> {
    if !raw.is_ascii() || raw.chars().any(char::is_control) || raw.contains(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    // No credentials, path, query, or fragment. A single trailing
    // slash is tolerated and removed.
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', '\\']) {
        return None;
    }
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port)) => {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let port: u32 = port.parse().ok()?;
            if port == 0 || port > 65_535 {
                return None;
            }
            (host, Some(port))
        }
        None => (rest, None),
    };
    let host = host.to_ascii_lowercase();
    if host.ends_with('.') || host.is_empty() {
        return None;
    }
    let is_localhost = host == "localhost";
    if scheme == "http" && !is_localhost {
        return None;
    }
    if is_localhost {
        if rp_id != "localhost" {
            return None;
        }
    } else {
        if !is_valid_rp_id(&host) {
            return None;
        }
        if host != rp_id && !host.ends_with(&format!(".{rp_id}")) {
            return None;
        }
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    match port {
        Some(port) if port != default_port => Some(format!("{scheme}://{host}:{port}")),
        _ => Some(format!("{scheme}://{host}")),
    }
}
