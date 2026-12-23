//! The [`Passport`] service: clients, codes, tokens, and scopes.
//!
//! Tokens are opaque random strings. Only their SHA-256 is stored, so
//! a stolen database dump doesn't hand out live tokens. An access
//! token's ID *is* that hash; refresh tokens and auth codes work the
//! same way.
//!
//! Token families (R-C1): every token pair belongs to a family, born
//! at the authorization-code exchange and surviving every rotation.
//! Presenting an already-rotated refresh token revokes the whole
//! family — the standard response to token theft. See
//! `design-passport-auth.md` for the design and the decisions behind
//! it (grace window, no burn on validation failure, PKCE defaults).

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use laravel::db;
use serde::Serialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::PassportConfig;
use crate::dpop::DpopProof;
use crate::models::{
    AccessToken, AccessTokenRow, AuditLogRow, AuthCodeRow, CibaRequestRow, Client,
    ClientAuthLockoutRow, ClientRow, Cnf, ConsentRow, DeviceCodeResponse, DeviceCodeRow,
    ParRequestRow, RefreshTokenRow, RegistrationTokenRow, TokenPair,
};

/// The longest token, code, or verifier the server will hash or look
/// up. Real values are 40–64 chars (PKCE verifiers at most 128); anything
/// longer is rejected before hashing, so an attacker cannot make the
/// server hash megabytes (R-L5).
pub(crate) const MAX_CREDENTIAL_LEN: usize = 128;
/// The longest JWT the server will verify. A real RS256 token is
/// ~500–1000 chars; 8192 is generous, and anything longer is rejected
/// before parsing, so an attacker cannot make the server parse
/// megabytes (R-L5, JWT form).
pub(crate) const MAX_JWT_LEN: usize = 8192;

/// HTTP client for server-side fetches to client-registered URIs
/// (JWKS, back-channel logout, CIBA notification). Registration
/// validates the URI is public https, but that validation is
/// worthless if the fetch then follows a redirect: a validated
/// public URI could 307 to an internal address, re-sending the
/// POST body (logout/notification tokens) to it. Redirects are
/// never followed and transport retries never re-send.
pub(crate) fn server_fetch_client() -> laravel::http::client::Client {
    use laravel::http::client;
    client::Client::new().configure_transport(|transport| {
        transport
            .redirect(client::reqwest::redirect::Policy::none())
            .retry(client::reqwest::retry::never())
    })
}

/// The longest client secret the server will hash.
const MAX_SECRET_LEN: usize = 256;
/// The longest client or token name.
const MAX_NAME_LEN: usize = 200;
/// The longest redirect URI.
const MAX_REDIRECT_URI_LEN: usize = 2048;
/// The longest single scope.
const MAX_SCOPE_LEN: usize = 64;
/// The longest free-text field a CIBA request stores (`login_hint`,
/// `binding_message`, `user_code`, `client_notification_token`):
/// unbounded input must not be stored.
const MAX_CIBA_FIELD_LEN: usize = 512;
/// The device flow's poll interval, in seconds (RFC 8628 §3.2):
/// a device must wait this long between polls.
const DEVICE_POLL_INTERVAL_SECONDS: i64 = 5;
/// How much a device's poll interval grows when it polls too fast
/// (RFC 8628 §3.5): the client must increase its interval by 5
/// seconds on `slow_down`, and the server enforces the new value.
const DEVICE_POLL_INTERVAL_STEP: i64 = 5;
/// The user code is 8 characters (RFC 8628 §6.1), shown as
/// `XXXX-XXXX`.
const USER_CODE_LEN: usize = 8;
/// The prefix of a pushed authorization `request_uri` (RFC 9126
/// §2.2). The random part after it is what is hashed and stored.
const PAR_REQUEST_URI_PREFIX: &str = "urn:ietf:params:oauth:request_uri:";
/// The alphabet a user code is drawn from: no 0/O or 1/I/l, so a
/// code read off a screen is not mis-typed (RFC 8628 §6.1).
const USER_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// A user code, as the device endpoint returns it: the 8 characters
/// grouped as `XXXX-XXXX`.
pub(crate) fn format_user_code(code: &str) -> String {
    let mut out = String::with_capacity(USER_CODE_LEN + 1);
    for (index, ch) in code.chars().enumerate() {
        if index == 4 {
            out.push('-');
        }
        out.push(ch);
    }
    out
}

/// A user code as the user typed it, normalized for lookup:
/// uppercased, with dashes and spaces ignored, so `wdjb-mjht` and
/// `WDJBMJHT` are the same code.
pub(crate) fn normalize_user_code(code: &str) -> String {
    code.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

/// A fresh user code: 8 characters from the restricted alphabet.
/// The alphabet has 32 symbols, so a random byte modulo 32 is
/// unbiased (256 is a multiple of 32).
fn generate_user_code() -> Result<String, PassportError> {
    let mut bytes = [0u8; USER_CODE_LEN];
    getrandom::fill(&mut bytes)
        .map_err(|error| PassportError::Storage(format!("randomness failed: {error}")))?;
    let code = bytes
        .iter()
        .map(|byte| USER_CODE_ALPHABET[(byte % 32) as usize] as char)
        .collect();
    Ok(code)
}

/// Seconds since the Unix epoch, right now.
///
/// Returns 0 on a pre-epoch clock (A-L3). That is fail-closed — every
/// token reads as expired — and loud: a clock before 1970 is an
/// operator error, and there is no later check that would catch it,
/// so the warning is logged here.
pub(crate) fn now_unix() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_secs() as i64,
        Err(_) => {
            log::warn!("passport: the system clock is before the Unix epoch; treating now as 0");
            0
        }
    }
}

/// The SHA-256 of a token, hex-encoded — what is stored and looked up.
pub(crate) fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Compare two byte strings without leaking, through timing, where
/// they first differ: every byte is always examined. Delegates to the
/// `subtle` crate, which returns `false` on a length mismatch — the
/// same behavior as the old hand-rolled copy. Used for client secrets
/// and PKCE verifiers.
/// Compare two byte strings in constant time, over their full length.
/// `pub(crate)` so the unit tests in `src/tests.rs` can exercise it
/// directly (the property — no early exit on the first differing byte —
/// is not observable through the public API).
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).unwrap_u8() == 1
}

/// Whether a held scope satisfies a required scope: an exact match,
/// a bare `*` (matches everything), or a namespace wildcard — a held
/// scope ending in `.*` matches any scope in that namespace
/// (`notes.*` matches `notes.read` and `notes.write`, but not
/// `billing.read` or `notes` itself).
pub(crate) fn scope_matches(held: &str, required: &str) -> bool {
    if held == "*" || held == required {
        return true;
    }
    if let Some(prefix) = held.strip_suffix(".*") {
        return required.starts_with(prefix) && required[prefix.len()..].starts_with('.');
    }
    false
}

/// Split a scope string on spaces or commas, dropping empties and
/// duplicates, in first-seen order.
pub(crate) fn split_scopes(scopes: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for scope in scopes.split([' ', ',']) {
        // Bounded: a scope list is a handful of names; tens of
        // thousands of entries only make every later membership
        // check quadratic.
        if out.len() >= 256 {
            break;
        }
        let scope = scope.trim();
        if !scope.is_empty() && !out.iter().any(|held| held == scope) {
            out.push(scope.to_owned());
        }
    }
    out
}

/// Parse `scope=description` pairs separated by commas
/// (`read=Read your data,write=Modify your data`). A pair without
/// `=` is ignored; surrounding whitespace is trimmed.
pub(crate) fn parse_scope_descriptions(value: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in value.split(',') {
        let Some((scope, description)) = pair.split_once('=') else {
            continue;
        };
        let scope = scope.trim();
        let description = description.trim();
        if !scope.is_empty() && !description.is_empty() {
            out.push((scope.to_owned(), description.to_owned()));
        }
    }
    out
}

/// The host of a URL (the part after `://`, before the next `/`,
/// `:`, `?`, or `#`), for the pairwise sector identifier fallback.
/// Returns an empty string when the URL has no host.
pub(crate) fn sector_host(uri: &str) -> String {
    let Some(rest) = uri.split_once("://").map(|(_, rest)| rest) else {
        return String::new();
    };
    let host = rest.split(['/', ':', '?', '#']).next().unwrap_or_default();
    host.to_owned()
}

/// A random token string, from the OS RNG. Fails instead of panicking
/// when the OS cannot provide random bytes (R-L4): the framework's
/// `laravel::str::random` panics on RNG failure, and its fallible
/// `try_random` is not re-exported at the top level, so this uses
/// `getrandom` directly with the same rejection sampling (bytes at or
/// above 248 would favor the first characters, so they are skipped)
/// and the same 62-character alphanumeric alphabet.
fn random_token(length: usize) -> Result<String, PassportError> {
    const ALPHABET: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    const LIMIT: u8 = 248;
    let mut string = String::with_capacity(length);
    let mut bytes = [0; 64];
    while string.len() < length {
        getrandom::fill(&mut bytes).map_err(|error| PassportError::Storage(error.to_string()))?;
        let missing = length - string.len();
        string.extend(
            bytes
                .iter()
                .filter(|&&byte| byte < LIMIT)
                .take(missing)
                .map(|&byte| char::from(ALPHABET[usize::from(byte % 62)])),
        );
    }
    Ok(string)
}

/// The expiry for a lifetime in minutes, saturating instead of
/// overflowing (A-L2): an absurd config value clamps to the far future
/// instead of wrapping negative and issuing instantly-expired (or
/// never-expiring) tokens. Returns `(expires_in_seconds, expires_at_unix)`.
/// Lifetimes are not range-validated anywhere, so an extreme per-client
/// lifetime saturates here to an effectively non-expiring token.
/// `pub(crate)` so the unit tests in `src/tests.rs` can exercise the
/// saturation directly.
pub(crate) fn expiry_unix(now: i64, minutes: u64) -> (u64, i64) {
    let seconds = minutes.saturating_mul(60).min(i64::MAX as u64);
    (seconds, now.saturating_add(seconds as i64))
}

/// A redirect URI is valid when it is an absolute URL the server will
/// send a code to: `https`, or `http` only on loopback (localhost,
/// 127.0.0.1, [::1], any port) for development, with no fragment (a
/// code appended after `#` never reaches the client) and no
/// whitespace. Dangerous schemes (`javascript:`, `data:`, `file:`,
/// `vbscript:`) and plain `http` to a non-loopback host are never
/// accepted. This is the strict check, used for the JWKS URI, the
/// logout URIs, and the sector identifier too. Client redirect URIs
/// go through [`valid_client_redirect_uri`] instead, which also
/// allows private-use schemes for public clients.
/// `pub(crate)` so the unit tests in `src/tests.rs` can exercise it
/// directly (the public API validates redirect URIs through
/// `create_client`, which is also covered by an integration test).
pub(crate) fn valid_redirect_uri(uri: &str) -> bool {
    // A redirect URI is https, or http on loopback (RFC 8252),
    // with a real authority: no userinfo, no backslash, no
    // controls or spaces, a well-formed host, and a numeric port
    // in range. Loose checks here are how a registered
    // `http://localhost/callback` ends up matching a URI whose
    // browser-visible host is the attacker's.
    if uri.is_empty()
        || uri.len() > 2048
        || uri.contains('#')
        || uri.chars().any(|c| c.is_control() || c == ' ' || c == '\\')
    {
        return false;
    }
    let (scheme, rest) = match uri.split_once("://") {
        Some(parts) => parts,
        None => return false,
    };
    if scheme != "https" && scheme != "http" {
        return false;
    }
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let (host, port) = if authority.starts_with('[') {
        // An IPv6 literal: `[::1]` or `[::1]:8080`.
        match authority.find(']') {
            Some(end) if end + 1 == authority.len() => (authority, None),
            Some(end) if authority[end + 1..].starts_with(':') => {
                (&authority[..=end], Some(&authority[end + 2..]))
            }
            _ => return false,
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if let Some(port) = port {
        if port.is_empty()
            || port.len() > 5
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port
                .parse::<u32>()
                .map(|n| n == 0 || n > 65_535)
                .unwrap_or(true)
        {
            return false;
        }
    }
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    if scheme == "http" && !loopback {
        return false;
    }
    if host.contains(':') {
        // An IPv6 literal: hex groups and colons only.
        return host
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// Whether `host` is a non-canonical numeric IPv4 form that some
/// resolvers still read as an address: a single number
/// (`2130706433`, `0x7f000001`, `0`), a short dotted form
/// (`127.1`), hex or leading-zero (octal) octets (`0x7f.0.0.1`,
/// `0177.0.0.1`). `IpAddr::parse` rejects all of these, so without
/// this check they would sail through as "hostnames" and the HTTP
/// client's resolver could still route them to loopback. A
/// canonical dotted quad is not flagged here; it is judged as an
/// address below.
fn noncanonical_numeric_host(host: &str) -> bool {
    let numeric_part = |part: &str| {
        if let Some(hex) = part.strip_prefix("0x") {
            !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
        } else {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
        }
    };
    let parts: Vec<&str> = host.split('.').collect();
    if !parts.iter().all(|part| numeric_part(part)) {
        return false;
    }
    // All-numeric: only a canonical dotted quad (four decimal
    // octets, no leading zeros, each in range) is a real address
    // literal; every other shape is refused.
    !(parts.len() == 4
        && parts.iter().all(|part| {
            !part.starts_with("0x")
                && (part.len() == 1 || !part.starts_with('0'))
                && part.parse::<u32>().is_ok_and(|n| n <= 255)
        }))
}

/// The IPv4 address embedded in a transition IPv6 form, when one
/// is present: IPv4-mapped (`::ffff:a.b.c.d`), IPv4-translated
/// (`::ffff:0:a.b.c.d`), IPv4-compatible (`::a.b.c.d`), the NAT64
/// well-known prefix (`64:ff9b::/96`), and 6to4 (`2002::/16`).
/// A translator could route these to the embedded address, so
/// they are judged by it (mirrors rupirate-webhook's destination
/// policy).
fn embedded_ipv4(v6: std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    let s = v6.segments();
    let from = |hi: u16, lo: u16| {
        std::net::Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8)
    };
    if let Some(v4) = v6.to_ipv4_mapped() {
        return Some(v4);
    }
    if s[0..5] == [0, 0, 0, 0, 0] && s[5] == 0 {
        // IPv4-compatible ::a.b.c.d (also covers :: and ::1).
        return Some(from(s[6], s[7]));
    }
    if s[0..4] == [0, 0, 0, 0] && s[4] == 0xffff && s[5] == 0 {
        return Some(from(s[6], s[7]));
    }
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return Some(from(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return Some(from(s[1], s[2]));
    }
    None
}

/// Whether an IPv4 literal is a public destination: not loopback,
/// private, link-local, multicast, broadcast, unspecified,
/// documentation, CGNAT, benchmarking, `192.0.0.0/24`, `0.0.0.0/8`,
/// or reserved (`240.0.0.0/4`).
fn ipv4_is_public(v4: std::net::Ipv4Addr) -> bool {
    !v4.is_loopback()
        && !v4.is_private()
        && !v4.is_link_local()
        && !v4.is_multicast()
        && !v4.is_broadcast()
        && !v4.is_unspecified()
        && !v4.is_documentation()
        && v4.octets()[0] != 0
        && v4.octets()[0] < 240
        && !(v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
        && !(v4.octets()[0] == 192 && v4.octets()[1] == 0 && v4.octets()[2] == 0)
        && !(v4.octets()[0] == 198 && (18..=19).contains(&v4.octets()[1]))
}

/// Whether an IPv6 literal is a public destination, judging
/// transition forms by their embedded IPv4 and refusing the
/// special ranges (ULA, link/site-local, local-use NAT64, Teredo,
/// documentation, benchmarking, ORCHID, SRv6, discard-only).
fn ipv6_is_public(v6: std::net::Ipv6Addr) -> bool {
    if let Some(v4) = embedded_ipv4(v6) {
        return ipv4_is_public(v4);
    }
    let s = v6.segments();
    !v6.is_loopback()
        && !v6.is_multicast()
        && !v6.is_unspecified()
        && (s[0] & 0xfe00) != 0xfc00
        && (s[0] & 0xffc0) != 0xfe80
        && (s[0] & 0xffc0) != 0xfec0
        && !(s[0] == 0x0064 && s[1] == 0xff9b && s[2] == 0x0001)
        && !(s[0] == 0x2001 && s[1] == 0x0db8)
        && !(s[0] == 0x2001 && s[1] == 0x0000)
        && !(s[0] == 0x2001 && s[1] == 0x0002)
        && !(s[0] == 0x2001 && (0x0010..=0x003f).contains(&s[1]))
        && s[0] != 0x5f00
        && !(s[0] == 0x0100 && s[1..4] == [0, 0, 0])
        && !(s[0] == 0x3fff && s[1] < 0x1000)
}

/// A URI the server itself will fetch or POST to (a client's
/// `jwks_uri`, backchannel logout URI, CIBA notification
/// endpoint, sector identifier): https only, and never a
/// loopback, private, link-local, or reserved literal host, so
/// dynamic registration cannot aim the server at its own
/// network (SSRF). A hostname that resolves to a private address
/// is the deployment's DNS policy; literal targets are refused
/// here.
pub(crate) fn valid_server_fetch_uri(uri: &str) -> bool {
    if !valid_redirect_uri(uri) || !uri.starts_with("https://") {
        return false;
    }
    let rest = &uri["https://".len()..];
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    let host = if authority.starts_with('[') {
        match authority.find(']') {
            Some(end) => &authority[..=end],
            None => return false,
        }
    } else {
        authority
            .rsplit_once(':')
            .map(|(host, _)| host)
            .unwrap_or(authority)
    };
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
        .to_ascii_lowercase();
    // A trailing dot is the same host (`localhost.` resolves to
    // loopback), so it is stripped before every check below.
    let host = host.trim_end_matches('.');
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
    {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => ipv4_is_public(v4),
            std::net::IpAddr::V6(v6) => ipv6_is_public(v6),
        };
    }
    // Not an address literal: refuse non-canonical numeric forms
    // a resolver might still read as one, and single-label
    // intranet names.
    !noncanonical_numeric_host(host) && host.contains('.')
}

/// Whether `uri` is a valid redirect URI for a client (RFC 8252).
/// It accepts everything [`valid_redirect_uri`] accepts, plus
/// private-use (custom) schemes — but only for public clients, and
/// only reverse-domain style: the scheme must contain a dot, for
/// example `com.example.app:/callback`. Bare schemes such as
/// `myapp://` are rejected, because any app on the device can claim
/// them and intercept the code; a reverse-domain scheme is unique by
/// construction. Confidential clients never get a custom scheme: a
/// secret inside an app whose scheme any other app can claim is not
/// a secret.
pub(crate) fn valid_client_redirect_uri(uri: &str, is_public: bool) -> bool {
    if valid_redirect_uri(uri) {
        return true;
    }
    if !is_public {
        return false;
    }
    if uri.is_empty() || uri.len() > MAX_REDIRECT_URI_LEN {
        return false;
    }
    if uri.contains('#') || uri.chars().any(char::is_whitespace) {
        return false;
    }
    let Some(colon) = uri.find(':') else {
        return false;
    };
    let scheme = &uri[..colon];
    let rest = &uri[colon + 1..];
    if rest.is_empty() {
        return false;
    }
    if !scheme
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
    {
        return false;
    }
    if !scheme
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
    {
        return false;
    }
    if !scheme.contains('.') {
        return false;
    }
    // The scheme is known, and it is not a reserved one.
    !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "javascript" | "data" | "file" | "vbscript"
    )
}

/// Why an OAuth request failed, with the error code the token endpoint
/// answers with (RFC 6749 §5.2).
#[derive(Debug, thiserror::Error)]
pub enum PassportError {
    /// The client is unknown, revoked, or its secret doesn't match.
    #[error("invalid client: the client is unknown, revoked, or its secret doesn't match")]
    InvalidClient,
    /// The grant (code, refresh token) is unknown, used, or expired.
    #[error("invalid grant: {0}")]
    InvalidGrant(String),
    /// A requested scope isn't one the server grants.
    #[error("invalid scope: {0}")]
    InvalidScope(String),
    /// The grant type isn't one the server supports.
    #[error("unsupported grant type: {0}")]
    UnsupportedGrantType(String),
    /// The response type isn't one the server supports.
    #[error("unsupported response type: {0}")]
    UnsupportedResponseType(String),
    /// A required parameter is missing or malformed.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    /// The client isn't allowed this grant.
    #[error("unauthorized client: {0}")]
    UnauthorizedClient(String),
    /// The device authorization is still pending (RFC 8628 §3.5):
    /// the user has not approved it yet.
    #[error("authorization pending: {0}")]
    AuthorizationPending(String),
    /// A requested resource indicator is not one this server serves
    /// (RFC 8707 §2): the token endpoint answers `invalid_target`.
    #[error("invalid target: {0}")]
    InvalidTarget(String),
    /// The requested token type isn't one this server issues
    /// (RFC 8693 §2.2.1): the token endpoint answers
    /// `unsupported_token_type`.
    #[error("unsupported token type: {0}")]
    UnsupportedTokenType(String),
    /// The device polled faster than its interval (RFC 8628 §3.5).
    #[error("slow down: {0}")]
    SlowDown(String),
    /// The device code has expired (RFC 8628 §3.5).
    #[error("expired token: {0}")]
    ExpiredToken(String),
    /// The user denied the device authorization (RFC 8628 §3.5).
    #[error("access denied: {0}")]
    AccessDenied(String),
    /// A DPoP proof (RFC 9449 §4.3) is missing, malformed, or fails
    /// validation. The token endpoint answers `invalid_dpop_proof`
    /// (RFC 9449 §5); a resource server answers 401 with the same
    /// error (RFC 9449 §7).
    #[error("invalid DPoP proof: {0}")]
    InvalidDpopProof(String),
    /// The database (or another dependency) failed.
    #[error("storage error: {0}")]
    Storage(String),
}

impl From<laravel::Error> for PassportError {
    fn from(error: laravel::Error) -> Self {
        PassportError::Storage(error.to_string())
    }
}

impl PassportError {
    /// The HTTP status and OAuth error code for this failure.
    pub fn oauth_error(&self) -> (u16, &'static str) {
        match self {
            PassportError::InvalidClient => (401, "invalid_client"),
            PassportError::InvalidGrant(_) => (400, "invalid_grant"),
            PassportError::InvalidScope(_) => (400, "invalid_scope"),
            PassportError::UnsupportedGrantType(_) => (400, "unsupported_grant_type"),
            PassportError::UnsupportedResponseType(_) => (400, "unsupported_response_type"),
            PassportError::InvalidRequest(_) => (400, "invalid_request"),
            PassportError::UnauthorizedClient(_) => (400, "unauthorized_client"),
            PassportError::AuthorizationPending(_) => (400, "authorization_pending"),
            PassportError::SlowDown(_) => (400, "slow_down"),
            PassportError::ExpiredToken(_) => (400, "expired_token"),
            PassportError::AccessDenied(_) => (400, "access_denied"),
            PassportError::InvalidDpopProof(_) => (400, "invalid_dpop_proof"),
            PassportError::InvalidTarget(_) => (400, "invalid_target"),
            PassportError::UnsupportedTokenType(_) => (400, "unsupported_token_type"),
            PassportError::Storage(_) => (500, "server_error"),
        }
    }
}

/// One of the current user's tokens, as
/// [`Passport::list_user_tokens`] returns it for the user-facing
/// `GET /oauth/tokens` endpoint. The `id` is the token row id (the
/// SHA-256 of an opaque token, or the `jti` of a JWT token) — never
/// the token itself, which is shown only at issuance.
#[derive(Debug, Clone, serde::Serialize)]
pub struct UserTokenSummary {
    /// The token row id (what `revoke_user_token` takes).
    pub id: String,
    /// The client the token was issued to.
    pub client_id: i64,
    /// The client's display name, when the client still exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_name: Option<String>,
    /// The token's name, for personal access tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The scopes the token carries.
    pub scopes: Vec<String>,
    /// Unix seconds when the token expires, or `None` when it never
    /// does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

/// One client the user has authorized, as
/// [`Passport::list_authorized_clients`] returns it for the
/// user-facing `GET /oauth/authorized-apps` endpoint.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AuthorizedClientSummary {
    /// The client's id.
    pub client_id: i64,
    /// The client's display name.
    pub name: String,
    /// The scopes granted across the user's live tokens for it.
    pub scopes: Vec<String>,
    /// Unix seconds when consent was recorded, when a consent row
    /// exists (personal access tokens have no consent row).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub granted_at: Option<i64>,
}

/// Token introspection, as the introspect endpoint returns it
/// (RFC 7662).
#[derive(Debug, Clone, Serialize)]
pub struct Introspection {
    /// Whether the token is currently valid.
    pub active: bool,
    /// The client the token was issued to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<i64>,
    /// The user the token acts for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<i64>,
    /// The token's scopes, space-delimited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Unix seconds when the token expires.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exp: Option<i64>,
    /// Always `Bearer` when the token is active — or `DPoP` when
    /// the token is bound to a key (RFC 9449 §6.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_type: Option<String>,
    /// The DPoP binding (`cnf.jkt`, RFC 9449 §6.2), when the token
    /// is bound to a key. Absent for bearer tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cnf: Option<Cnf>,
    /// The resource indicators (RFC 8707) the token is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aud: Option<Vec<String>>,
    /// The actor chain (RFC 8693 §4.2), when the token was issued by
    /// token exchange.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub act: Option<serde_json::Value>,
    /// The rich authorization details (RFC 9396) the token carries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_details: Option<serde_json::Value>,
}

/// An OpenID Connect ID token's claims (OIDC Core §2). `aud` is the
/// client id, as a string; `auth_time` is when the user
/// authenticated, and is omitted for tokens issued before the OIDC
/// columns existed; `nonce` is present only when the authorize
/// request supplied one.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct IdTokenClaims {
    /// The issuer — this server (`PASSPORT_ISSUER`).
    pub iss: String,
    /// The user, as a string.
    pub sub: String,
    /// The client the token was issued to, as a string.
    pub aud: String,
    /// Unix seconds when the token expires.
    pub exp: i64,
    /// Unix seconds when the token was issued.
    pub iat: i64,
    /// When the user authenticated, in Unix seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_time: Option<i64>,
    /// The nonce from the authorize request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
    /// The satisfied authentication context class (OIDC step-up).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acr: Option<String>,
    /// The authentication methods used (OIDC step-up).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amr: Option<Vec<String>>,
}

/// A JWT access token's claims. `sub` is the user id, as a string,
/// or `null` for client-credentials tokens (which act for no user);
/// `client_id` is the client id, as a string; `scope` is
/// space-delimited; `jti` is the token's id — and the id of its row
/// in `oauth_access_tokens`, so revocation works exactly as for
/// opaque tokens.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct AccessTokenClaims {
    /// The issuer — this server (`PASSPORT_ISSUER`).
    pub iss: String,
    /// The user, as a string, or `null` for client-credentials tokens.
    pub sub: Option<String>,
    /// The client the token was issued to, as a string.
    pub client_id: String,
    /// The token's scopes, space-delimited.
    pub scope: String,
    /// Unix seconds when the token expires.
    pub exp: i64,
    /// Unix seconds when the token was issued.
    pub iat: i64,
    /// The token's id — the row id in `oauth_access_tokens`.
    pub jti: String,
    /// The DPoP binding, when the token is bound to a key
    /// (RFC 9449 §6.1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cnf: Option<Cnf>,
    /// The resource indicators (RFC 8707): the audience of the
    /// token, when the grant carried any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aud: Option<Vec<String>>,
    /// The actor chain (RFC 8693 §4.2), when the token was issued by
    /// token exchange.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub act: Option<serde_json::Value>,
}

/// Options for creating an authorization code, beyond the parameters
/// of [`Passport::create_auth_code`].
#[derive(Debug, Default)]
pub struct AuthCodeOptions {
    /// The OIDC `nonce` the authorize request supplied, when the flow
    /// includes the `openid` scope. It is stored on the code (and on
    /// the token issued from it) so the ID token minted at exchange
    /// — and at every refresh after it — can carry the same nonce.
    pub nonce: Option<String>,
    /// The DPoP key thumbprint the code is bound to, from the
    /// `dpop_jkt` authorize parameter (RFC 9449 §10).
    pub dpop_jkt: Option<String>,
    /// The rich authorization details (RFC 9396), as JSON text.
    pub authorization_details: Option<String>,
    /// The resource indicators (RFC 8707), space-delimited.
    pub resource: Option<String>,
    /// The satisfied `acr` (OIDC step-up), when the authorize step
    /// resolved one.
    pub acr: Option<String>,
}

/// The extra claims an app adds to a UserInfo response, beyond
/// `sub`. The closure receives the user id and returns the claims as
/// a JSON object — for example `{"name": "Ada", "email":
/// "ada@example.com"}`. The app's user model is the only place that
/// knows a name or an email: the framework's `Authenticatable` trait
/// exposes only the id, so Passport cannot invent profile claims.
/// A non-object return is ignored. The server's own `sub` always
/// wins over a `sub` the hook returns.
pub type UserInfoClaimsFn = std::sync::Arc<
    dyn Fn(i64) -> std::pin::Pin<Box<dyn std::future::Future<Output = serde_json::Value> + Send>>
        + Send
        + Sync,
>;

/// The user validator hook: the app's answer to "does this user
/// still exist and is not suspended?" The closure receives the user
/// id and returns `true` when the user may still receive tokens.
/// The app is the only place that knows — the framework's
/// `Authenticatable` exposes only the id, so Passport cannot check
/// a user store it does not own. With no hook registered, every
/// user is treated as valid (the behaviour before this hook).
pub type UserValidatorFn = std::sync::Arc<
    dyn Fn(i64) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> + Send + Sync,
>;

/// One row of the audit trail (step 13), as
/// [`Passport::list_audit_events`] returns it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AuditEvent {
    /// The row id.
    pub id: i64,
    /// Unix seconds when the event happened.
    pub occurred_at: i64,
    /// The event name, e.g. `token_issued`, `token_revoked`,
    /// `refresh_reuse_detected`, `consent_granted`, `client_revoked`,
    /// `family_revoked`, `user_tokens_revoked`.
    pub event: String,
    /// The client involved, when the event has one.
    pub client_id: Option<i64>,
    /// The user involved, when the event has one.
    pub user_id: Option<i64>,
    /// The caller's IP address, when the server knows it.
    pub ip: Option<String>,
    /// Extra detail as JSON, when the event recorded any.
    pub details: Option<serde_json::Value>,
}

/// A filter for [`Passport::list_audit_events`]: every field is
/// optional, and all set fields must match.
#[derive(Debug, Default, Clone)]
pub struct AuditFilter {
    /// Only events with this name.
    pub event: Option<String>,
    /// Only events for this client.
    pub client_id: Option<i64>,
    /// Only events for this user.
    pub user_id: Option<i64>,
}

/// What dynamic registration (RFC 7591) returns: the client, its
/// secret (confidential clients only, shown once), and the
/// registration access token that manages it (RFC 7592).
#[derive(Clone, serde::Serialize)]
pub struct DynamicRegistration {
    /// The new client's id.
    pub client_id: i64,
    /// The client's secret, shown once. `None` for public clients.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    /// Unix seconds when the client id was issued.
    pub client_id_issued_at: i64,
    /// `0`: the secret never expires.
    pub client_secret_expires_at: i64,
    /// The registration access token (RFC 7592), shown once.
    pub registration_access_token: String,
    /// The URI that manages this client.
    pub registration_client_uri: String,
}

impl std::fmt::Debug for DynamicRegistration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The client secret and registration access token are
        // shown once, to the registrant; never in a log line.
        f.debug_struct("DynamicRegistration")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[redacted]"),
            )
            .field("registration_access_token", &"[redacted]")
            .field("registration_client_uri", &self.registration_client_uri)
            .finish_non_exhaustive()
    }
}

/// The parameters a client registers with (RFC 7591). Every field
/// is optional except the redirect URIs: an absent field means
/// "the server default".
#[derive(Debug, Default, Clone)]
pub struct ClientRegistration {
    /// The client's display name.
    pub client_name: Option<String>,
    /// Where to send the user back. Required.
    pub redirect_uris: Vec<String>,
    /// The grant types the client wants. Only grants this server
    /// supports are accepted.
    pub grant_types: Option<Vec<String>>,
    /// The response types the client wants. Only `code` is
    /// supported.
    pub response_types: Option<Vec<String>>,
    /// The scopes the client wants, space-delimited.
    pub scope: Option<String>,
    /// The token endpoint auth method. `none` registers a public
    /// client.
    pub token_endpoint_auth_method: Option<String>,
    /// The client's JWKS URI (RFC 7523).
    pub jwks_uri: Option<String>,
    /// The client's public keys as an inline JWKS document.
    pub jwks: Option<String>,
    /// The sector identifier for pairwise subjects.
    pub sector_identifier_uri: Option<String>,
    /// The front-channel logout URI.
    pub frontchannel_logout_uri: Option<String>,
    /// The back-channel logout URI.
    pub backchannel_logout_uri: Option<String>,
    /// The post-logout redirect URIs.
    pub post_logout_redirect_uris: Option<Vec<String>>,
}

/// The CIBA authenticator hook's input (CIBA Core §7.1): what the
/// app knows about the backchannel request. The app decides who the
/// user is from `login_hint` / `user_code` / `binding_message` —
/// the server cannot, because it does not own the user store.
#[derive(Debug, Clone)]
pub struct CibaAuthRequest {
    /// The client that asked.
    pub client_id: i64,
    /// The scopes requested.
    pub scope: Vec<String>,
    /// The hint identifying the user, when the client gave one.
    pub login_hint: Option<String>,
    /// The message the user should see on their device, when given.
    pub binding_message: Option<String>,
    /// The user code the user types, when the client gave one.
    pub user_code: Option<String>,
}

/// What the CIBA authenticator hook answers (CIBA Core §7.2).
#[derive(Debug, Clone)]
pub enum CibaDecision {
    /// The user approved: issue tokens for this user.
    Approve(i64),
    /// The user denied.
    Deny,
    /// Not decided yet: the client keeps polling.
    Pending,
}

/// The CIBA authenticator hook: the app's out-of-band user
/// authentication, called when a client polls a pending CIBA
/// request. With no hook registered the request stays pending
/// until it expires — the server never invents an approval.
pub type CibaAuthenticatorFn = std::sync::Arc<
    dyn Fn(
            CibaAuthRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = CibaDecision> + Send>>
        + Send
        + Sync,
>;

/// The auth-context hook's answer: the satisfied `acr` and the
/// `amr` values for a user, as a JSON object — for example
/// `{"acr": "urn:mace:incommon:iap:silver", "amr": ["pwd",
/// "otp"]}`. The app is the only place that knows how the user
/// authenticated. A non-object return is ignored; a missing `acr`
/// means "no acr to claim".
pub type AuthContextClaimsFn = std::sync::Arc<
    dyn Fn(i64) -> std::pin::Pin<Box<dyn std::future::Future<Output = serde_json::Value> + Send>>
        + Send
        + Sync,
>;

/// Per-client configuration for [`Passport::create_client_with_options`]
/// and [`Passport::create_public_client_with_options`]. Every field
/// is optional: `None` means "follow the server default". Personal
/// access tokens always use the server-wide personal lifetime; there
/// is no per-client personal lifetime.
#[derive(Debug, Default, Clone)]
pub struct ClientOptions {
    /// The access-token lifetime for this client, in minutes.
    pub access_token_minutes: Option<u64>,
    /// The refresh-token lifetime for this client, in minutes.
    pub refresh_token_minutes: Option<u64>,
    /// The scopes this client may request. `None` means "any scope
    /// the server grants".
    pub allowed_scopes: Option<Vec<String>>,
    /// Whether this first-party client skips the consent screen at
    /// authorize. `None` means "follow the default" (do not skip).
    /// Only for apps you control and trust.
    pub skip_consent: Option<bool>,
    /// Whether this client is a resource server allowed to
    /// introspect other clients' tokens. `None` means "follow the
    /// default" (not a resource server). Only for services you
    /// control and trust.
    pub resource_server: Option<bool>,
}

/// What happened when a user answered a device authorization
/// request (RFC 8628), as returned by
/// [`Passport::approve_device_code`]. A decision is final — a code
/// that is already approved or denied keeps its first decision, so
/// a repeated submit reports the original outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceApproval {
    /// The user approved the device; it may now poll for tokens.
    Approved,
    /// The user refused the device; polling returns `access_denied`.
    Denied,
    /// No pending code matches that user code.
    Unknown,
    /// The code matched, but it has expired.
    Expired,
}

/// The authorize parameters a client pushes (RFC 9126), as stored
/// for a `request_uri`. `response_type` is not stored: it is
/// validated at push time and is always `code`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ParParams {
    /// The client that pushed the request.
    pub client_id: i64,
    /// Where to send the user back.
    pub redirect_uri: String,
    /// The scopes, space-delimited, when the client asked for any.
    pub scope: Option<String>,
    /// Opaque value the client wants echoed back.
    pub state: Option<String>,
    /// The PKCE challenge.
    pub code_challenge: Option<String>,
    /// The PKCE challenge method (`S256` or `plain`).
    pub code_challenge_method: Option<String>,
    /// The OIDC `nonce`, echoed back in the ID token.
    pub nonce: Option<String>,
    /// The rich authorization details (RFC 9396), as JSON text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization_details: Option<String>,
    /// The resource indicators (RFC 8707), space-delimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

/// The pushed authorization response (RFC 9126 §2.2): the
/// `request_uri` the client sends the user to authorize with, and
/// how long it lives.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ParResponse {
    /// `urn:ietf:params:oauth:request_uri:{random}`. Single-use.
    pub request_uri: String,
    /// Seconds until the `request_uri` expires.
    pub expires_in: u64,
}

/// The OAuth2 server. Resolve it from the container:
///
/// ```no_run
/// use laravel::container::Inject;
/// use rupirate_passport::Passport;
///
/// pub async fn create_token(passport: Inject<Passport>) -> laravel::Result<String> {
///     let pair = passport.personal_access_token(1, 1, "api", &[]).await?;
///     Ok(pair.access_token)
/// }
/// ```
pub struct Passport {
    login_url: String,
    prefix: String,
    access_token_minutes: u64,
    refresh_token_minutes: u64,
    auth_code_minutes: u64,
    personal_token_minutes: u64,
    scopes: Vec<String>,
    pkce_mode: String,
    refresh_reuse_grace_seconds: u64,
    refresh_reuse_revokes_family: bool,
    issuer: String,
    jwt_private_key_pem: String,
    jwt_public_key_pem: String,
    /// Extra public keys for rotation (config
    /// `jwt_additional_public_keys_pem`): published in the JWKS
    /// alongside the signing key, so tokens signed with a retiring
    /// key keep verifying.
    jwt_additional_public_keys_pem: String,
    /// The base64 32-byte key that encrypts client secrets at rest
    /// (step: `client_secret_jwt` needs it). Empty means hashing.
    secret_encryption_key: String,
    /// The scopes granted when a token request asks for none.
    default_scopes: Vec<String>,
    access_token_format: String,
    device_code_minutes: u64,
    device_verification_uri: String,
    par_request_seconds: u64,
    subject_type: String,
    scope_descriptions: Vec<(String, String)>,
    allowed_resources: Vec<String>,
    registration_requires_token: bool,
    registration_token: String,
    admin_api: bool,
    /// Client-auth lockout thresholds (see `PassportConfig`):
    /// `client_auth_max_failures` of 0 disables the lockout.
    client_auth_max_failures: u32,
    client_auth_failure_window_seconds: u64,
    client_auth_lockout_seconds: u64,
    admin_token: String,
    /// The app's auth-context hook (see `set_auth_context_claims`).
    auth_context_claims: std::sync::RwLock<Option<AuthContextClaimsFn>>,
    /// The app's CIBA authenticator hook (see
    /// `set_ciba_authenticator`).
    ciba_authenticator: std::sync::RwLock<Option<CibaAuthenticatorFn>>,
    /// The resolved signing keys, generated on first use (see
    /// `jwt_keys`): an app that never mints a JWT never pays the
    /// RSA-2048 generation cost. A `RwLock` (not a `OnceLock`):
    /// `OnceLock::get_or_try_init` is still unstable, and key
    /// loading can fail (a bad PEM in config), so the init must be
    /// fallible — double-checked locking under a write lock. The
    /// LAST key is the current signing key; every key in the list
    /// is published in the JWKS and verifies tokens.
    jwt_keys: std::sync::RwLock<Vec<std::sync::Arc<crate::jwt::JwtKeys>>>,
    /// The app's UserInfo claims hook, when one is registered (see
    /// `set_userinfo_claims`). `None` means UserInfo returns only
    /// `sub`.
    userinfo_claims: std::sync::RwLock<Option<UserInfoClaimsFn>>,
    /// The app's user validator hook (see `set_user_validator`):
    /// `None` means "no check" — every user is treated as valid,
    /// as before.
    user_validator: std::sync::RwLock<Option<UserValidatorFn>>,
}

impl Passport {
    /// Build from the package config.
    pub fn new(config: PassportConfig) -> Self {
        Self {
            login_url: config.login_url,
            prefix: config.prefix,
            access_token_minutes: config.access_token_minutes,
            refresh_token_minutes: config.refresh_token_minutes,
            auth_code_minutes: config.auth_code_minutes,
            personal_token_minutes: config.personal_token_minutes,
            scopes: split_scopes(&config.scopes),
            pkce_mode: config.pkce_mode,
            refresh_reuse_grace_seconds: config.refresh_reuse_grace_seconds,
            refresh_reuse_revokes_family: config.refresh_reuse_revokes_family,
            issuer: config.issuer,
            jwt_private_key_pem: config.jwt_private_key_pem,
            jwt_public_key_pem: config.jwt_public_key_pem,
            jwt_additional_public_keys_pem: config.jwt_additional_public_keys_pem,
            secret_encryption_key: config.secret_encryption_key,
            default_scopes: split_scopes(&config.default_scopes),
            access_token_format: config.access_token_format,
            device_code_minutes: config.device_code_minutes,
            device_verification_uri: config.device_verification_uri,
            par_request_seconds: config.par_request_seconds,
            subject_type: config.subject_type,
            scope_descriptions: parse_scope_descriptions(&config.scope_descriptions),
            allowed_resources: split_scopes(&config.allowed_resources),
            registration_requires_token: config.registration_requires_token,
            registration_token: config.registration_token,
            admin_api: config.admin_api,
            client_auth_max_failures: config.client_auth_max_failures,
            client_auth_failure_window_seconds: config.client_auth_failure_window_seconds,
            client_auth_lockout_seconds: config.client_auth_lockout_seconds,
            admin_token: config.admin_token,
            auth_context_claims: std::sync::RwLock::new(None),
            ciba_authenticator: std::sync::RwLock::new(None),
            jwt_keys: std::sync::RwLock::new(Vec::new()),
            userinfo_claims: std::sync::RwLock::new(None),
            user_validator: std::sync::RwLock::new(None),
        }
    }

    /// Whether the admin API is enabled: the flag is on AND a token
    /// is set. A flag without a token logs a warning once, at first
    /// check, and leaves the API off — an admin API with no token
    /// would be an open door.
    #[deprecated(since = "0.4.0", note = "use `passport.admin().is_enabled()` instead")]
    pub fn admin_api_enabled(&self) -> bool {
        if self.admin_api && self.admin_token.is_empty() {
            log::warn!(
                "passport: PASSPORT_ADMIN_API is on but PASSPORT_ADMIN_TOKEN is empty — the admin API stays disabled"
            );
            return false;
        }
        self.admin_api && !self.admin_token.is_empty()
    }

    /// Whether `bearer` is the configured admin token (constant
    /// time), and the admin API is enabled.
    #[deprecated(since = "0.4.0", note = "use `passport.admin().token_valid()` instead")]
    pub fn admin_token_valid(&self, bearer: Option<&str>) -> bool {
        if !self.admin_api_enabled() {
            return false;
        }
        match bearer {
            Some(bearer) => constant_time_eq(bearer.as_bytes(), self.admin_token.as_bytes()),
            None => false,
        }
    }

    /// Whether dynamic registration requires a bearer token.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.registration().requires_token()` instead"
    )]
    pub fn registration_requires_token(&self) -> bool {
        self.registration_requires_token
    }

    /// Whether `bearer` is the configured registration token
    /// (constant time).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.registration().token_valid()` instead"
    )]
    pub fn registration_token_valid(&self, bearer: Option<&str>) -> bool {
        // An empty configured token never validates, even
        // against an empty bearer: "requires a token" with no
        // token set is a misconfiguration, not an open door.
        match bearer {
            Some(bearer) if !bearer.is_empty() && !self.registration_token.is_empty() => {
                constant_time_eq(bearer.as_bytes(), self.registration_token.as_bytes())
            }
            _ => false,
        }
    }

    /// The configured subject type (`public` or `pairwise`).
    pub fn subject_type(&self) -> &str {
        &self.subject_type
    }

    /// The scope descriptions, as `(scope, description)` pairs.
    pub fn scope_descriptions(&self) -> &[(String, String)] {
        &self.scope_descriptions
    }

    /// The description for `scope`, when one is configured.
    pub fn scope_description(&self, scope: &str) -> Option<&str> {
        self.scope_descriptions
            .iter()
            .find(|(held, _)| held == scope)
            .map(|(_, description)| description.as_str())
    }

    /// The configured allowed resources (RFC 8707).
    pub fn allowed_resources(&self) -> &[String] {
        &self.allowed_resources
    }

    /// The grant types this server supports, for the RFC 8414
    /// metadata and discovery documents: exactly the grants that
    /// are implemented — no more, no less. The deprecated implicit
    /// and password grants are deliberately absent, permanently.
    pub fn grant_types_supported(&self) -> Vec<String> {
        vec![
            "authorization_code".to_string(),
            "client_credentials".to_string(),
            "refresh_token".to_string(),
            "urn:ietf:params:oauth:grant-type:device_code".to_string(),
            "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            "urn:openid:params:grant-type:ciba".to_string(),
        ]
    }

    /// The token endpoint auth methods this server supports. mTLS
    /// (`tls_client_auth`) is absent: the framework does not expose
    /// the TLS peer certificate (see `src/mtls.rs`).
    /// `client_secret_jwt` is listed only when the secret encryption
    /// key is set — without it the server cannot use the raw secret
    /// as the HMAC key, so the method is not advertised (and an
    /// assertion presented anyway is rejected with a clear error).
    pub fn token_endpoint_auth_methods_supported(&self) -> Vec<String> {
        let mut methods = vec![
            "client_secret_basic".to_string(),
            "client_secret_post".to_string(),
            "private_key_jwt".to_string(),
        ];
        if self.client_secret_jwt_available() {
            methods.push("client_secret_jwt".to_string());
        }
        methods
    }

    /// The `sub` for a user as seen by `client` (OIDC Core §8.1):
    /// the user id for `public` subjects; a per-sector hash for
    /// `pairwise` subjects — `base64url(SHA-256(issuer + sector +
    /// user_id))` — so the same user gets a different `sub` in each
    /// sector and the same `sub` for every client in one sector.
    /// The sector identifier is the client's
    /// `sector_identifier_uri` when set, else the host of the
    /// client's first redirect URI.
    #[deprecated(since = "0.4.0", note = "use `passport.users().subject_for()` instead")]
    pub fn subject_for(&self, user_id: i64, client: &Client) -> String {
        if self.subject_type != "pairwise" {
            return user_id.to_string();
        }
        let sector = client.sector_identifier_uri.clone().unwrap_or_else(|| {
            client
                .redirect_uris
                .first()
                .map(|uri| sector_host(uri))
                .unwrap_or_default()
        });
        let input = format!("{}|{sector}|{user_id}", self.issuer);
        URL_SAFE_NO_PAD.encode(Sha256::digest(input.as_bytes()))
    }

    /// Validate resource indicators (RFC 8707 §2): every value must
    /// be one of the configured allowed resources. When no resources
    /// are configured, any `resource` parameter is rejected with
    /// `invalid_target` — the server serves no resource, so it
    /// cannot bind a token to one.
    pub fn validate_resources(&self, resources: &[String]) -> Result<(), PassportError> {
        if resources.len() > 32 {
            return Err(PassportError::InvalidTarget(
                "too many resource indicators".to_string(),
            ));
        }
        for resource in resources {
            if resource.is_empty() || resource.len() > MAX_REDIRECT_URI_LEN {
                return Err(PassportError::InvalidTarget(format!(
                    "`{resource}` isn't a valid resource indicator"
                )));
            }
            if !self.allowed_resources.iter().any(|held| held == resource) {
                return Err(PassportError::InvalidTarget(format!(
                    "`{resource}` isn't a resource this server serves"
                )));
            }
        }
        Ok(())
    }

    /// Validate rich authorization details (RFC 9396 §2): the value
    /// must be a JSON array whose elements are objects with a
    /// `type` string. The server validates the shape, not the
    /// semantics of each type — the app defines its types.
    pub fn validate_authorization_details(value: &str) -> Result<serde_json::Value, PassportError> {
        // Bounded before parsing: the details are stored on the
        // code/token and echoed in responses, so an unbounded
        // document is storage and bandwidth abuse.
        if value.len() > 16 * 1024 {
            return Err(PassportError::InvalidRequest(
                "authorization_details is too large".to_string(),
            ));
        }
        let parsed: serde_json::Value = serde_json::from_str(value).map_err(|_| {
            PassportError::InvalidRequest("authorization_details is not valid JSON".to_string())
        })?;
        let Some(details) = parsed.as_array() else {
            return Err(PassportError::InvalidRequest(
                "authorization_details must be a JSON array".to_string(),
            ));
        };
        if details.len() > 32 {
            return Err(PassportError::InvalidRequest(
                "authorization_details has too many entries".to_string(),
            ));
        }
        for detail in details {
            let Some(object) = detail.as_object() else {
                return Err(PassportError::InvalidRequest(
                    "each authorization_details element must be an object".to_string(),
                ));
            };
            if !object
                .get("type")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|kind| !kind.is_empty() && kind.len() <= 128)
            {
                return Err(PassportError::InvalidRequest(
                    "each authorization_details element needs a `type` string".to_string(),
                ));
            }
        }
        Ok(parsed)
    }

    /// Register the app's auth-context hook (see
    /// [`AuthContextClaimsFn`]).
    pub fn set_auth_context_claims<F, Fut>(&self, hook: F)
    where
        F: Fn(i64) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = serde_json::Value> + Send + 'static,
    {
        let hook: AuthContextClaimsFn = std::sync::Arc::new(move |user_id| Box::pin(hook(user_id)));
        *self
            .auth_context_claims
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hook);
    }

    /// Register the auth-context hook while building the service by
    /// hand.
    pub fn with_auth_context_claims<F, Fut>(self, hook: F) -> Self
    where
        F: Fn(i64) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = serde_json::Value> + Send + 'static,
    {
        self.set_auth_context_claims(hook);
        self
    }

    /// The auth context for a user: `(acr, amr)` from the
    /// registered hook, or `(None, [])` when no hook is registered
    /// or it returned no usable claims.
    pub(crate) async fn auth_context_for(&self, user_id: i64) -> (Option<String>, Vec<String>) {
        let hook = self
            .auth_context_claims
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(hook) = hook else {
            return (None, Vec::new());
        };
        let claims = hook(user_id).await;
        let Some(object) = claims.as_object() else {
            return (None, Vec::new());
        };
        let acr = object
            .get("acr")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let amr = object
            .get("amr")
            .and_then(serde_json::Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        (acr, amr)
    }

    /// Register the app's CIBA authenticator hook (see
    /// [`CibaAuthenticatorFn`]).
    pub fn set_ciba_authenticator<F, Fut>(&self, hook: F)
    where
        F: Fn(CibaAuthRequest) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = CibaDecision> + Send + 'static,
    {
        let hook: CibaAuthenticatorFn = std::sync::Arc::new(move |request| Box::pin(hook(request)));
        *self
            .ciba_authenticator
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hook);
    }

    /// Register the CIBA authenticator while building the service by
    /// hand.
    pub fn with_ciba_authenticator<F, Fut>(self, hook: F) -> Self
    where
        F: Fn(CibaAuthRequest) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = CibaDecision> + Send + 'static,
    {
        self.set_ciba_authenticator(hook);
        self
    }

    /// Ask the app's CIBA authenticator about a pending request.
    /// With no hook registered the answer is always `Pending` —
    /// the server never invents an approval.
    pub(crate) async fn ciba_authenticate(&self, request: CibaAuthRequest) -> CibaDecision {
        let hook = self
            .ciba_authenticator
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match hook {
            Some(hook) => hook(request).await,
            None => CibaDecision::Pending,
        }
    }

    /// The issuer (`iss`) of ID tokens and JWT access tokens.
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// The access-token format (`opaque` or `jwt`).
    pub fn access_token_format(&self) -> &str {
        &self.access_token_format
    }

    /// The verification URI for the device flow, with `{prefix}`
    /// replaced by the package prefix.
    pub fn verification_uri(&self) -> String {
        self.device_verification_uri
            .replace("{prefix}", &self.prefix)
    }

    /// Register the app's UserInfo claims hook, after the service
    /// was constructed (for a provider-constructed `Passport`,
    /// resolve it once at boot and call this). The hook receives the
    /// user id and returns the extra claims as a JSON object:
    ///
    /// ```no_run
    /// use laravel::container::Inject;
    /// use rupirate_passport::Passport;
    /// use serde_json::json;
    ///
    /// pub async fn register_userinfo(passport: Inject<Passport>) {
    ///     passport.set_userinfo_claims(|user_id| async move {
    ///         // Look the user up and return their profile claims.
    ///         json!({ "name": "Ada Lovelace", "email": "ada@example.com" })
    ///     });
    /// }
    /// ```
    pub fn set_userinfo_claims<F, Fut>(&self, hook: F)
    where
        F: Fn(i64) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = serde_json::Value> + Send + 'static,
    {
        let hook: UserInfoClaimsFn = std::sync::Arc::new(move |user_id| Box::pin(hook(user_id)));
        *self
            .userinfo_claims
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hook);
    }

    /// Register the UserInfo claims hook while building the service
    /// by hand (`Passport::new(config).with_userinfo_claims(...)`).
    /// For a provider-constructed service use
    /// [`Passport::set_userinfo_claims`] instead.
    pub fn with_userinfo_claims<F, Fut>(self, hook: F) -> Self
    where
        F: Fn(i64) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = serde_json::Value> + Send + 'static,
    {
        self.set_userinfo_claims(hook);
        self
    }

    /// The extra UserInfo claims for a user: the registered hook's
    /// object, or an empty object when no hook is registered or the
    /// hook did not return an object.
    pub(crate) async fn userinfo_claims_for(&self, user_id: i64) -> serde_json::Value {
        let hook = self
            .userinfo_claims
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match hook {
            Some(hook) => {
                let claims = hook(user_id).await;
                if claims.is_object() {
                    claims
                } else {
                    serde_json::Value::Object(serde_json::Map::new())
                }
            }
            None => serde_json::Value::Object(serde_json::Map::new()),
        }
    }

    /// Filter UserInfo claims by the token's granted scopes (OIDC
    /// Core §5.4). `sub` is always included. The standard mapping
    /// is: `profile` releases the profile claims (`name`,
    /// `family_name`, `given_name`, `middle_name`, `nickname`,
    /// `preferred_username`, `profile`, `picture`, `website`,
    /// `gender`, `birthdate`, `zoneinfo`, `locale`, `updated_at`),
    /// `email` releases `email` and `email_verified`, `address`
    /// releases `address`, and `phone` releases `phone_number` and
    /// `phone_number_verified`. A claim that maps to no granted
    /// scope is dropped, and so is a claim with no standard mapping
    /// (a custom claim). Wildcard scopes count: a token with `*`
    /// releases everything.
    pub(crate) fn filter_userinfo_claims(
        claims: serde_json::Value,
        token: &AccessToken,
    ) -> serde_json::Value {
        const PROFILE: &[&str] = &[
            "name",
            "family_name",
            "given_name",
            "middle_name",
            "nickname",
            "preferred_username",
            "profile",
            "picture",
            "website",
            "gender",
            "birthdate",
            "zoneinfo",
            "locale",
            "updated_at",
        ];
        const EMAIL: &[&str] = &["email", "email_verified"];
        const ADDRESS: &[&str] = &["address"];
        const PHONE: &[&str] = &["phone_number", "phone_number_verified"];
        let serde_json::Value::Object(object) = claims else {
            return serde_json::Value::Object(serde_json::Map::new());
        };
        let mut kept = serde_json::Map::new();
        for (name, value) in object {
            let allowed = name == "sub"
                || (PROFILE.contains(&name.as_str()) && token.token_can("profile"))
                || (EMAIL.contains(&name.as_str()) && token.token_can("email"))
                || (ADDRESS.contains(&name.as_str()) && token.token_can("address"))
                || (PHONE.contains(&name.as_str()) && token.token_can("phone"));
            if allowed {
                kept.insert(name, value);
            }
        }
        serde_json::Value::Object(kept)
    }

    /// Register the app's user validator hook, after the service was
    /// constructed (for a provider-constructed `Passport`, resolve it
    /// once at boot and call this). The hook receives a user id and
    /// returns `true` when that user still exists and is not
    /// suspended — checked at authorize, refresh, token exchange,
    /// device/CIBA approval, and introspection. The `Authenticate`
    /// middleware alone does NOT cover those: a refresh token minted
    /// before a user was deleted would otherwise keep minting new
    /// pairs forever. Example:
    ///
    /// ```no_run
    /// use laravel::container::Inject;
    /// use rupirate_passport::Passport;
    ///
    /// pub async fn register_validator(passport: Inject<Passport>) {
    ///     passport.set_user_validator(|user_id| async move {
    ///         // Look the user up in the app's own store.
    ///         user_id != 99 // 99 was deleted
    ///     });
    /// }
    /// ```
    pub fn set_user_validator<F, Fut>(&self, hook: F)
    where
        F: Fn(i64) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = bool> + Send + 'static,
    {
        let hook: UserValidatorFn = std::sync::Arc::new(move |user_id| Box::pin(hook(user_id)));
        *self
            .user_validator
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hook);
    }

    /// Register the user validator hook while building the service by
    /// hand (`Passport::new(config).with_user_validator(...)`). For a
    /// provider-constructed service use
    /// [`Passport::set_user_validator`] instead.
    pub fn with_user_validator<F, Fut>(self, hook: F) -> Self
    where
        F: Fn(i64) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = bool> + Send + 'static,
    {
        self.set_user_validator(hook);
        self
    }

    /// Whether `user_id` is still valid: the registered hook's
    /// answer, or `true` when no hook is registered (no check — the
    /// behaviour before this hook). A hook that panics is not caught
    /// here; keep hooks total.
    pub(crate) async fn user_valid(&self, user_id: i64) -> bool {
        let hook = self
            .user_validator
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match hook {
            Some(hook) => hook(user_id).await,
            None => true,
        }
    }

    /// The scopes granted when a token request asks for no scope.
    pub fn default_scopes(&self) -> &[String] {
        &self.default_scopes
    }

    // -- client secret encryption (client_secret_jwt) ----------------

    /// The 32-byte AES key from `secret_encryption_key` (base64),
    /// when it is set and decodes to exactly 32 bytes. A bad value
    /// is logged once per call site and treated as "not set" — the
    /// server must not fail to boot over a misconfigured key, but
    /// `client_secret_jwt` stays unavailable until it is fixed.
    pub(crate) fn secret_encryption_key_bytes(&self) -> Option<[u8; 32]> {
        use base64::Engine as _;
        let raw = self.secret_encryption_key.trim();
        if raw.is_empty() {
            return None;
        }
        let decoded = base64::engine::general_purpose::STANDARD.decode(raw).ok()?;
        if decoded.len() != 32 {
            log::warn!(
                "passport: PASSPORT_SECRET_ENCRYPTION_KEY is not 32 bytes when base64-decoded — client_secret_jwt stays unavailable"
            );
            return None;
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&decoded);
        Some(key)
    }

    /// Whether client secrets are encrypted at rest (and
    /// `client_secret_jwt` is available): the encryption key is set
    /// and valid.
    pub fn secret_encryption_enabled(&self) -> bool {
        self.secret_encryption_key_bytes().is_some()
    }

    /// Whether `client_secret_jwt` (RFC 7523 §2.2) is available on
    /// this server: only when secrets are encrypted at rest, so the
    /// raw secret can be the HMAC key. When this is false the method
    /// is not advertised in discovery/metadata.
    pub fn client_secret_jwt_available(&self) -> bool {
        self.secret_encryption_enabled()
    }

    /// Encrypt a fresh client secret for storage (AES-256-GCM):
    /// `enc:v1:<base64(nonce || ciphertext)>`, with a fresh random
    /// 12-byte nonce per secret. The plaintext secret is never
    /// stored and never logged.
    pub(crate) fn encrypt_client_secret(&self, secret: &str) -> Result<String, PassportError> {
        use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
        let key = self.secret_encryption_key_bytes().ok_or_else(|| {
            PassportError::Storage("no secret encryption key configured".to_string())
        })?;
        let mut nonce_bytes = [0u8; 12];
        getrandom::fill(&mut nonce_bytes)
            .map_err(|error| PassportError::Storage(format!("randomness failed: {error}")))?;
        let cipher = Aes256Gcm::new_from_slice(&key)
            .map_err(|error| PassportError::Storage(format!("bad encryption key: {error}")))?;
        let ciphertext = cipher
            .encrypt(&Nonce::from(nonce_bytes), secret.as_bytes())
            .map_err(|error| {
                PassportError::Storage(format!("cannot encrypt client secret: {error}"))
            })?;
        let mut combined = nonce_bytes.to_vec();
        combined.extend_from_slice(&ciphertext);
        use base64::Engine as _;
        Ok(format!(
            "enc:v1:{}",
            base64::engine::general_purpose::STANDARD.encode(combined)
        ))
    }

    /// Decrypt a stored secret (`enc:v1:...`). Returns `None` when
    /// the value is not an encrypted secret, the key is missing or
    /// wrong, or decryption fails — the caller treats that as "no
    /// raw secret available", never as a plaintext leak.
    pub(crate) fn decrypt_client_secret(&self, stored: &str) -> Option<String> {
        use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
        use base64::Engine as _;
        let encoded = stored.strip_prefix("enc:v1:")?;
        let combined = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        let (nonce_bytes, ciphertext) = combined.split_at_checked(12)?;
        let key = self.secret_encryption_key_bytes()?;
        let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
        let nonce_array: [u8; 12] = nonce_bytes.try_into().ok()?;
        let plaintext = cipher.decrypt(&Nonce::from(nonce_array), ciphertext).ok()?;
        String::from_utf8(plaintext).ok()
    }

    /// Store a fresh client secret: encrypted when the encryption
    /// key is set, otherwise its SHA-256 hash (the old behaviour).
    /// Returns `(stored_value, encrypted)`.
    fn store_client_secret(&self, secret: &str) -> Result<(String, bool), PassportError> {
        if self.secret_encryption_enabled() {
            Ok((self.encrypt_client_secret(secret)?, true))
        } else {
            Ok((hash_token(secret), false))
        }
    }

    /// Whether `presented` is the client's secret: for an encrypted
    /// secret the raw values are compared in constant time after
    /// decryption; for a hashed secret the hashes are compared in
    /// constant time. A decryption failure is a mismatch, not an
    /// error — a lost encryption key must not crash auth, it must
    /// fail closed (and the operator rotates the secret).
    fn client_secret_matches(&self, presented: &str, stored: &str) -> bool {
        if stored.starts_with("enc:v1:") {
            return match self.decrypt_client_secret(stored) {
                Some(raw) => constant_time_eq(presented.as_bytes(), raw.as_bytes()),
                None => {
                    log::warn!(
                        "passport: could not decrypt a client secret (wrong or missing encryption key?)"
                    );
                    false
                }
            };
        }
        constant_time_eq(hash_token(presented).as_bytes(), stored.as_bytes())
    }

    // -- JWT (key rotation) ------------------------------------------

    /// The current signing keypair: from config when a key is
    /// configured, otherwise an ephemeral RSA-2048 keypair generated
    /// on first use. The ephemeral key changes on every restart —
    /// production must set `jwt_private_key_pem` — so the generation
    /// is logged as a warning the first (and only) time it happens.
    /// The additional public keys from config join the store at the
    /// same time, so the JWKS publishes them from the start.
    pub(crate) fn jwt_keys(&self) -> Result<std::sync::Arc<crate::jwt::JwtKeys>, PassportError> {
        let keys = self.jwt_all_keys()?;
        keys.last()
            .cloned()
            .ok_or_else(|| PassportError::Storage("no JWT signing key available".to_string()))
    }

    /// Every active key: the current signing key plus every
    /// additional public key (config, or added with
    /// [`Passport::add_signing_key`]). The LAST key is the current
    /// signing key; verification tries them all, in order, so a
    /// token signed with a retiring key keeps verifying until that
    /// key is retired.
    pub(crate) fn jwt_all_keys(
        &self,
    ) -> Result<Vec<std::sync::Arc<crate::jwt::JwtKeys>>, PassportError> {
        {
            let guard = self
                .jwt_keys
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !guard.is_empty() {
                return Ok(guard.clone());
            }
        }
        let mut guard = self
            .jwt_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.is_empty() {
            return Ok(guard.clone());
        }
        let mut keys: Vec<std::sync::Arc<crate::jwt::JwtKeys>> = Vec::new();
        // The additional public keys go first, so the signing key
        // (loaded below) is last — i.e. current.
        for extra in crate::jwt::parse_additional_public_keys(&self.jwt_additional_public_keys_pem)
        {
            keys.push(std::sync::Arc::new(extra));
        }
        let primary = if !self.jwt_private_key_pem.is_empty() || !self.jwt_public_key_pem.is_empty()
        {
            crate::jwt::load_keypair(&self.jwt_private_key_pem, &self.jwt_public_key_pem)?
        } else {
            log::warn!(
                "passport: no JWT key configured — generating an ephemeral RSA-2048 keypair; \
                 keys rotate on every restart, set PASSPORT_JWT_PRIVATE_KEY_PEM in production"
            );
            crate::jwt::generate_keypair()?
        };
        let ephemeral = self.jwt_private_key_pem.is_empty() && self.jwt_public_key_pem.is_empty();
        if ephemeral && keys.is_empty() {
            log::warn!(
                "passport: only one signing key exists and it is ephemeral — tokens will stop \
                 verifying after a restart; set PASSPORT_JWT_PRIVATE_KEY_PEM and rotate properly"
            );
        }
        keys.push(std::sync::Arc::new(primary));
        *guard = keys.clone();
        Ok(keys)
    }

    /// Add a signing key (a PKCS#8 private-key PEM): it becomes the
    /// current signing key — new ID tokens and JWT access tokens are
    /// signed with it from now on — and its public key joins the
    /// JWKS. Returns the new key's `kid` (the RFC 7638 thumbprint).
    /// The old key stays in the store (and the JWKS) until
    /// [`Passport::retire_signing_key`] removes it, so tokens signed
    /// with it keep verifying. See the README's rotation procedure.
    ///
    /// This key lives only in this process's memory: it is lost on
    /// restart and is not shared with other instances. It is a
    /// runtime convenience for a single instance, not a rotation
    /// mechanism. The real rotation is a config change: set
    /// `PASSPORT_JWT_PRIVATE_KEY_PEM` to the new key and put the old
    /// key's public PEM in `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM`,
    /// then restart (every instance, with the same values).
    #[deprecated(since = "0.4.0", note = "use `passport.keys().add()` instead")]
    pub fn add_signing_key(&self, private_pem: &str) -> Result<String, PassportError> {
        let keys = crate::jwt::load_keypair(private_pem, "")?;
        let kid = keys.kid.clone();
        // Initialize the store from config first: it starts empty and
        // is only populated on first JWT use, so adding a key before
        // any token is minted would otherwise drop the configured key
        // from the store (and the JWKS).
        self.jwt_all_keys()?;
        let mut guard = self
            .jwt_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.iter().any(|held| held.kid == kid) {
            return Err(PassportError::InvalidRequest(format!(
                "a signing key with kid `{kid}` already exists"
            )));
        }
        guard.push(std::sync::Arc::new(keys));
        log::info!("passport: added signing key {kid}; it is now the current signing key");
        Ok(kid)
    }

    /// Retire a signing key by `kid`: it leaves the JWKS, and tokens
    /// signed with it stop verifying. Only call this after every
    /// token signed with the old key has expired (access tokens live
    /// `access_token_minutes`; ID tokens are short-lived; refresh
    /// tokens are never signed). Returns whether a key was retired.
    /// The last remaining key cannot be retired — the server must
    /// always have a signing key.
    ///
    /// Like [`Passport::add_signing_key`], this only affects this
    /// process's in-memory key store: a key retired here is still
    /// present in every other instance (and returns on restart,
    /// since the store is rebuilt from config). Retire a key for
    /// real by removing its public PEM from
    /// `PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM` and restarting.
    #[deprecated(since = "0.4.0", note = "use `passport.keys().retire()` instead")]
    pub fn retire_signing_key(&self, kid: &str) -> Result<bool, PassportError> {
        // Initialize the store from config first (see
        // `add_signing_key`): retiring before any JWT use must see
        // the configured key, not an empty store.
        self.jwt_all_keys()?;
        let mut guard = self
            .jwt_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(position) = guard.iter().position(|held| held.kid == kid) else {
            return Ok(false);
        };
        if guard.len() == 1 {
            return Err(PassportError::InvalidRequest(
                "cannot retire the only signing key".to_string(),
            ));
        }
        guard.remove(position);
        log::info!("passport: retired signing key {kid}");
        Ok(true)
    }

    /// The `kid` of the current signing key (the newest key).
    #[deprecated(since = "0.4.0", note = "use `passport.keys().current_kid()` instead")]
    pub fn current_signing_kid(&self) -> Result<String, PassportError> {
        Ok(self.jwt_keys()?.kid.clone())
    }

    /// How many signing/verification keys are active (the signing
    /// key plus every additional public key).
    #[deprecated(since = "0.4.0", note = "use `passport.keys().count()` instead")]
    pub fn signing_key_count(&self) -> Result<usize, PassportError> {
        Ok(self.jwt_all_keys()?.len())
    }

    /// Sign `claims` as an RS256 JWT, with the current key's `kid`
    /// in the header. Internal: ID tokens and JWT access tokens are
    /// minted through this.
    pub(crate) fn sign_jwt<T: serde::Serialize>(
        &self,
        claims: &T,
    ) -> Result<String, PassportError> {
        let keys = self.jwt_keys()?;
        crate::jwt::sign_jwt(&keys, claims)
    }

    /// Verify an RS256 JWT's signature and expiry, and its `iss`
    /// against this server's issuer. Every active key is tried, so
    /// a token signed with a retiring key still verifies. Returns
    /// the decoded claims. The caller checks `aud` and `sub` itself.
    pub(crate) fn verify_jwt<T: serde::de::DeserializeOwned>(
        &self,
        token: &str,
    ) -> Result<T, PassportError> {
        let keys = self.jwt_all_keys()?;
        let mut storage_error: Option<PassportError> = None;
        for key in &keys {
            match crate::jwt::verify_jwt(key, token, Some(&self.issuer)) {
                Ok(claims) => return Ok(claims),
                Err(PassportError::Storage(detail)) => {
                    storage_error = Some(PassportError::Storage(detail));
                }
                Err(_) => continue,
            }
        }
        match storage_error {
            Some(error) => Err(error),
            None => Err(PassportError::InvalidGrant(
                "invalid JWT: the signature does not verify against any active key".to_string(),
            )),
        }
    }

    /// The JSON Web Key Set: every active public key as a JWK, for
    /// `/.well-known/jwks.json`.
    pub(crate) fn jwks(&self) -> Result<serde_json::Value, PassportError> {
        let keys = self.jwt_all_keys()?;
        Ok(serde_json::json!({
            "keys": keys.iter().map(|key| crate::jwt::jwk_json(key)).collect::<Vec<_>>(),
        }))
    }

    /// Where guests are sent to sign in before authorizing a client.
    pub fn login_url(&self) -> &str {
        &self.login_url
    }

    /// The URL prefix the OAuth routes live under.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The scopes this server grants.
    pub fn configured_scopes(&self) -> &[String] {
        &self.scopes
    }

    /// Whether `scope` is one this server grants. `openid` is always
    /// valid: it is a protocol scope (OpenID Connect), not a resource
    /// permission, so it does not need to be in the configured scope
    /// list — asking for it is what turns a flow into an OIDC flow.
    /// A configured wildcard covers its namespace (`notes.*` in the
    /// config makes `notes.read` valid).
    pub fn scope_is_valid(&self, scope: &str) -> bool {
        scope == "openid" || self.scopes.iter().any(|held| scope_matches(held, scope))
    }

    /// The scopes this server advertises, for the discovery document:
    /// the configured scopes plus `openid`.
    pub fn scopes_supported(&self) -> Vec<String> {
        let mut scopes = self.scopes.clone();
        if !scopes.iter().any(|scope| scope == "openid") {
            scopes.push("openid".to_string());
        }
        scopes
    }

    /// Fail when any of `scopes` isn't one this server grants.
    pub fn validate_scopes(&self, scopes: &[String]) -> Result<(), PassportError> {
        if scopes.len() > 256 {
            return Err(PassportError::InvalidScope(
                "too many scopes requested".to_string(),
            ));
        }
        for scope in scopes {
            if scope.len() > MAX_SCOPE_LEN {
                return Err(PassportError::InvalidScope(format!(
                    "scope `{scope}` is longer than {MAX_SCOPE_LEN} characters"
                )));
            }
            if !self.scope_is_valid(scope) {
                return Err(PassportError::InvalidScope(format!(
                    "`{scope}` isn't a scope this server grants"
                )));
            }
        }
        Ok(())
    }

    /// Fail when any of `scopes` isn't one this client may request.
    /// The global list is the ceiling; a client's `allowed_scopes`
    /// narrows it further. The `openid` protocol scope is never
    /// restricted by a client's list.
    pub fn validate_scopes_for_client(
        &self,
        client: &Client,
        scopes: &[String],
    ) -> Result<(), PassportError> {
        self.validate_scopes(scopes)?;
        if let Some(allowed) = &client.allowed_scopes {
            for scope in scopes {
                if scope != "openid" && !allowed.iter().any(|held| scope_matches(held, scope)) {
                    return Err(PassportError::InvalidScope(format!(
                        "`{scope}` isn't a scope this client may request"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Whether this client must use PKCE, under the configured mode
    /// and its own per-client override.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().pkce_required_for()` instead"
    )]
    pub fn pkce_required_for(&self, client: &Client) -> bool {
        client.pkce_required(&self.pkce_mode)
    }

    /// The configured PKCE mode (`public`, `all`, or `off`).
    pub fn pkce_mode(&self) -> &str {
        &self.pkce_mode
    }

    // -- clients -------------------------------------------------------

    /// Validate a client name and its redirect URIs (A-M1): a name is
    /// required and bounded; every redirect URI must be an absolute
    /// URL the server may send a code to (https, or http on localhost),
    /// with no fragment and no duplicates.
    fn validate_client_input(
        name: &str,
        redirect_uris: &[String],
        is_public: bool,
    ) -> Result<(), PassportError> {
        if name.trim().is_empty() {
            return Err(PassportError::InvalidRequest(
                "the client name is required".into(),
            ));
        }
        if name.len() > MAX_NAME_LEN {
            return Err(PassportError::InvalidRequest(format!(
                "the client name is longer than {MAX_NAME_LEN} characters"
            )));
        }
        let mut seen: Vec<&str> = Vec::new();
        for uri in redirect_uris {
            if !valid_client_redirect_uri(uri, is_public) {
                return Err(PassportError::InvalidRequest(format!(
                    "`{uri}` isn't a valid redirect URI (https, http on loopback, or — for public clients — a reverse-domain custom scheme like com.example.app:/cb; no fragment)"
                )));
            }
            if seen.contains(&uri.as_str()) {
                return Err(PassportError::InvalidRequest(format!(
                    "redirect URI `{uri}` is listed twice"
                )));
            }
            seen.push(uri.as_str());
        }
        Ok(())
    }

    /// Create a confidential client (one with a secret). Returns the
    /// client and its plaintext secret — the secret is shown once, at
    /// creation, and only its encrypted form (or hash, when no
    /// encryption key is configured) is stored.
    #[deprecated(since = "0.4.0", note = "use `passport.clients().create()` instead")]
    pub async fn create_client(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
        personal_access: bool,
    ) -> laravel::Result<(Client, String)> {
        self.create_client_with_options(
            name,
            user_id,
            redirect_uris,
            personal_access,
            ClientOptions::default(),
        )
        .await
    }

    /// Create a confidential client, with per-client configuration
    /// (token lifetimes, allowed scopes). The allowed scopes must
    /// each be a scope the server grants.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().create_with_options()` instead"
    )]
    pub async fn create_client_with_options(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
        personal_access: bool,
        options: ClientOptions,
    ) -> laravel::Result<(Client, String)> {
        // A confidential client (it has a secret): no custom scheme.
        Self::validate_client_input(name, redirect_uris, false)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        if let Some(allowed) = options.allowed_scopes.as_deref() {
            self.validate_scopes(allowed)
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
        }
        let secret = random_token(40).map_err(|error| laravel::Error::msg(error.to_string()))?;
        let (stored_secret, secret_encrypted) = self
            .store_client_secret(&secret)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        let allowed_scopes = options
            .allowed_scopes
            .as_deref()
            .map(|scopes| scopes.join(","));
        let skip_consent = options.skip_consent.unwrap_or(false);
        let resource_server = options.resource_server.unwrap_or(false);
        // Transaction-wrapped: no unique key on the new client,
        // so a lost-connection retry would create a second live
        // client with the same secret, unknown to the caller.
        let id = db::transaction(async |_tx| {
            db::table("oauth_clients").insert_get_id(
                db::values! {
                    user_id: user_id,
                    name: name,
                    secret: stored_secret,
                    redirect_uris: serde_json::to_string(redirect_uris).unwrap_or_else(|_| "[]".into()),
                    personal_access_client: personal_access,
                    revoked: false,
                    pkce_required: Option::<bool>::None,
                    access_token_minutes: options.access_token_minutes.map(i64::try_from).transpose().map_err(|_| laravel::Error::msg("access_token_minutes is too large"))?,
                    refresh_token_minutes: options.refresh_token_minutes.map(i64::try_from).transpose().map_err(|_| laravel::Error::msg("refresh_token_minutes is too large"))?,
                    allowed_scopes: allowed_scopes,
                    secret_encrypted: secret_encrypted,
                    skip_consent: skip_consent,
                    resource_server: resource_server,
                },
                "id",
            )
            .await
        })
        .await?;
        Ok((
            Client {
                id,
                user_id,
                name: name.to_owned(),
                redirect_uris: redirect_uris.to_vec(),
                personal_access_client: personal_access,
                revoked: false,
                has_secret: true,
                pkce_required: None,
                access_token_minutes: options.access_token_minutes,
                refresh_token_minutes: options.refresh_token_minutes,
                allowed_scopes: options.allowed_scopes,
                jwks_uri: None,
                jwks: None,
                token_endpoint_auth_method: None,
                grant_types: None,
                response_types: None,
                sector_identifier_uri: None,
                frontchannel_logout_uri: None,
                backchannel_logout_uri: None,
                post_logout_redirect_uris: Vec::new(),
                skip_consent,
                resource_server,
                secret_encrypted,
            },
            secret,
        ))
    }

    /// Create a public client (no secret — it authenticates with PKCE).
    /// New public clients are recorded PKCE-required, so the
    /// requirement survives a later server default change.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().create_public()` instead"
    )]
    pub async fn create_public_client(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
    ) -> laravel::Result<Client> {
        self.create_public_client_with_options(
            name,
            user_id,
            redirect_uris,
            ClientOptions::default(),
        )
        .await
    }

    /// Create a public client, with per-client configuration (token
    /// lifetimes, allowed scopes).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().create_public_with_options()` instead"
    )]
    pub async fn create_public_client_with_options(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
        options: ClientOptions,
    ) -> laravel::Result<Client> {
        // A public client (no secret): reverse-domain custom schemes
        // are allowed, so a native app can register its scheme.
        Self::validate_client_input(name, redirect_uris, true)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        if let Some(allowed) = options.allowed_scopes.as_deref() {
            self.validate_scopes(allowed)
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
        }
        let allowed_scopes = options
            .allowed_scopes
            .as_deref()
            .map(|scopes| scopes.join(","));
        let skip_consent = options.skip_consent.unwrap_or(false);
        let resource_server = options.resource_server.unwrap_or(false);
        // Transaction-wrapped: no unique key on the new client,
        // so a lost-connection retry would create a second live
        // client with the same secret, unknown to the caller.
        let id = db::transaction(async |_tx| {
            db::table("oauth_clients").insert_get_id(
                db::values! {
                    user_id: user_id,
                    name: name,
                    secret: Option::<String>::None,
                    redirect_uris: serde_json::to_string(redirect_uris).unwrap_or_else(|_| "[]".into()),
                    personal_access_client: false,
                    revoked: false,
                    pkce_required: Some(true),
                    access_token_minutes: options.access_token_minutes.map(i64::try_from).transpose().map_err(|_| laravel::Error::msg("access_token_minutes is too large"))?,
                    refresh_token_minutes: options.refresh_token_minutes.map(i64::try_from).transpose().map_err(|_| laravel::Error::msg("refresh_token_minutes is too large"))?,
                    allowed_scopes: allowed_scopes,
                    skip_consent: skip_consent,
                    resource_server: resource_server,
                },
                "id",
            )
            .await
        })
        .await?;
        Ok(Client {
            id,
            user_id,
            name: name.to_owned(),
            redirect_uris: redirect_uris.to_vec(),
            personal_access_client: false,
            revoked: false,
            has_secret: false,
            pkce_required: Some(true),
            access_token_minutes: options.access_token_minutes,
            refresh_token_minutes: options.refresh_token_minutes,
            allowed_scopes: options.allowed_scopes,
            jwks_uri: None,
            jwks: None,
            token_endpoint_auth_method: None,
            grant_types: None,
            response_types: None,
            sector_identifier_uri: None,
            frontchannel_logout_uri: None,
            backchannel_logout_uri: None,
            post_logout_redirect_uris: Vec::new(),
            skip_consent,
            resource_server,
            secret_encrypted: false,
        })
    }

    /// Every client owned by `user_id`, oldest first — including
    /// revoked ones, so a management screen can show them. Clients
    /// created without an owner (`user_id` NULL) belong to no one
    /// and are never listed here.
    #[deprecated(since = "0.4.0", note = "use `passport.clients().list()` instead")]
    pub async fn list_clients(&self, user_id: i64) -> laravel::Result<Vec<Client>> {
        let rows = db::table("oauth_clients")
            .filter(db::col("user_id").eq(user_id))
            .order_by("id")
            .get::<ClientRow>()
            .await?;
        Ok(rows.into_iter().map(Client::from).collect())
    }

    /// Change a client's name and/or redirect URIs. A field left as
    /// `None` is unchanged. The new values are validated exactly as
    /// at creation (https, http on loopback, or — for public clients
    /// — a reverse-domain custom scheme, with no fragment and no
    /// duplicates). Returns the updated client, or an error when the
    /// client does not exist.
    /// Per-client lifetimes and allowed scopes change through
    /// [`Passport::update_client_options`].
    #[deprecated(since = "0.4.0", note = "use `passport.clients().update()` instead")]
    pub async fn update_client(
        &self,
        id: i64,
        name: Option<String>,
        redirect_uris: Option<Vec<String>>,
    ) -> laravel::Result<Client> {
        let Some(mut client) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        if let Some(name) = name.as_deref() {
            if name.trim().is_empty() || name.len() > MAX_NAME_LEN {
                return Err(laravel::Error::msg(
                    "the client name is required and at most 200 characters",
                ));
            }
            client.name = name.to_owned();
        }
        if let Some(redirect_uris) = redirect_uris.as_deref() {
            Self::validate_client_input(&client.name, redirect_uris, !client.is_confidential())
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
            client.redirect_uris = redirect_uris.to_vec();
        }
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! {
                name: client.name.clone(),
                redirect_uris: serde_json::to_string(&client.redirect_uris).unwrap_or_else(|_| "[]".into()),
            })
            .await?;
        Ok(client)
    }

    /// Set a client's per-client configuration, replacing it
    /// entirely: `None` means the server default. An empty
    /// `allowed_scopes` list also means the server default (any
    /// server scope). Returns the updated client, or an error when
    /// the client does not exist.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().update_options()` instead"
    )]
    pub async fn update_client_options(
        &self,
        id: i64,
        options: ClientOptions,
    ) -> laravel::Result<Client> {
        let Some(mut client) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        if let Some(allowed) = options.allowed_scopes.as_deref() {
            self.validate_scopes(allowed)
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
        }
        client.access_token_minutes = options.access_token_minutes;
        client.refresh_token_minutes = options.refresh_token_minutes;
        client.allowed_scopes = options.allowed_scopes.filter(|scopes| !scopes.is_empty());
        if let Some(skip_consent) = options.skip_consent {
            client.skip_consent = skip_consent;
        }
        if let Some(resource_server) = options.resource_server {
            client.resource_server = resource_server;
        }
        let allowed_scopes = client
            .allowed_scopes
            .as_deref()
            .map(|scopes| scopes.join(","));
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! {
                access_token_minutes: client.access_token_minutes.map(i64::try_from).transpose().map_err(|_| laravel::Error::msg("access_token_minutes is too large"))?,
                refresh_token_minutes: client.refresh_token_minutes.map(i64::try_from).transpose().map_err(|_| laravel::Error::msg("refresh_token_minutes is too large"))?,
                allowed_scopes: allowed_scopes,
                skip_consent: client.skip_consent,
                resource_server: client.resource_server,
            })
            .await?;
        Ok(client)
    }

    /// Set a client's first-party consent flag directly. Only for
    /// apps you control and trust — see [`Client::skip_consent`].
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().set_skip_consent()` instead"
    )]
    pub async fn set_client_skip_consent(
        &self,
        id: i64,
        skip_consent: bool,
    ) -> laravel::Result<()> {
        let Some(_) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! { skip_consent: skip_consent })
            .await?;
        Ok(())
    }

    /// Mark a client as a resource server, or unmark it. A resource
    /// server may introspect tokens issued to other clients; without
    /// the flag, a token only answers to the client it was issued
    /// to. Only for services you control and trust — see
    /// [`Client::resource_server`].
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().set_resource_server()` instead"
    )]
    pub async fn set_client_resource_server(
        &self,
        id: i64,
        resource_server: bool,
    ) -> laravel::Result<()> {
        let Some(_) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! { resource_server: resource_server })
            .await?;
        Ok(())
    }

    /// Issue a client a fresh secret, and return it — once. Only the
    /// encrypted form (or hash, when no encryption key is configured)
    /// is stored, and the old secret stops working immediately.
    /// A public client has no secret to rotate. Rotating the secret
    /// does not invalidate the client's outstanding tokens: the
    /// secret authenticates the client, not the tokens.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().rotate_secret()` instead"
    )]
    pub async fn rotate_client_secret(&self, id: i64) -> laravel::Result<String> {
        let Some(client) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        if !client.is_confidential() {
            return Err(laravel::Error::msg(format!(
                "client {id} is public and has no secret to rotate"
            )));
        }
        let secret = random_token(40).map_err(|error| laravel::Error::msg(error.to_string()))?;
        let (stored_secret, secret_encrypted) = self
            .store_client_secret(&secret)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! { secret: stored_secret, secret_encrypted: secret_encrypted })
            .await?;
        log::info!("passport: rotated the secret for client {id}");
        self.record_audit(
            "client_rotated",
            Some(id),
            None,
            None,
            serde_json::json!({}),
        )
        .await;
        Ok(secret)
    }

    /// The client with this ID, or `None`.
    #[deprecated(since = "0.4.0", note = "use `passport.clients().find()` instead")]
    pub async fn find_client(&self, id: i64) -> laravel::Result<Option<Client>> {
        Ok(self.find_client_row(id).await?.map(Client::from))
    }

    pub(crate) async fn find_client_row(&self, id: i64) -> laravel::Result<Option<ClientRow>> {
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .first::<ClientRow>()
            .await
    }

    /// Check a client's credentials: the client must exist, not be
    /// revoked, and — when it has a secret — the secret must match.
    /// Public clients pass with no secret. An over-long secret is
    /// rejected before hashing (R-L5).
    ///
    /// Failed attempts by a confidential client are counted per
    /// client (see `client_auth_max_failures` in the config): at
    /// the configured maximum inside the failure window the client
    /// is locked out for the configured lockout period, and every
    /// authentication — even with the correct secret — is refused
    /// with the same `InvalidClient` as a wrong secret, so the
    /// response is not an oracle for "locked" versus "wrong" versus
    /// "unknown". A success clears the counter. Unknown and revoked
    /// clients are never counted: counting an unknown id would let
    /// an attacker create unbounded rows (and lock an id before it
    /// is ever issued), and a revoked client is already terminal.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().authenticate()` instead"
    )]
    pub async fn authenticate_client(
        &self,
        id: i64,
        secret: Option<&str>,
    ) -> Result<Client, PassportError> {
        let row = self.find_client_row(id).await?;
        let Some(row) = row else {
            log::warn!("passport: client authentication failed for unknown client {id}");
            self.record_audit("auth_failed", Some(id), None, None, serde_json::json!({}))
                .await;
            return Err(PassportError::InvalidClient);
        };
        // The registered token endpoint auth method is a
        // contract: a client registered for `private_key_jwt` or
        // `client_secret_jwt` must not authenticate with a shared
        // secret, even if one was issued at registration. A
        // `none` (public) client authenticates by presenting its
        // client id with NO secret — PKCE and the grant's own
        // proof (code, refresh token, device code) bind the
        // request — but presenting a secret is still refused, so
        // the method cannot be used as a secret fallback.
        if row.token_endpoint_auth_method.as_deref() == Some("none") && secret.is_some() {
            log::warn!(
                "passport: client authentication failed for client {id} (secret presented for a `none` auth method)"
            );
            self.record_audit("auth_failed", Some(id), None, None, serde_json::json!({}))
                .await;
            return Err(PassportError::InvalidClient);
        }
        if matches!(
            row.token_endpoint_auth_method.as_deref(),
            Some("private_key_jwt" | "client_secret_jwt")
        ) {
            log::warn!(
                "passport: client authentication failed for client {id} (secret presented for a non-secret auth method)"
            );
            self.record_audit("auth_failed", Some(id), None, None, serde_json::json!({}))
                .await;
            return Err(PassportError::InvalidClient);
        }
        if row.revoked {
            log::warn!("passport: client authentication failed for revoked client {id}");
            self.record_audit("auth_failed", Some(id), None, None, serde_json::json!({}))
                .await;
            return Err(PassportError::InvalidClient);
        }
        if row.token_endpoint_auth_method.as_deref() != Some("none") {
            if let Some(stored) = row.secret.as_deref() {
                // Fail closed: if the lockout state cannot be read
                // (for example the lockout migration has not run), the
                // authentication is refused as a storage error rather
                // than silently skipping the lockout. Setting
                // `PASSPORT_CLIENT_AUTH_MAX_FAILURES=0` disables the
                // lockout and this read with it.
                if self.client_auth_locked_until(id).await?.is_some() {
                    log::warn!(
                        "passport: client authentication refused for client {id} (locked out)"
                    );
                    self.record_audit(
                        "auth_failed",
                        Some(id),
                        None,
                        None,
                        serde_json::json!({"reason": "locked"}),
                    )
                    .await;
                    return Err(PassportError::InvalidClient);
                }
                let failure = match secret {
                    None => Some("no secret"),
                    Some(secret) if secret.len() > MAX_SECRET_LEN => Some("over-long secret"),
                    Some(secret) if !self.client_secret_matches(secret, stored) => {
                        Some("secret mismatch")
                    }
                    Some(_) => None,
                };
                if let Some(reason) = failure {
                    log::warn!("passport: client authentication failed for client {id} ({reason})");
                    self.record_client_auth_failure(id).await?;
                    self.record_audit(
                        "auth_failed",
                        Some(id),
                        None,
                        None,
                        serde_json::json!({"reason": reason}),
                    )
                    .await;
                    return Err(PassportError::InvalidClient);
                }
                self.clear_client_auth_failures(id).await?;
            }
        }
        Ok(Client::from(row))
    }

    /// Whether the client-auth lockout is enabled at all
    /// (`client_auth_max_failures` above zero).
    pub(crate) fn client_auth_lockout_enabled(&self) -> bool {
        self.client_auth_max_failures > 0
    }

    /// When client `id`'s lockout ends (Unix seconds), or `None`
    /// when the client is not locked out (including when the
    /// lockout is disabled). This is the operator's view, exposed
    /// as `passport.clients().auth_locked_until(id)`; the token
    /// endpoint itself never reveals it.
    pub(crate) async fn client_auth_locked_until(
        &self,
        id: i64,
    ) -> Result<Option<i64>, PassportError> {
        if !self.client_auth_lockout_enabled() {
            return Ok(None);
        }
        let row = db::table("oauth_client_auth_lockouts")
            .filter(db::col("client_id").eq(id))
            .first::<ClientAuthLockoutRow>()
            .await?;
        Ok(row
            .and_then(|row| row.locked_until)
            .filter(|locked_until| *locked_until > now_unix()))
    }

    /// Count one failed client authentication for client `id`,
    /// locking the client when the count reaches the configured
    /// maximum inside the failure window. The increment is one
    /// conditional `UPDATE`, so concurrent failures cannot lose
    /// each other's counts; the lock is set with a second
    /// conditional update so the `client_auth_locked` audit event
    /// is recorded once, by the failure that crossed the line.
    pub(crate) async fn record_client_auth_failure(&self, id: i64) -> Result<(), PassportError> {
        if !self.client_auth_lockout_enabled() {
            return Ok(());
        }
        let now = now_unix();
        let window =
            i64::try_from(self.client_auth_failure_window_seconds.max(1)).unwrap_or(i64::MAX);
        let cutoff = now.saturating_sub(window);
        // Restart the window when the last one has expired, else
        // increment. `CASE` is portable across SQLite, Postgres,
        // and MySQL, unlike vendor upsert syntax.
        // Transaction-wrapped relative increment: a retry must
        // not count one failure twice.
        let updated = db::transaction(async |tx| {
            laravel::db::query!(
                tx,
                "UPDATE oauth_client_auth_lockouts SET failed_attempts = CASE WHEN window_started_at <= {cutoff} THEN 1 ELSE failed_attempts + 1 END, window_started_at = CASE WHEN window_started_at <= {cutoff} THEN {now} ELSE window_started_at END WHERE client_id = {id}"
            )
            .update()
            .await
        })
        .await?;
        if updated == 0 {
            // First failure for this client. A concurrent first
            // failure may win the insert; then this one counts
            // through the update instead of failing.
            let inserted = db::transaction(async |_tx| {
                db::table("oauth_client_auth_lockouts")
                    .insert(db::values! {
                        client_id: id,
                        failed_attempts: 1,
                        window_started_at: now,
                        locked_until: Option::<i64>::None,
                    })
                    .await
            })
            .await;
            if inserted.is_err() {
                db::transaction(async |tx| {
                    laravel::db::query!(
                        tx,
                        "UPDATE oauth_client_auth_lockouts SET failed_attempts = failed_attempts + 1 WHERE client_id = {id}"
                    )
                    .update()
                    .await
                })
                .await?;
            }
        }
        let Some(row) = db::table("oauth_client_auth_lockouts")
            .filter(db::col("client_id").eq(id))
            .first::<ClientAuthLockoutRow>()
            .await?
        else {
            return Ok(());
        };
        if row.failed_attempts >= i64::from(self.client_auth_max_failures)
            && row.locked_until.is_none_or(|until| until <= now)
        {
            let lockout = i64::try_from(self.client_auth_lockout_seconds).unwrap_or(i64::MAX);
            let locked_until = now.saturating_add(lockout);
            let locked = laravel::db::query!(
                "UPDATE oauth_client_auth_lockouts SET locked_until = {locked_until} WHERE client_id = {id} AND (locked_until IS NULL OR locked_until <= {now})"
            )
            .update()
            .await?;
            if locked > 0 {
                log::warn!(
                    "passport: client {id} locked out after {} failed authentications, until {locked_until}",
                    row.failed_attempts
                );
                self.record_audit(
                    "client_auth_locked",
                    Some(id),
                    None,
                    None,
                    serde_json::json!({
                        "failed_attempts": row.failed_attempts,
                        "locked_until": locked_until,
                    }),
                )
                .await;
            }
        }
        Ok(())
    }

    /// Clear client `id`'s failure counter after a successful
    /// authentication. Deleting the row (rather than zeroing it)
    /// keeps the table to clients with recent failures only.
    pub(crate) async fn clear_client_auth_failures(&self, id: i64) -> Result<(), PassportError> {
        if !self.client_auth_lockout_enabled() {
            return Ok(());
        }
        laravel::db::query!("DELETE FROM oauth_client_auth_lockouts WHERE client_id = {id}")
            .delete()
            .await?;
        Ok(())
    }

    /// End client `id`'s lockout now and clear its failure
    /// counter: the operator's override, exposed as
    /// `passport.clients().unlock_auth(id)`. Returns whether a
    /// lockout row existed. Audited as `client_auth_unlocked` when
    /// it clears one, so the trail shows who was let back in.
    pub(crate) async fn unlock_client_auth(&self, id: i64) -> laravel::Result<bool> {
        let deleted =
            laravel::db::query!("DELETE FROM oauth_client_auth_lockouts WHERE client_id = {id}")
                .delete()
                .await?;
        if deleted > 0 {
            log::info!("passport: client {id} authentication lockout cleared by operator");
            self.record_audit(
                "client_auth_unlocked",
                Some(id),
                None,
                None,
                serde_json::json!({}),
            )
            .await;
        }
        Ok(deleted > 0)
    }

    /// Revoke a client — and all of its tokens and codes (A-L12).
    /// Revoking the client alone used to leave its outstanding tokens
    /// live until they expired; now the client's access tokens, their
    /// refresh tokens, and its authorization codes are revoked with it.
    #[deprecated(since = "0.4.0", note = "use `passport.clients().revoke()` instead")]
    pub async fn revoke_client(&self, id: i64) -> laravel::Result<()> {
        let now = now_unix();
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! { revoked: true })
            .await?;
        db::table("oauth_access_tokens")
            .filter(db::col("client_id").eq(id))
            .update(db::values! { revoked: true })
            .await?;
        db::table("oauth_auth_codes")
            .filter(db::col("client_id").eq(id))
            .update(db::values! { revoked: true })
            .await?;
        // Refresh tokens carry no client_id; revoke them through the
        // access tokens they were issued with.
        laravel::db::query!(
            "UPDATE oauth_refresh_tokens SET revoked = true, revoked_at = {now} WHERE access_token_id IN (SELECT id FROM oauth_access_tokens WHERE client_id = {id})"
        )
        .update()
        .await?;
        self.record_audit(
            "client_revoked",
            Some(id),
            None,
            None,
            serde_json::json!({}),
        )
        .await;
        log::info!("passport: revoked client {id} and its tokens");
        Ok(())
    }

    /// Revoke every access and refresh token in a family. Returns how
    /// many rows were revoked. Used by reuse detection and offered to
    /// apps (e.g. "log out everywhere" for one OAuth client).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().revoke_family()` instead"
    )]
    pub async fn revoke_family(&self, family_id: &str) -> laravel::Result<u64> {
        let now = now_unix();
        let mut revoked = 0;
        revoked += db::table("oauth_access_tokens")
            .filter(db::col("family_id").eq(family_id))
            .update(db::values! { revoked: true })
            .await?;
        revoked += db::table("oauth_refresh_tokens")
            .filter(db::col("family_id").eq(family_id))
            .update(db::values! { revoked: true, revoked_at: now })
            .await?;
        self.record_audit(
            "family_revoked",
            None,
            None,
            None,
            serde_json::json!({"family_id": family_id}),
        )
        .await;
        log::warn!("passport: revoked token family {family_id} ({revoked} rows)");
        Ok(revoked)
    }

    /// Revoke every token that acts for a user, across all families.
    /// For "user deleted / compromised account" flows; today the app
    /// would otherwise have to enumerate tokens it cannot enumerate.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().revoke_all_tokens()` instead"
    )]
    pub async fn revoke_all_for_user(&self, user_id: i64) -> laravel::Result<u64> {
        let now = now_unix();
        let mut revoked = 0;
        revoked += db::table("oauth_access_tokens")
            .filter(db::col("user_id").eq(user_id))
            .update(db::values! { revoked: true })
            .await?;
        revoked += laravel::db::query!(
            "UPDATE oauth_refresh_tokens SET revoked = true, revoked_at = {now} WHERE access_token_id IN (SELECT id FROM oauth_access_tokens WHERE user_id = {user_id})"
        )
        .update()
        .await?;
        self.record_audit(
            "user_tokens_revoked",
            None,
            Some(user_id),
            None,
            serde_json::json!({}),
        )
        .await;
        log::warn!("passport: revoked all tokens for user {user_id} ({revoked} rows)");
        Ok(revoked)
    }

    // -- authorization codes -------------------------------------------

    /// Create an authorization code for a user who approved a client.
    /// Returns the plaintext code, once. The PKCE challenge method, when
    /// given, must be `S256` or `plain` — anything else is rejected
    /// here rather than silently treated as S256 at exchange (R-H5).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().create_auth_code()` instead"
    )]
    pub async fn create_auth_code(
        &self,
        user_id: i64,
        client_id: i64,
        scopes: &[String],
        redirect_uri: Option<String>,
        code_challenge: Option<String>,
        code_challenge_method: Option<String>,
    ) -> laravel::Result<String> {
        self.create_auth_code_with_options(
            user_id,
            client_id,
            scopes,
            redirect_uri,
            code_challenge,
            code_challenge_method,
            AuthCodeOptions::default(),
        )
        .await
    }

    /// Create an authorization code, with options (currently just the
    /// OIDC `nonce`). The `auth_time` recorded on the code is now —
    /// the user authenticated at the authorize step that precedes
    /// this call.
    // The seven parameters are the code's inputs (the options struct
    // already bundles the extensible part); bundling more would only
    // rename the call sites, so the lint is allowed here.
    #[allow(clippy::too_many_arguments)]
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().create_auth_code_with_options()` instead"
    )]
    pub async fn create_auth_code_with_options(
        &self,
        user_id: i64,
        client_id: i64,
        scopes: &[String],
        redirect_uri: Option<String>,
        code_challenge: Option<String>,
        code_challenge_method: Option<String>,
        options: AuthCodeOptions,
    ) -> laravel::Result<String> {
        if !self.user_valid(user_id).await {
            return Err(laravel::Error::msg(format!(
                "user {user_id} is no longer valid (deleted or suspended)"
            )));
        }
        if let Some(method) = code_challenge_method.as_deref() {
            if method != "S256" && method != "plain" {
                return Err(laravel::Error::msg(format!(
                    "unsupported PKCE method `{method}` (use S256 or plain)"
                )));
            }
        }
        if let Some(challenge) = code_challenge.as_deref() {
            if challenge.len() > MAX_CREDENTIAL_LEN {
                return Err(laravel::Error::msg(format!(
                    "the PKCE challenge is longer than {MAX_CREDENTIAL_LEN} characters"
                )));
            }
        }
        if let Some(nonce) = options.nonce.as_deref() {
            if nonce.len() > MAX_CREDENTIAL_LEN {
                return Err(laravel::Error::msg(format!(
                    "the nonce is longer than {MAX_CREDENTIAL_LEN} characters"
                )));
            }
        }
        self.validate_scopes(scopes)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        if let Some(details) = options.authorization_details.as_deref() {
            Self::validate_authorization_details(details)
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
        }
        if let Some(resource) = options.resource.as_deref() {
            self.validate_resources(&split_scopes(resource))
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
        }
        let code = random_token(40).map_err(|error| laravel::Error::msg(error.to_string()))?;
        let (_, expires_at) = expiry_unix(now_unix(), self.auth_code_minutes);
        let auth_time = now_unix();
        // Transaction-wrapped one-time-code inserts: a retry
        // hitting the PK hash would error and the committed code
        // would never reach the caller.
        db::transaction(async |_tx| {
            db::table("oauth_auth_codes")
                .insert(db::values! {
                    id: hash_token(&code),
                    user_id: user_id,
                    client_id: client_id,
                    scopes: serde_json::to_string(scopes).unwrap_or_else(|_| "[]".into()),
                    redirect_uri: redirect_uri,
                    code_challenge: code_challenge,
                    code_challenge_method: code_challenge_method,
                    expires_at: expires_at,
                    revoked: false,
                    nonce: options.nonce,
                    auth_time: auth_time,
                    dpop_jkt: options.dpop_jkt,
                    authorization_details: options.authorization_details,
                    resource: options.resource,
                    acr: options.acr,
                })
                .await
        })
        .await?;
        Ok(code)
    }

    /// Exchange an authorization code for tokens. The code works once.
    ///
    /// The order matters (Q3): the code is validated *before* it is
    /// claimed, so a failed exchange does not burn it — a validation
    /// failure leaves the code usable for a correct retry. Single use
    /// is enforced by the claim itself: a conditional update whose
    /// affected-row count is the decision (R-H1), so two concurrent
    /// exchanges cannot both succeed.
    /// The authorization-code grant (RFC 6749 §4.1.3): exchange a
    /// code for a token pair. Without a DPoP proof this is the
    /// ordinary bearer flow. The caller must have authenticated the
    /// client first: a revoked client is rejected with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().exchange_code()` instead"
    )]
    pub async fn exchange_code(
        &self,
        code: &str,
        client: &Client,
        redirect_uri: Option<&str>,
        code_verifier: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        self.exchange_code_with_dpop(code, client, redirect_uri, code_verifier, None)
            .await
    }

    /// The authorization-code grant with an optional DPoP proof
    /// (RFC 9449 §5): when `dpop` is given, the issued access token
    /// is bound to the proof's key (`cnf.jkt`) and the response says
    /// `token_type: DPoP`. The proof must already be validated (see
    /// [`Passport::validate_dpop_proof`]); this method only binds.
    /// The caller must have authenticated the client first: a revoked
    /// client is rejected with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().exchange_code_with_dpop()` instead"
    )]
    pub async fn exchange_code_with_dpop(
        &self,
        code: &str,
        client: &Client,
        redirect_uri: Option<&str>,
        code_verifier: Option<&str>,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        if code.len() > MAX_CREDENTIAL_LEN {
            return Err(PassportError::InvalidGrant(
                "the authorization code is unknown".into(),
            ));
        }
        let row = db::table("oauth_auth_codes")
            .filter(db::col("id").eq(hash_token(code)))
            .first::<AuthCodeRow>()
            .await?;
        let Some(row) = row else {
            return Err(PassportError::InvalidGrant(
                "the authorization code is unknown".into(),
            ));
        };
        // Validate everything before claiming, so a failed exchange
        // leaves the code usable (Q3).
        if !self.user_valid(row.user_id).await {
            return Err(PassportError::InvalidGrant(
                "the user is no longer valid (deleted or suspended)".into(),
            ));
        }
        if row.revoked {
            // A replay of a code that already issued a pair is a
            // compromise (RFC 6749 section 4.1.2): revoke the family
            // the code minted and record it, whoever presents it.
            if let Some(family_id) = row.family_id.as_deref() {
                if let Err(error) = self.revoke_family(family_id).await {
                    // The replay is still refused — but a failed
                    // revocation must not pass silently, or the
                    // family stays live after a detected replay.
                    log::error!(
                        "passport: could not revoke family {family_id} after an authorization-code replay: {error}"
                    );
                }
                self.record_audit(
                    "auth_code_replay_detected",
                    Some(client.id),
                    Some(row.user_id),
                    None,
                    serde_json::json!({ "family_id": family_id }),
                )
                .await;
            }
            return Err(PassportError::InvalidGrant(
                "the authorization code was already used".into(),
            ));
        }
        if row.expires_at <= now_unix() {
            return Err(PassportError::InvalidGrant(
                "the authorization code has expired".into(),
            ));
        }
        if row.client_id != client.id {
            return Err(PassportError::InvalidGrant(
                "the authorization code belongs to another client".into(),
            ));
        }
        if row.redirect_uri.as_deref() != redirect_uri {
            return Err(PassportError::InvalidGrant(
                "redirect_uri doesn't match the authorization request".into(),
            ));
        }
        // DPoP completion (RFC 9449 §10): when the code was bound
        // to a key at authorize time, the exchange must present a
        // proof for that same key.
        if let Some(bound) = row.dpop_jkt.as_deref() {
            match dpop {
                Some(proof) if proof.jkt == bound => {}
                _ => {
                    return Err(PassportError::InvalidDpopProof(
                        "this code is DPoP-bound; exchange requires a DPoP proof for the same key"
                            .into(),
                    ));
                }
            }
        }
        if let Some(challenge) = row.code_challenge.as_deref() {
            let Some(verifier) = code_verifier else {
                return Err(PassportError::InvalidGrant(
                    "this code needs a PKCE verifier".into(),
                ));
            };
            if verifier.len() > MAX_CREDENTIAL_LEN {
                return Err(PassportError::InvalidGrant(
                    "the PKCE verifier doesn't match the challenge".into(),
                ));
            }
            let matches = match row.code_challenge_method.as_deref() {
                Some("plain") => constant_time_eq(verifier.as_bytes(), challenge.as_bytes()),
                _ => constant_time_eq(
                    URL_SAFE_NO_PAD
                        .encode(Sha256::digest(verifier.as_bytes()))
                        .as_bytes(),
                    challenge.as_bytes(),
                ),
            };
            if !matches {
                return Err(PassportError::InvalidGrant(
                    "the PKCE verifier doesn't match the challenge".into(),
                ));
            }
        }
        // Claim the code and issue the pair in one transaction, so a
        // failure cannot leave the code claimed with no pair issued
        // (R-H1, R-M4). The claim is a conditional update whose
        // affected-row count is the decision: only the exchange that
        // changes exactly one row owns the code, so two concurrent
        // exchanges cannot both succeed.
        let scopes: Vec<String> = serde_json::from_str(&row.scopes).unwrap_or_default();
        let family_id = random_token(40)?;
        let code_id = row.id.clone();
        let user_id = row.user_id;
        let code_nonce = row.nonce.clone();
        let code_auth_time = row.auth_time;
        let code_details = row.authorization_details.clone();
        let code_resource = row.resource.clone();
        let code_acr = row.acr.clone();
        // Mint the ID token BEFORE the transaction commits: signing
        // can fail (a bad `jwt_private_key_pem`), and a pair
        // committed before the mint fails is orphaned — the caller
        // gets an error and never sees the tokens, and a retry hits
        // the replay path and revokes the family. Minting is a pure
        // function of values known here, so a failed mint leaves
        // nothing stored and the code usable.
        let lifetime_minutes = client
            .access_token_minutes
            .unwrap_or(self.access_token_minutes);
        let (expires_in, _) = expiry_unix(now_unix(), lifetime_minutes);
        let id_token = self
            .mint_id_token(
                user_id,
                client,
                &scopes,
                expires_in,
                code_nonce.as_deref(),
                code_auth_time,
                code_acr.as_deref(),
            )
            .await?;
        let pair = db::transaction(async |tx| {
            // The claim also writes the family back to the code row
            // in the same conditional update, so the claim and the
            // family write are atomic.
            let claimed = laravel::db::query!(
                tx,
                "UPDATE oauth_auth_codes SET revoked = true, family_id = {family_id} WHERE id = {code_id} AND revoked = false"
            )
            .update()
            .await?;
            if claimed == 0 {
                return Ok(None);
            }
            let pair = self
                .insert_pair_tx(
                    tx,
                    Some(user_id),
                    client,
                    None,
                    &scopes,
                    true,
                    false,
                    &family_id,
                    code_nonce.as_deref(),
                    code_auth_time,
                    dpop.map(|proof| proof.jkt.as_str()),
                    code_details.as_deref(),
                    code_resource.as_deref(),
                    None,
                    code_acr.as_deref(),
                    None,
                )
                .await?;
            Ok(Some(pair))
        })
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        let Some(mut pair) = pair else {
            // The conditional update affected zero rows: another
            // exchange claimed the code first. Re-read the code row
            // to get the family the winning exchange wrote, then
            // revoke it and record the replay.
            let row = db::table("oauth_auth_codes")
                .filter(db::col("id").eq(code_id.clone()))
                .first::<AuthCodeRow>()
                .await
                .map_err(|error| PassportError::Storage(error.to_string()))?;
            if let Some(row) = row {
                if let Some(family_id) = row.family_id.as_deref() {
                    if let Err(error) = self.revoke_family(family_id).await {
                        log::error!(
                            "passport: could not revoke family {family_id} after an authorization-code replay: {error}"
                        );
                    }
                    self.record_audit(
                        "auth_code_replay_detected",
                        Some(client.id),
                        Some(row.user_id),
                        None,
                        serde_json::json!({ "family_id": family_id }),
                    )
                    .await;
                }
            }
            return Err(PassportError::InvalidGrant(
                "the authorization code was already used".into(),
            ));
        };
        // The ID token was minted before the transaction (see above),
        // so a signing failure could not orphan this pair.
        pair.id_token = id_token;
        log::info!(
            "passport: issued token pair for client {} user {} (family {family_id})",
            client.id,
            row.user_id
        );
        self.record_audit(
            "token_issued",
            Some(client.id),
            Some(user_id),
            None,
            serde_json::json!({"grant": "authorization_code", "family_id": family_id}),
        )
        .await;
        Ok(pair)
    }

    // -- tokens ----------------------------------------------------------

    /// Insert an access token and, when `with_refresh`, its refresh
    /// token, inside the given transaction. Both rows are written or
    /// neither is (R-M4) — a crash cannot leave an access token with
    /// no refresh token. Token strings are generated inside the
    /// transaction, so a retried attempt generates fresh strings.
    /// `nonce` and `auth_time` are the OIDC values from the
    /// authorization code (or the token being rotated); they are
    /// stored on the access token row so a refresh can mint a fresh
    /// ID token with the same nonce and auth time. The token
    /// lifetimes come from the client when it overrides them, else
    /// from the server-wide config (personal tokens always use the
    /// server-wide personal lifetime).
    // The eleven parameters are the pair's inputs; bundling them into
    // a struct would only rename the call sites, so the lint is
    // allowed here.
    #[allow(clippy::too_many_arguments)]
    async fn insert_pair_tx(
        &self,
        tx: &mut db::Transaction<'_>,
        user_id: Option<i64>,
        client: &Client,
        name: Option<&str>,
        scopes: &[String],
        with_refresh: bool,
        personal: bool,
        family_id: &str,
        nonce: Option<&str>,
        auth_time: Option<i64>,
        dpop_jkt: Option<&str>,
        authorization_details: Option<&str>,
        resource: Option<&str>,
        act: Option<&str>,
        acr: Option<&str>,
        amr: Option<&str>,
    ) -> laravel::Result<TokenPair> {
        let now = now_unix();
        let lifetime_minutes = if personal {
            self.personal_token_minutes
        } else {
            client
                .access_token_minutes
                .unwrap_or(self.access_token_minutes)
        };
        let refresh_lifetime_minutes = client
            .refresh_token_minutes
            .unwrap_or(self.refresh_token_minutes);
        let (expires_in, expires_at) = expiry_unix(now, lifetime_minutes);
        // The access token itself: a random string by default, or an
        // RS256 JWT when `access_token_format` is `jwt`. A JWT's row
        // id is its `jti` (not a hash — the token is verifiable by
        // signature, and the `jti` is random and unguessable), and the
        // row is still written, so revocation works exactly as for
        // opaque tokens. The refresh token stays an opaque random
        // string either way.
        let (access_token, access_id) = if self.access_token_format == "jwt" {
            let jti = random_token(40).map_err(|error| laravel::Error::msg(error.to_string()))?;
            let claims = AccessTokenClaims {
                iss: self.issuer.clone(),
                // The pairwise `sub` is the user as this client sees
                // them (OIDC Core §8.1); for public subjects it is
                // just the user id.
                sub: user_id.map(|id| self.subject_for(id, client)),
                client_id: client.id.to_string(),
                scope: scopes.join(" "),
                exp: expires_at,
                iat: now,
                jti: jti.clone(),
                // A DPoP-bound JWT access token carries its binding
                // in the token itself (RFC 9449 §6.1), so a resource
                // server can verify it without introspection.
                cnf: dpop_jkt.map(|jkt| Cnf {
                    jkt: jkt.to_owned(),
                }),
                aud: resource.map(split_scopes),
                act: act.and_then(|act| serde_json::from_str(act).ok()),
            };
            let token = self
                .sign_jwt(&claims)
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
            (token, jti)
        } else {
            let token = random_token(64).map_err(|error| laravel::Error::msg(error.to_string()))?;
            let id = hash_token(&token);
            (token, id)
        };
        let scopes_json = serde_json::to_string(scopes).unwrap_or_else(|_| "[]".into());
        let client_id = client.id;
        laravel::db::query!(
            tx,
            "INSERT INTO oauth_access_tokens (id, user_id, client_id, name, scopes, revoked, expires_at, family_id, nonce, auth_time, dpop_jkt, authorization_details, resource, act, acr, amr) VALUES ({access_id}, {user_id}, {client_id}, {name}, {scopes_json}, false, {expires_at}, {family_id}, {nonce}, {auth_time}, {dpop_jkt}, {authorization_details}, {resource}, {act}, {acr}, {amr})"
        )
        .insert()
        .await?;
        let refresh_token = if with_refresh {
            let refresh_token =
                random_token(64).map_err(|error| laravel::Error::msg(error.to_string()))?;
            let (_, refresh_expires_at) = expiry_unix(now, refresh_lifetime_minutes);
            let refresh_id = hash_token(&refresh_token);
            laravel::db::query!(
                tx,
                "INSERT INTO oauth_refresh_tokens (id, access_token_id, revoked, expires_at, family_id, replaced_by, revoked_at) VALUES ({refresh_id}, {access_id}, false, {refresh_expires_at}, {family_id}, NULL, NULL)"
            )
            .insert()
            .await?;
            Some(refresh_token)
        } else {
            None
        };
        Ok(TokenPair {
            access_token,
            // A bound token is a DPoP token, not a bearer token
            // (RFC 9449 §5): the client must present it with a proof.
            token_type: if dpop_jkt.is_some() {
                "DPoP".into()
            } else {
                "Bearer".into()
            },
            expires_in,
            refresh_token,
            scope: if scopes.is_empty() {
                None
            } else {
                Some(scopes.join(" "))
            },
            id_token: None,
            authorization_details: authorization_details
                .and_then(|details| serde_json::from_str(details).ok()),
            resource: resource.map(str::to_owned),
        })
    }

    /// Issue a token pair: an access token, and a refresh token when
    /// `with_refresh` is true. `personal` selects the personal-access
    /// lifetime instead of the regular access-token lifetime. The pair
    /// is issued inside a transaction, so it is all-or-nothing.
    // The ten parameters are the pair's inputs; bundling them into
    // a struct would only rename the call sites, so the lint is
    // allowed here.
    #[allow(clippy::too_many_arguments)]
    async fn issue_token(
        &self,
        user_id: Option<i64>,
        client: &Client,
        name: Option<&str>,
        scopes: &[String],
        with_refresh: bool,
        personal: bool,
        family_id: &str,
        nonce: Option<&str>,
        auth_time: Option<i64>,
        dpop_jkt: Option<&str>,
        authorization_details: Option<&str>,
        resource: Option<&str>,
        act: Option<&str>,
        acr: Option<&str>,
        amr: Option<&str>,
    ) -> laravel::Result<TokenPair> {
        db::transaction(async |tx| {
            self.insert_pair_tx(
                tx,
                user_id,
                client,
                name,
                scopes,
                with_refresh,
                personal,
                family_id,
                nonce,
                auth_time,
                dpop_jkt,
                authorization_details,
                resource,
                act,
                acr,
                amr,
            )
            .await
        })
        .await
    }

    /// Mint an ID token (OIDC Core §2) for a grant that included the
    /// `openid` scope. Returns `None` when the grant did not include
    /// it — no ID token without `openid`. The token expires with the
    /// access token it accompanies (`expires_in` seconds from now).
    /// `auth_time` is the original authentication time; `nonce` is
    /// the value from the authorize request, carried across refreshes.
    /// `code_acr` is the `acr` the authorize step recorded, when it
    /// recorded one; otherwise the auth-context hook's `acr` is used.
    /// The `sub` is the pairwise subject when `subject_type` is
    /// `pairwise` (OIDC Core §8.1).
    // Eight arguments: the ID token needs the user, the client,
    // the scopes, the lifetime, the nonce, the auth time, and the
    // acr — bundling them would only rename the call sites.
    #[allow(clippy::too_many_arguments)]
    async fn mint_id_token(
        &self,
        user_id: i64,
        client: &Client,
        scopes: &[String],
        expires_in: u64,
        nonce: Option<&str>,
        auth_time: Option<i64>,
        code_acr: Option<&str>,
    ) -> Result<Option<String>, PassportError> {
        if !scopes.iter().any(|scope| scope == "openid") {
            return Ok(None);
        }
        let now = now_unix();
        let (hook_acr, amr) = self.auth_context_for(user_id).await;
        let acr = code_acr.map(str::to_owned).or(hook_acr);
        let claims = IdTokenClaims {
            iss: self.issuer.clone(),
            sub: self.subject_for(user_id, client),
            aud: client.id.to_string(),
            exp: now.saturating_add(expires_in as i64),
            iat: now,
            auth_time,
            nonce: nonce.map(str::to_owned),
            acr,
            amr: if amr.is_empty() { None } else { Some(amr) },
        };
        Ok(Some(self.sign_jwt(&claims)?))
    }

    /// The client-credentials grant: a token for the client itself, with
    /// no user and no refresh token. Public clients are barred (R-M5):
    /// a client with no secret cannot mint a token in its own name.
    /// The client-credentials grant (RFC 6749 §4.4): a token pair
    /// for the client itself. Without a DPoP proof this is the
    /// ordinary bearer flow. The caller must have authenticated the
    /// client first: a revoked client is rejected with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().client_credentials()` instead"
    )]
    pub async fn client_credentials(
        &self,
        client: &Client,
        scopes: &[String],
    ) -> Result<TokenPair, PassportError> {
        self.client_credentials_with_dpop(client, scopes, None)
            .await
    }

    /// The client-credentials grant with an optional DPoP proof
    /// (RFC 9449 §5): when `dpop` is given, the issued access token
    /// is bound to the proof's key. The proof must already be
    /// validated (see [`Passport::validate_dpop_proof`]). The caller
    /// must have authenticated the client first: a revoked client is
    /// rejected with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().client_credentials_with_dpop()` instead"
    )]
    pub async fn client_credentials_with_dpop(
        &self,
        client: &Client,
        scopes: &[String],
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        self.client_credentials_with_dpop_and_details(client, scopes, dpop, None, None)
            .await
    }

    /// The client-credentials grant with an optional DPoP proof and
    /// optional rich authorization details / resource indicators
    /// (RFC 9396 / RFC 8707). The caller must have authenticated the
    /// client first: a revoked client is rejected with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().client_credentials_with_dpop_and_details()` instead"
    )]
    pub async fn client_credentials_with_dpop_and_details(
        &self,
        client: &Client,
        scopes: &[String],
        dpop: Option<&DpopProof>,
        authorization_details: Option<&str>,
        resource: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        // `none` clients present no credential at all, so this
        // grant — which has no user, code, or PKCE to bind it —
        // is never theirs, even when a secret from before a
        // method update is still on the row.
        if !client.is_confidential() || client.token_endpoint_auth_method.as_deref() == Some("none")
        {
            return Err(PassportError::UnauthorizedClient(
                "public clients cannot use the client_credentials grant".into(),
            ));
        }
        self.validate_scopes_for_client(client, scopes)?;
        if let Some(details) = authorization_details {
            Self::validate_authorization_details(details)?;
        }
        if let Some(resource) = resource {
            self.validate_resources(&split_scopes(resource))?;
        }
        let family_id = random_token(40)?;
        let pair = self
            .issue_token(
                None,
                client,
                None,
                scopes,
                false,
                false,
                &family_id,
                None,
                None,
                dpop.map(|proof| proof.jkt.as_str()),
                authorization_details,
                resource,
                None,
                None,
                None,
            )
            .await?;
        self.record_audit(
            "token_issued",
            Some(client.id),
            None,
            None,
            serde_json::json!({"grant": "client_credentials"}),
        )
        .await;
        Ok(pair)
    }

    /// A personal access token for a user, from a personal-access
    /// client. Long-lived, and with no refresh token. The client must
    /// belong to the requesting user (A-L13): a client owned by
    /// another user cannot mint tokens for this one.
    /// A personal access token for a user, from a personal-access
    /// client. Long-lived, and with no refresh token. The client must
    /// belong to the requesting user (A-L13): a client owned by
    /// another user cannot mint tokens for this one.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().personal_access()` instead"
    )]
    pub async fn personal_access_token(
        &self,
        user_id: i64,
        client_id: i64,
        name: &str,
        scopes: &[String],
    ) -> Result<TokenPair, PassportError> {
        self.personal_access_token_with_dpop(user_id, client_id, name, scopes, None)
            .await
    }

    /// A personal access token with an optional DPoP proof
    /// (RFC 9449 §5): when `dpop` is given, the issued access token
    /// is bound to the proof's key. The proof must already be
    /// validated (see [`Passport::validate_dpop_proof`]).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().personal_access_with_dpop()` instead"
    )]
    pub async fn personal_access_token_with_dpop(
        &self,
        user_id: i64,
        client_id: i64,
        name: &str,
        scopes: &[String],
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        let client = self.find_client(client_id).await?.ok_or_else(|| {
            PassportError::InvalidRequest(format!("no client with ID {client_id}"))
        })?;
        if !client.personal_access_client {
            return Err(PassportError::UnauthorizedClient(format!(
                "client {client_id} isn't a personal access client"
            )));
        }
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        if let Some(owner) = client.user_id {
            if owner != user_id {
                return Err(PassportError::UnauthorizedClient(format!(
                    "client {client_id} belongs to another user"
                )));
            }
        }
        if name.trim().is_empty() || name.len() > MAX_NAME_LEN {
            return Err(PassportError::InvalidRequest(
                "the token name is required and at most 200 characters".into(),
            ));
        }
        self.validate_scopes_for_client(&client, scopes)?;
        let family_id = random_token(40)?;
        let pair = self
            .issue_token(
                Some(user_id),
                &client,
                Some(name),
                scopes,
                false,
                true,
                &family_id,
                None,
                None,
                dpop.map(|proof| proof.jkt.as_str()),
                None,
                None,
                None,
                None,
                None,
            )
            .await?;
        self.record_audit(
            "token_issued",
            Some(client.id),
            Some(user_id),
            None,
            serde_json::json!({"grant": "personal_access_token"}),
        )
        .await;
        Ok(pair)
    }

    /// Issue a valid access token for `user_id` and `scopes`,
    /// bypassing the authorize step — for the app's own tests. The
    /// returned string goes straight into an `Authorization: Bearer`
    /// header:
    ///
    /// ```no_run
    /// # use laravel::Application;
    /// # use laravel::testing::MakesHttpRequests;
    /// # use rupirate_passport::Passport;
    /// # async fn example(app: &Application) {
    /// let passport = app.resolve::<Passport>().await;
    /// let token = passport.acting_as(1, &["read".to_string()]).await.unwrap();
    /// let response = app
    ///     .get("/api/me")
    ///     .header("authorization", format!("Bearer {token}"))
    ///     .await;
    /// response.assert_ok();
    /// # }
    /// ```
    ///
    /// The token is a real token row (personal-access lifetime, no
    /// refresh token, client id `0` — it belongs to no OAuth client,
    /// so it never shows up in another client's token list), and it
    /// passes `authenticate_with_passport` and
    /// `require_passport_scope` exactly like a token from the full
    /// flow. Test-only: never call this from application code — a
    /// production route that mints tokens without authorization is
    /// an open door.
    #[deprecated(since = "0.4.0", note = "use `passport.tokens().acting_as()` instead")]
    pub async fn acting_as(&self, user_id: i64, scopes: &[String]) -> laravel::Result<String> {
        self.validate_scopes(scopes)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        // A real client row: `oauth_access_tokens.client_id` is a
        // foreign key, so a synthetic id (e.g. 0) fails the insert.
        // The helper client is created once, on first use, and
        // reused after that.
        let helper_client = match db::table("oauth_clients")
            .filter(db::col("name").eq("acting_as"))
            .filter(db::col("personal_access_client").eq(true))
            .first::<ClientRow>()
            .await?
        {
            Some(row) => Client::from(row),
            None => self.create_client("acting_as", None, &[], true).await?.0,
        };
        let family_id = random_token(40).map_err(|error| laravel::Error::msg(error.to_string()))?;
        let pair = self
            .issue_token(
                Some(user_id),
                &helper_client,
                Some("acting_as"),
                scopes,
                false,
                true,
                &family_id,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .await?;
        Ok(pair.access_token)
    }

    /// The device authorization grant (RFC 8628), step 1: a device
    /// asks for a code pair. Returns the `device_code` the device
    /// polls with, the `user_code` the user types on the verification
    /// page, and the verification URI. Both codes are shown once —
    /// only their hashes are stored. The device code expires after
    /// `device_code_minutes`; the device must wait `interval`
    /// (5 seconds) between polls. The caller must have authenticated
    /// the client first: a revoked client is rejected with
    /// `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().request_device_code()` instead"
    )]
    pub async fn request_device_code(
        &self,
        client: &Client,
        scopes: &[String],
    ) -> Result<DeviceCodeResponse, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        self.validate_scopes_for_client(client, scopes)?;
        let device_code = random_token(40)?;
        let user_code = generate_user_code()?;
        let (expires_in, expires_at) = expiry_unix(now_unix(), self.device_code_minutes);
        db::transaction(async |_tx| {
            db::table("oauth_device_codes")
                .insert(db::values! {
                    id: hash_token(&device_code),
                    user_code: hash_token(&normalize_user_code(&user_code)),
                    client_id: client.id,
                    scopes: serde_json::to_string(scopes)
                        .unwrap_or_else(|_| "[]".to_string()),
                    user_id: Option::<i64>::None,
                    status: "pending",
                    expires_at: expires_at,
                    last_polled_at: Option::<i64>::None,
                    interval_seconds: DEVICE_POLL_INTERVAL_SECONDS,
                })
                .await
        })
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        let verification_uri = self.verification_uri();
        Ok(DeviceCodeResponse {
            device_code,
            user_code: format_user_code(&user_code),
            verification_uri_complete: format!(
                "{verification_uri}?user_code={}",
                format_user_code(&user_code)
            ),
            verification_uri,
            expires_in,
            interval: DEVICE_POLL_INTERVAL_SECONDS as u64,
        })
    }

    /// The device authorization grant (RFC 8628), step 2: the user
    /// approves or denies a pending device request, identified by
    /// the `user_code` they typed. The code is normalized first
    /// (uppercased, dashes and spaces ignored), so `wdjb-mjht` and
    /// `WDJBMJHT` match. A decision is final — a code that is
    /// already approved or denied keeps its first decision.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().approve_device_code()` instead"
    )]
    pub async fn approve_device_code(
        &self,
        user_code: &str,
        user_id: i64,
        approve: bool,
    ) -> Result<DeviceApproval, PassportError> {
        let normalized = normalize_user_code(user_code);
        if normalized.len() != USER_CODE_LEN {
            return Ok(DeviceApproval::Unknown);
        }
        let Some(row) = db::table("oauth_device_codes")
            .filter(db::col("user_code").eq(hash_token(&normalized)))
            .first::<DeviceCodeRow>()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        else {
            return Ok(DeviceApproval::Unknown);
        };
        if row.expires_at <= now_unix() {
            return Ok(DeviceApproval::Expired);
        }
        if row.status != "pending" {
            return Ok(if row.status == "approved" {
                DeviceApproval::Approved
            } else {
                DeviceApproval::Denied
            });
        }
        // A deleted or suspended user cannot approve a device: the
        // approval is denied rather than minted.
        if approve && !self.user_valid(user_id).await {
            log::warn!("passport: device approval denied for invalid user {user_id}");
            return Ok(DeviceApproval::Denied);
        }
        let status = if approve { "approved" } else { "denied" };
        db::table("oauth_device_codes")
            .filter(db::col("id").eq(row.id))
            .update(db::values! { status: status, user_id: user_id })
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?;
        self.record_audit(
            if approve {
                "device_approved"
            } else {
                "device_denied"
            },
            Some(row.client_id),
            Some(user_id),
            None,
            serde_json::json!({}),
        )
        .await;
        Ok(if approve {
            DeviceApproval::Approved
        } else {
            DeviceApproval::Denied
        })
    }

    /// The device authorization grant (RFC 8628), step 3: a device
    /// polls for its token pair. Returns `authorization_pending`
    /// while the user has not decided, `slow_down` when the device
    /// polls faster than its interval (the stored interval grows by
    /// 5 seconds each time), `expired_token` when the code expired,
    /// `access_denied` when the user refused, and the token pair
    /// once approved. The approved device code is consumed
    /// atomically — the pair is issued only if this poll is the one
    /// that claims the code, so two concurrent polls cannot mint
    /// two pairs. The caller must have authenticated the client
    /// first: a revoked client is rejected with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().poll_device_code()` instead"
    )]
    pub async fn poll_device_code(
        &self,
        device_code: &str,
        client: &Client,
    ) -> Result<TokenPair, PassportError> {
        self.poll_device_code_with_options(device_code, client, None, None)
            .await
    }

    /// The device authorization grant, with optional rich
    /// authorization details / resource indicators (RFC 9396 /
    /// RFC 8707) for the issued pair. The caller must have
    /// authenticated the client first: a revoked client is rejected
    /// with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().poll_device_code_with_options()` instead"
    )]
    pub async fn poll_device_code_with_options(
        &self,
        device_code: &str,
        client: &Client,
        authorization_details: Option<&str>,
        resource: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        if device_code.len() > MAX_CREDENTIAL_LEN {
            return Err(PassportError::InvalidGrant(
                "the device code is unknown".into(),
            ));
        }
        let Some(row) = db::table("oauth_device_codes")
            .filter(db::col("id").eq(hash_token(device_code)))
            .first::<DeviceCodeRow>()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        else {
            return Err(PassportError::InvalidGrant(
                "the device code is unknown".into(),
            ));
        };
        if row.client_id != client.id {
            return Err(PassportError::InvalidGrant(
                "the device code belongs to another client".into(),
            ));
        }
        let now = now_unix();
        if row.expires_at <= now {
            return Err(PassportError::ExpiredToken(
                "the device code has expired".into(),
            ));
        }
        match row.status.as_str() {
            "denied" => {
                return Err(PassportError::AccessDenied(
                    "the user denied this device".into(),
                ));
            }
            "approved" => {
                // Issue the pair and consume the code in one
                // transaction, claiming the code by deleting it
                // only while it is still approved.
                let scopes: Vec<String> = serde_json::from_str(&row.scopes).unwrap_or_default();
                let user_id = row.user_id;
                // A deleted or suspended user cannot collect the
                // pair: the approval was for a user who is valid no
                // longer. The code stays approved (not consumed), so
                // a later poll succeeds if the user is valid again.
                if let Some(user_id) = user_id {
                    if !self.user_valid(user_id).await {
                        return Err(PassportError::InvalidGrant(
                            "the user is no longer valid (deleted or suspended)".into(),
                        ));
                    }
                }
                let family_id = random_token(40)?;
                let device_id = row.id.clone();
                // Mint the ID token before the transaction commits
                // (see `exchange_code`): a signing failure must not
                // orphan a pair the device never sees.
                let id_token = if let Some(user_id) = user_id {
                    let lifetime_minutes = client
                        .access_token_minutes
                        .unwrap_or(self.access_token_minutes);
                    let (expires_in, _) = expiry_unix(now_unix(), lifetime_minutes);
                    self.mint_id_token(user_id, client, &scopes, expires_in, None, None, None)
                        .await?
                } else {
                    None
                };
                let pair = db::transaction(async |tx| {
                    let deleted = laravel::db::query!(
                        tx,
                        "DELETE FROM oauth_device_codes WHERE id = {device_id} AND status = 'approved'"
                    )
                    .delete()
                    .await?;
                    if deleted == 0 {
                        return Ok(None);
                    }
                    let pair = self
                        .insert_pair_tx(
                            tx,
                            user_id,
                            client,
                            None,
                            &scopes,
                            true,
                            false,
                            &family_id,
                            None,
                            None,
                            None,
                            authorization_details,
                            resource,
                            None,
                            None,
                            None,
                        )
                        .await?;
                    Ok(Some(pair))
                })
                .await
                .map_err(|error| PassportError::Storage(error.to_string()))?;
                return match pair {
                    Some(mut pair) => {
                        pair.id_token = id_token;
                        self.record_audit(
                            "token_issued",
                            Some(client.id),
                            user_id,
                            None,
                            serde_json::json!({"grant": "device_code", "family_id": family_id}),
                        )
                        .await;
                        Ok(pair)
                    }
                    None => Err(PassportError::InvalidGrant(
                        "the device code was already used".into(),
                    )),
                };
            }
            _ => {}
        }
        // Still pending: enforce the poll interval.
        if let Some(last) = row.last_polled_at {
            if now - last < row.interval_seconds {
                let new_interval = row.interval_seconds + DEVICE_POLL_INTERVAL_STEP;
                db::table("oauth_device_codes")
                    .filter(db::col("id").eq(row.id.clone()))
                    .update(db::values! { interval_seconds: new_interval })
                    .await
                    .map_err(|error| PassportError::Storage(error.to_string()))?;
                return Err(PassportError::SlowDown(
                    "polling too fast; increase the interval".into(),
                ));
            }
        }
        db::table("oauth_device_codes")
            .filter(db::col("id").eq(row.id))
            .update(db::values! { last_polled_at: now })
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?;
        Err(PassportError::AuthorizationPending(
            "the user has not approved yet".into(),
        ))
    }

    /// Pushed authorization requests (RFC 9126), step 1: a client
    /// pushes its authorize parameters and gets a `request_uri`
    /// back, instead of sending the parameters through the browser.
    /// The parameters are validated exactly as the authorize page
    /// validates them — redirect URI, `response_type=code`, scopes
    /// (the client's allowed list), and the PKCE rules — so a bad
    /// request fails here, before the user is involved. The URI is
    /// single-use and expires after `par_request_seconds`; only its
    /// hash is stored. The caller must have authenticated the client
    /// first: a revoked client is rejected with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().push_authorization_request()` instead"
    )]
    pub async fn push_authorization_request(
        &self,
        client: &Client,
        response_type: Option<&str>,
        params: ParParams,
    ) -> Result<ParResponse, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        if response_type != Some("code") {
            return Err(PassportError::UnsupportedResponseType(
                "response_type must be code".into(),
            ));
        }
        if params.client_id != client.id {
            return Err(PassportError::InvalidRequest(
                "client_id does not match the authenticated client".into(),
            ));
        }
        if !client.allows_redirect_uri(&params.redirect_uri) {
            return Err(PassportError::InvalidRequest(
                "redirect_uri is not registered for this client".into(),
            ));
        }
        let scopes = params
            .scope
            .as_deref()
            .map(split_scopes)
            .unwrap_or_default();
        self.validate_scopes_for_client(client, &scopes)?;
        if let Some(details) = params.authorization_details.as_deref() {
            Self::validate_authorization_details(details)?;
        }
        if let Some(resource) = params.resource.as_deref() {
            self.validate_resources(&split_scopes(resource))?;
        }
        let pkce_required = self.pkce_required_for(client);
        if let Some(method) = params.code_challenge_method.as_deref() {
            if method != "S256" && method != "plain" {
                return Err(PassportError::InvalidRequest(
                    "code_challenge_method must be S256 or plain".into(),
                ));
            }
            if pkce_required && method == "plain" {
                return Err(PassportError::InvalidRequest(
                    "this client must use the S256 challenge method".into(),
                ));
            }
        }
        if pkce_required
            && params
                .code_challenge
                .as_deref()
                .is_none_or(|challenge| challenge.is_empty())
        {
            return Err(PassportError::InvalidRequest(
                "this client must send a code_challenge".into(),
            ));
        }
        let random = random_token(40)?;
        // The PAR lifetime is configured in seconds, not minutes,
        // so it is computed directly rather than through
        // `expiry_unix` (which takes minutes).
        let expires_in = self.par_request_seconds;
        let expires_at = now_unix().saturating_add(expires_in as i64);
        let params_json = serde_json::to_string(&params)
            .map_err(|error| PassportError::Storage(error.to_string()))?;
        db::transaction(async |_tx| {
            db::table("oauth_par_requests")
                .insert(db::values! {
                    id: hash_token(&random),
                    client_id: client.id,
                    params: params_json,
                    expires_at: expires_at,
                })
                .await
        })
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        self.record_audit(
            "par_created",
            Some(client.id),
            None,
            None,
            serde_json::json!({}),
        )
        .await;
        Ok(ParResponse {
            request_uri: format!("{PAR_REQUEST_URI_PREFIX}{random}"),
            expires_in,
        })
    }

    /// Pushed authorization requests (RFC 9126), step 2: resolve a
    /// `request_uri` to the parameters it was pushed with. Single-use
    /// — the request is deleted when it is resolved, so a second
    /// authorize attempt with the same URI fails. Returns `None` for
    /// an unknown, expired, or already-used URI. The claim is the
    /// conditional delete: two concurrent resolves cannot both
    /// succeed, because only one delete removes the row.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().resolve_par_request()` instead"
    )]
    pub async fn resolve_par_request(
        &self,
        request_uri: &str,
    ) -> Result<Option<ParParams>, PassportError> {
        let Some(random) = request_uri.strip_prefix(PAR_REQUEST_URI_PREFIX) else {
            return Ok(None);
        };
        if random.len() > MAX_CREDENTIAL_LEN {
            return Ok(None);
        }
        let Some(row) = db::table("oauth_par_requests")
            .filter(db::col("id").eq(hash_token(random)))
            .first::<ParRequestRow>()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        else {
            return Ok(None);
        };
        let now = now_unix();
        let id = row.id.clone();
        let claimed = laravel::db::query!(
            "DELETE FROM oauth_par_requests WHERE id = {id} AND expires_at > {now}"
        )
        .delete()
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        if claimed == 0 {
            return Ok(None);
        }
        let params: ParParams = serde_json::from_str(&row.params)
            .map_err(|error| PassportError::Storage(error.to_string()))?;
        Ok(Some(params))
    }

    /// The refresh-token grant: rotate the refresh token (the old one
    /// and its access token are revoked) and issue a fresh pair in the
    /// same family. Reuse of an already-rotated token is theft
    /// detection: inside the grace window it rotates from the
    /// successor (the original pair's plaintext is unrecoverable —
    /// only hashes are stored — so the retry gets a fresh pair from
    /// the successor instead); outside the window it revokes the
    /// whole family.
    /// The refresh-token grant (RFC 6749 §6): rotate the refresh
    /// token and issue a fresh pair in the same family. Without a
    /// DPoP proof this is the ordinary bearer flow. The caller must
    /// have authenticated the client first: a revoked client is
    /// rejected with `InvalidClient`.
    #[deprecated(since = "0.4.0", note = "use `passport.grants().refresh()` instead")]
    pub async fn refresh(
        &self,
        refresh_token: &str,
        client: &Client,
    ) -> Result<TokenPair, PassportError> {
        self.refresh_with_dpop(refresh_token, client, None).await
    }

    /// The refresh-token grant with an optional DPoP proof
    /// (RFC 9449 §5): when the token being refreshed is DPoP-bound,
    /// the proof is REQUIRED and must be for the same key — a
    /// refresh without it, or with another key, is
    /// `invalid_dpop_proof`. When a proof is given for an unbound
    /// token, the fresh pair is bound to the proof's key. The proof
    /// must already be validated (see
    /// [`Passport::validate_dpop_proof`]). The caller must have
    /// authenticated the client first: a revoked client is rejected
    /// with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().refresh_with_dpop()` instead"
    )]
    pub async fn refresh_with_dpop(
        &self,
        refresh_token: &str,
        client: &Client,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        self.refresh_with_dpop_and_details(refresh_token, client, dpop, None, None)
            .await
    }

    /// The refresh-token grant with an optional DPoP proof and
    /// optional rich authorization details / resource indicators
    /// (RFC 9396 / RFC 8707): when given, the details and resource
    /// replace the ones the rotated token carried; when absent, the
    /// rotated token's values carry over. The caller must have
    /// authenticated the client first: a revoked client is rejected
    /// with `InvalidClient`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().refresh_with_dpop_and_details()` instead"
    )]
    pub async fn refresh_with_dpop_and_details(
        &self,
        refresh_token: &str,
        client: &Client,
        dpop: Option<&DpopProof>,
        authorization_details: Option<&str>,
        resource: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        if let Some(details) = authorization_details {
            Self::validate_authorization_details(details)?;
        }
        if let Some(resource) = resource {
            self.validate_resources(&split_scopes(resource))?;
        }
        if refresh_token.len() > MAX_CREDENTIAL_LEN {
            return Err(PassportError::InvalidGrant(
                "the refresh token is unknown".into(),
            ));
        }
        let row = db::table("oauth_refresh_tokens")
            .filter(db::col("id").eq(hash_token(refresh_token)))
            .first::<RefreshTokenRow>()
            .await?;
        let Some(row) = row else {
            return Err(PassportError::InvalidGrant(
                "the refresh token is unknown".into(),
            ));
        };
        if row.revoked {
            return self.handle_refresh_reuse(&row, client, dpop).await;
        }
        self.rotate_refresh(&row, client, dpop, authorization_details, resource)
            .await
    }

    /// A revoked refresh token was presented again. If it was rotated
    /// (`replaced_by` is set), this is either a legitimate retry
    /// inside the grace window or a stolen token being exercised.
    /// If it was explicitly revoked (no successor), the family is
    /// untouched — a logged-out token replayed later is just
    /// `invalid_grant` (Q1).
    async fn handle_refresh_reuse(
        &self,
        row: &RefreshTokenRow,
        client: &Client,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        let Some(successor_id) = row.replaced_by.as_deref() else {
            // Explicitly revoked (logout, revoke endpoint, admin).
            // The family may legitimately still be alive.
            return Err(PassportError::InvalidGrant(
                "the refresh token was already used".into(),
            ));
        };
        if !self.refresh_reuse_revokes_family {
            log::warn!(
                "passport: refresh token reuse detected for client {} (family {}), family revocation is off",
                client.id,
                row.family_id
            );
            return Err(PassportError::InvalidGrant(
                "the refresh token was already used".into(),
            ));
        }
        // Inside the grace window, rotate from the successor instead
        // of revoking: the retrying client gets a working pair.
        if self.refresh_reuse_grace_seconds > 0 {
            if let Some(revoked_at) = row.revoked_at {
                if now_unix() - revoked_at <= self.refresh_reuse_grace_seconds as i64 {
                    if let Some(successor) = db::table("oauth_refresh_tokens")
                        .filter(db::col("id").eq(successor_id))
                        .first::<RefreshTokenRow>()
                        .await?
                    {
                        if !successor.revoked {
                            // Boxed: the two rotation helpers call each
                            // other, and an async fn cannot recurse
                            // without indirection.
                            return Box::pin(
                                self.rotate_refresh(&successor, client, dpop, None, None),
                            )
                            .await;
                        }
                    }
                }
            }
        }
        // Outside the window (or no grace): theft. Revoke the family.
        log::warn!(
            "passport: SECURITY refresh token reuse for client {} family {} — revoking the family",
            client.id,
            row.family_id
        );
        self.record_audit(
            "refresh_reuse_detected",
            Some(client.id),
            None,
            None,
            serde_json::json!({"family_id": row.family_id}),
        )
        .await;
        self.revoke_family(&row.family_id).await?;
        Err(PassportError::InvalidGrant(
            "the refresh token was already used".into(),
        ))
    }

    /// Rotate a live refresh token: claim it atomically, revoke its
    /// access token, and issue a fresh pair in the same family — all
    /// inside one transaction, so a failure cannot strand the user
    /// with no tokens (R-M4) and a concurrent exchange cannot also
    /// succeed (R-H1).
    async fn rotate_refresh(
        &self,
        row: &RefreshTokenRow,
        client: &Client,
        dpop: Option<&DpopProof>,
        details_override: Option<&str>,
        resource_override: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        if row
            .expires_at
            .is_some_and(|expires_at| expires_at <= now_unix())
        {
            return Err(PassportError::InvalidGrant(
                "the refresh token has expired".into(),
            ));
        }
        let access = db::table("oauth_access_tokens")
            .filter(db::col("id").eq(row.access_token_id.clone()))
            .first::<AccessTokenRow>()
            .await?;
        let Some(access) = access else {
            return Err(PassportError::InvalidGrant(
                "the refresh token's access token is gone".into(),
            ));
        };
        if access.client_id != client.id {
            return Err(PassportError::InvalidGrant(
                "the refresh token belongs to another client".into(),
            ));
        }
        // A deleted or suspended user cannot refresh: the validator
        // hook closes the gap the session middleware cannot see
        // (refresh happens with no session at all).
        if let Some(user_id) = access.user_id {
            if !self.user_valid(user_id).await {
                return Err(PassportError::InvalidGrant(
                    "the user is no longer valid (deleted or suspended)".into(),
                ));
            }
        }
        // A DPoP-bound token refreshes only with a proof for the
        // same key (RFC 9449 §5): the refresh token of a public
        // client is bound to the key it was issued with, so a stolen
        // refresh token alone cannot mint a new pair.
        if let Some(bound) = access.dpop_jkt.as_deref() {
            match dpop {
                Some(proof) if proof.jkt == bound => {}
                _ => {
                    return Err(PassportError::InvalidDpopProof(
                        "this token is DPoP-bound; refresh requires a DPoP proof for the same key"
                            .into(),
                    ));
                }
            }
        }
        // Claim the refresh token and rotate it in one transaction, so
        // a failure cannot leave the old token claimed with no new
        // pair issued (R-H1, R-M4, R-M7). The claim is a conditional
        // update whose affected-row count is the decision; it runs
        // *after* validation, so a validation failure does not burn
        // the token — a failed refresh for this client leaves the
        // token usable, and a failed refresh for another client
        // cannot destroy it.
        let scopes: Vec<String> = serde_json::from_str(&access.scopes).unwrap_or_default();
        let family_id = row.family_id.clone();
        let access_id = access.id.clone();
        let old_refresh_id = row.id.clone();
        let user_id = access.user_id;
        let token_name = access.name.clone();
        let token_nonce = access.nonce.clone();
        let token_auth_time = access.auth_time;
        let token_details = details_override
            .map(str::to_owned)
            .or(access.authorization_details.clone());
        let token_resource = resource_override
            .map(str::to_owned)
            .or(access.resource.clone());
        let token_act = access.act.clone();
        let token_acr = access.acr.clone();
        let token_amr = access.amr.clone();
        let now = now_unix();
        // Mint the ID token BEFORE the transaction commits (see
        // `exchange_code`): a signing failure must not burn the old
        // refresh token while the new pair is lost.
        let id_token = if let Some(user_id) = user_id {
            let lifetime_minutes = client
                .access_token_minutes
                .unwrap_or(self.access_token_minutes);
            let (expires_in, _) = expiry_unix(now, lifetime_minutes);
            self.mint_id_token(
                user_id,
                client,
                &scopes,
                expires_in,
                token_nonce.as_deref(),
                token_auth_time,
                token_acr.as_deref(),
            )
            .await?
        } else {
            None
        };
        let pair = db::transaction(async |tx| {
            let claimed = laravel::db::query!(
                tx,
                "UPDATE oauth_refresh_tokens SET revoked = true, revoked_at = {now} WHERE id = {old_refresh_id} AND revoked = false"
            )
            .update()
            .await?;
            if claimed == 0 {
                return Ok(None);
            }
            // Revoke the old access token.
            laravel::db::query!(
                tx,
                "UPDATE oauth_access_tokens SET revoked = true WHERE id = {access_id}"
            )
            .update()
            .await?;
            // Issue the fresh pair in the same family.
            let pair = self
                .insert_pair_tx(
                    tx,
                    user_id,
                    client,
                    token_name.as_deref(),
                    &scopes,
                    true,
                    false,
                    &family_id,
                    token_nonce.as_deref(),
                    token_auth_time,
                    dpop.map(|proof| proof.jkt.as_str()),
                    token_details.as_deref(),
                    token_resource.as_deref(),
                    token_act.as_deref(),
                    token_acr.as_deref(),
                    token_amr.as_deref(),
                )
                .await?;
            // Point the old refresh token at its successor.
            let new_refresh_id = pair
                .refresh_token
                .as_deref()
                .map(hash_token)
                .unwrap_or_default();
            laravel::db::query!(
                tx,
                "UPDATE oauth_refresh_tokens SET replaced_by = {new_refresh_id} WHERE id = {old_refresh_id}"
            )
            .update()
            .await?;
            Ok(Some(pair))
        })
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        let Some(mut pair) = pair else {
            // Another rotation claimed it concurrently; treat the
            // presentation as reuse of a rotated token.
            let fresh = db::table("oauth_refresh_tokens")
                .filter(db::col("id").eq(row.id.clone()))
                .first::<RefreshTokenRow>()
                .await?;
            if let Some(fresh) = fresh {
                // Boxed: the two rotation helpers call each other, and
                // an async fn cannot recurse without indirection.
                return Box::pin(self.handle_refresh_reuse(&fresh, client, dpop)).await;
            }
            return Err(PassportError::InvalidGrant(
                "the refresh token was already used".into(),
            ));
        };
        // The ID token was minted before the transaction (see
        // above): an OIDC rotation mints a fresh ID token with the
        // original nonce and auth time.
        pair.id_token = id_token;
        self.record_audit(
            "token_refreshed",
            Some(client.id),
            user_id,
            None,
            serde_json::json!({"family_id": family_id}),
        )
        .await;
        log::info!(
            "passport: rotated refresh token for client {} (family {family_id})",
            client.id
        );
        Ok(pair)
    }

    /// The access-token row for a token string, whether it is an
    /// opaque token (looked up by its SHA-256) or a JWT (looked up by
    /// its `jti`, after verifying the signature). A JWT with a bad
    /// signature, a wrong issuer, or an expired `exp` resolves to no
    /// row — exactly like an unknown opaque token. A storage error
    /// (a broken key configuration) propagates instead of reading as
    /// "unknown", so a misconfigured server fails loudly.
    async fn find_access_token_row(&self, token: &str) -> laravel::Result<Option<AccessTokenRow>> {
        if token.len() > MAX_JWT_LEN {
            return Ok(None);
        }
        if token.split('.').count() == 3 {
            let claims: AccessTokenClaims = match self.verify_jwt(token) {
                Ok(claims) => claims,
                Err(PassportError::Storage(detail)) => {
                    return Err(laravel::Error::msg(detail));
                }
                Err(_) => return Ok(None),
            };
            return db::table("oauth_access_tokens")
                .filter(db::col("id").eq(claims.jti))
                .first::<AccessTokenRow>()
                .await;
        }
        if token.len() > MAX_CREDENTIAL_LEN {
            return Ok(None);
        }
        db::table("oauth_access_tokens")
            .filter(db::col("id").eq(hash_token(token)))
            .first::<AccessTokenRow>()
            .await
    }

    /// The access token for a bearer token string, when it exists, isn't
    /// revoked, and hasn't expired. `None` otherwise. Over-long values
    /// are rejected before hashing (R-L5). A JWT access token verifies
    /// by signature first, then by its row — so a revoked JWT is
    /// rejected exactly like a revoked opaque token.
    #[deprecated(since = "0.4.0", note = "use `passport.tokens().validate()` instead")]
    pub async fn validate_token(&self, token: &str) -> laravel::Result<Option<AccessToken>> {
        let Some(row) = self.find_access_token_row(token).await? else {
            return Ok(None);
        };
        if row.revoked {
            return Ok(None);
        }
        let token = AccessToken::from(row);
        if token.is_expired() {
            return Ok(None);
        }
        Ok(Some(token))
    }

    /// Revoke an access token, and the refresh tokens issued with it.
    /// Returns whether a token was there.
    #[deprecated(since = "0.4.0", note = "use `passport.tokens().revoke()` instead")]
    pub async fn revoke_token(&self, token: &str) -> laravel::Result<bool> {
        let Some(row) = self.find_access_token_row(token).await? else {
            return Ok(false);
        };
        let id = row.id.clone();
        let now = now_unix();
        let revoked = db::table("oauth_access_tokens")
            .filter(db::col("id").eq(id.clone()))
            .update(db::values! { revoked: true })
            .await?;
        if revoked == 0 {
            return Ok(false);
        }
        db::table("oauth_refresh_tokens")
            .filter(db::col("access_token_id").eq(id))
            .update(db::values! { revoked: true, revoked_at: now })
            .await?;
        log::info!("passport: revoked an access token and its refresh tokens");
        self.record_audit(
            "token_revoked",
            Some(row.client_id),
            row.user_id,
            None,
            serde_json::json!({}),
        )
        .await;
        Ok(true)
    }

    /// Revoke a refresh token — and the access token issued with it
    /// (R-M8). Revoking only the refresh token used to leave the
    /// access token live for up to an hour. Returns whether a token
    /// was there.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().revoke_refresh()` instead"
    )]
    pub async fn revoke_refresh_token(&self, token: &str) -> laravel::Result<bool> {
        if token.len() > MAX_CREDENTIAL_LEN {
            return Ok(false);
        }
        let row = db::table("oauth_refresh_tokens")
            .filter(db::col("id").eq(hash_token(token)))
            .first::<RefreshTokenRow>()
            .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        let now = now_unix();
        let access = db::table("oauth_access_tokens")
            .filter(db::col("id").eq(row.access_token_id.clone()))
            .first::<AccessTokenRow>()
            .await?;
        db::table("oauth_refresh_tokens")
            .filter(db::col("id").eq(row.id.clone()))
            .update(db::values! { revoked: true, revoked_at: now })
            .await?;
        db::table("oauth_access_tokens")
            .filter(db::col("id").eq(row.access_token_id.clone()))
            .update(db::values! { revoked: true })
            .await?;
        let (client_id, user_id) = match access {
            Some(access) => (Some(access.client_id), access.user_id),
            None => (None, None),
        };
        self.record_audit(
            "token_revoked",
            client_id,
            user_id,
            None,
            serde_json::json!({}),
        )
        .await;
        log::info!("passport: revoked a refresh token and its access token");
        Ok(true)
    }

    /// Revoke an access token, but only when it belongs to `client_id`.
    /// Returns whether a token was revoked. A token belonging to
    /// another client (or an unknown token) is left alone — the caller
    /// must not learn whether it existed (RFC 7009). The row is
    /// looked up directly, not through `validate_token`, so an
    /// expired or already-revoked opaque token is still checked; a
    /// JWT whose signature or expiry fails reads as unknown at
    /// lookup, so it cannot be revoked either.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().revoke_for_client()` instead"
    )]
    pub async fn revoke_token_for_client(
        &self,
        token: &str,
        client_id: i64,
    ) -> laravel::Result<bool> {
        let Some(row) = self.find_access_token_row(token).await? else {
            return Ok(false);
        };
        if row.client_id != client_id {
            return Ok(false);
        }
        self.revoke_token(token).await
    }

    /// Revoke a refresh token, but only when it belongs to `client_id`.
    /// Returns whether a token was revoked.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().revoke_refresh_for_client()` instead"
    )]
    pub async fn revoke_refresh_token_for_client(
        &self,
        token: &str,
        client_id: i64,
    ) -> laravel::Result<bool> {
        if token.len() > MAX_CREDENTIAL_LEN {
            return Ok(false);
        }
        let row = db::table("oauth_refresh_tokens")
            .filter(db::col("id").eq(hash_token(token)))
            .first::<RefreshTokenRow>()
            .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        let access = db::table("oauth_access_tokens")
            .filter(db::col("id").eq(row.access_token_id.clone()))
            .first::<AccessTokenRow>()
            .await?;
        let Some(access) = access else {
            return Ok(false);
        };
        if access.client_id != client_id {
            return Ok(false);
        }
        self.revoke_refresh_token(token).await
    }

    /// Introspect a token (RFC 7662): `active` plus its client, user,
    /// scopes, and expiry when it is valid. A DPoP-bound token
    /// reports `token_type: DPoP` and its binding as `cnf.jkt`
    /// (RFC 9449 §6.2), so a resource server can verify the binding
    /// without seeing the token's key.
    #[deprecated(since = "0.4.0", note = "use `passport.tokens().introspect()` instead")]
    pub async fn introspect(&self, token: &str) -> laravel::Result<Introspection> {
        match self.validate_token(token).await? {
            Some(access) => {
                // A deleted or suspended user makes the token report
                // inactive — the token itself is still on record, but
                // it no longer acts for anyone.
                if let Some(user_id) = access.user_id {
                    if !self.user_valid(user_id).await {
                        return Ok(Introspection {
                            active: false,
                            client_id: None,
                            user_id: None,
                            scope: None,
                            exp: None,
                            token_type: None,
                            cnf: None,
                            aud: None,
                            act: None,
                            authorization_details: None,
                        });
                    }
                }
                Ok(Introspection {
                    active: true,
                    client_id: Some(access.client_id),
                    user_id: access.user_id,
                    scope: if access.scopes.is_empty() {
                        None
                    } else {
                        Some(access.scopes.join(" "))
                    },
                    exp: access.expires_at,
                    token_type: Some(if access.dpop_jkt.is_some() {
                        "DPoP".into()
                    } else {
                        "Bearer".into()
                    }),
                    cnf: access.dpop_jkt.map(|jkt| Cnf { jkt }),
                    aud: access.resource.as_deref().map(split_scopes),
                    act: access
                        .act
                        .as_deref()
                        .and_then(|act| serde_json::from_str(act).ok()),
                    authorization_details: access
                        .authorization_details
                        .as_deref()
                        .and_then(|details| serde_json::from_str(details).ok()),
                })
            }
            None => Ok(Introspection {
                active: false,
                client_id: None,
                user_id: None,
                scope: None,
                exp: None,
                token_type: None,
                cnf: None,
                aud: None,
                act: None,
                authorization_details: None,
            }),
        }
    }

    /// Validate a token for a specific resource (RFC 8707 §2): the
    /// token must be valid AND bound to `resource`. A token issued
    /// with no resource is valid for no resource — it was issued
    /// before resources were in play, and presenting it for a named
    /// resource is a mismatch, not a match.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().validate_for_resource()` instead"
    )]
    pub async fn validate_token_for_resource(
        &self,
        token: &str,
        resource: &str,
    ) -> laravel::Result<Option<AccessToken>> {
        let Some(access) = self.validate_token(token).await? else {
            return Ok(None);
        };
        let Some(bound) = access.resource.as_deref() else {
            return Ok(None);
        };
        if !split_scopes(bound).iter().any(|held| held == resource) {
            return Ok(None);
        }
        Ok(Some(access))
    }

    // -- audit trail (step 13) ----------------------------------------

    /// Record an audit event. Best-effort: a failed insert is logged
    /// and never fails the operation it describes — the audit trail
    /// must not break token issuance.
    #[deprecated(since = "0.4.0", note = "use `passport.audit().record()` instead")]
    pub async fn record_audit(
        &self,
        event: &str,
        client_id: Option<i64>,
        user_id: Option<i64>,
        ip: Option<&str>,
        details: serde_json::Value,
    ) {
        let now = now_unix();
        let details = serde_json::to_string(&details).unwrap_or_else(|_| "{}".into());
        let result = db::transaction(async |_tx| {
            db::table("oauth_audit_log")
                .insert(db::values! {
                    occurred_at: now,
                    event: event,
                    client_id: client_id,
                    user_id: user_id,
                    ip: ip,
                    details: details,
                })
                .await
        })
        .await;
        if let Err(error) = result {
            log::warn!("passport: could not record audit event {event}: {error}");
        }
    }

    /// The audit events matching `filter`, newest first, at most
    /// `limit` rows, skipping `offset` rows (page 2 of the admin
    /// API). The SQL limit covers `limit + offset`, so the skipped
    /// rows are still read, just not returned.
    #[deprecated(since = "0.4.0", note = "use `passport.audit().list_paged()` instead")]
    pub async fn list_audit_events_paged(
        &self,
        filter: AuditFilter,
        limit: u64,
        offset: u64,
    ) -> laravel::Result<Vec<AuditEvent>> {
        let mut query = db::table("oauth_audit_log").order_by(db::col("id").desc());
        if let Some(event) = filter.event.as_deref() {
            query = query.filter(db::col("event").eq(event));
        }
        if let Some(client_id) = filter.client_id {
            query = query.filter(db::col("client_id").eq(client_id));
        }
        if let Some(user_id) = filter.user_id {
            query = query.filter(db::col("user_id").eq(user_id));
        }
        // `u64::MAX` means "no limit" (used by `admin_stats` for
        // its 24-hour counts): SQLite rejects that value as a LIMIT,
        // so skip the clause instead of binding it.
        let fetch = limit.saturating_add(offset);
        let rows = if fetch == u64::MAX {
            query.get::<AuditLogRow>().await?
        } else {
            query.limit(fetch).get::<AuditLogRow>().await?
        };
        Ok(rows
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|row| AuditEvent {
                id: row.id,
                occurred_at: row.occurred_at,
                event: row.event,
                client_id: row.client_id,
                user_id: row.user_id,
                ip: row.ip,
                details: row
                    .details
                    .as_deref()
                    .and_then(|details| serde_json::from_str(details).ok()),
            })
            .collect())
    }

    /// The audit events matching `filter`, newest first, at most
    /// `limit` rows.
    #[deprecated(since = "0.4.0", note = "use `passport.audit().list()` instead")]
    pub async fn list_audit_events(
        &self,
        filter: AuditFilter,
        limit: u64,
    ) -> laravel::Result<Vec<AuditEvent>> {
        self.list_audit_events_paged(filter, limit, 0).await
    }

    // -- token exchange (RFC 8693, step 2) -----------------------------

    /// The token exchange grant (RFC 8693 §2.1): swap a live access
    /// token for a new token pair for the same user and client, with
    /// optionally narrower scopes and a new resource binding. Only
    /// `access_token` subject/actor token types are accepted, and
    /// only `access_token` may be requested — anything else is
    /// `unsupported_token_type`. A DPoP-bound subject token requires
    /// a DPoP proof for the same key. The actor chain is recorded in
    /// the JWT `act` claim (when the access token is a JWT) and in
    /// introspection. The caller must have authenticated the client
    /// first: a revoked client is rejected with `InvalidClient`.
    // The nine parameters are the grant's inputs; bundling them
    // would only rename the call sites, so the lint is allowed here.
    #[allow(clippy::too_many_arguments)]
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().exchange_token()` instead"
    )]
    pub async fn exchange_token(
        &self,
        subject_token: &str,
        subject_token_type: &str,
        actor_token: Option<&str>,
        actor_token_type: Option<&str>,
        requested_token_type: Option<&str>,
        scopes: &[String],
        resources: &[String],
        client: &Client,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        const ACCESS_TOKEN_TYPE: &str = "urn:ietf:params:oauth:token-type:access_token";
        if subject_token_type != ACCESS_TOKEN_TYPE {
            return Err(PassportError::UnsupportedTokenType(format!(
                "subject_token_type `{subject_token_type}` is not supported (only access_token)"
            )));
        }
        if let Some(actor_type) = actor_token_type {
            if actor_type != ACCESS_TOKEN_TYPE {
                return Err(PassportError::UnsupportedTokenType(format!(
                    "actor_token_type `{actor_type}` is not supported (only access_token)"
                )));
            }
        }
        if let Some(requested) = requested_token_type {
            if requested != ACCESS_TOKEN_TYPE {
                return Err(PassportError::UnsupportedTokenType(format!(
                    "requested_token_type `{requested}` is not supported (only access_token)"
                )));
            }
        }
        let Some(subject) = self
            .validate_token(subject_token)
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        else {
            return Err(PassportError::InvalidGrant(
                "the subject token is unknown, revoked, or expired".into(),
            ));
        };
        if subject.client_id != client.id {
            return Err(PassportError::InvalidGrant(
                "the subject token belongs to another client".into(),
            ));
        }
        if let Some(user_id) = subject.user_id {
            if !self.user_valid(user_id).await {
                return Err(PassportError::InvalidGrant(
                    "the user is no longer valid (deleted or suspended)".into(),
                ));
            }
        }
        if let Some(bound) = subject.dpop_jkt.as_deref() {
            match dpop {
                Some(proof) if proof.jkt == bound => {}
                _ => {
                    return Err(PassportError::InvalidDpopProof(
                        "the subject token is DPoP-bound; exchange requires a DPoP proof for the same key"
                            .into(),
                    ));
                }
            }
        }
        // The requested scopes must be a subset of the subject's. A
        // wildcard on the subject covers its namespace.
        for scope in scopes {
            if !subject.scopes.iter().any(|held| scope_matches(held, scope)) {
                return Err(PassportError::InvalidScope(format!(
                    "`{scope}` is not a scope of the subject token"
                )));
            }
        }
        self.validate_scopes_for_client(client, scopes)?;
        self.validate_resources(resources)?;
        if let Some(bound) = subject.resource.as_deref() {
            let bound = split_scopes(bound);
            for resource in resources {
                if !bound.iter().any(|held| held == resource) {
                    return Err(PassportError::InvalidTarget(format!(
                        "`{resource}` is not a resource of the subject token"
                    )));
                }
            }
        }
        let granted_scopes: Vec<String> = if scopes.is_empty() {
            subject.scopes.clone()
        } else {
            scopes.to_vec()
        };
        let resource = if resources.is_empty() {
            subject.resource.clone()
        } else {
            Some(resources.join(" "))
        };
        // The actor chain: the previous chain (if any) nested under
        // the new actor, per RFC 8693 §4.2.
        let act = match actor_token {
            Some(actor) => {
                let Some(actor_token) = self
                    .validate_token(actor)
                    .await
                    .map_err(|error| PassportError::Storage(error.to_string()))?
                else {
                    return Err(PassportError::InvalidGrant(
                        "the actor token is unknown, revoked, or expired".into(),
                    ));
                };
                let actor_sub = actor_token
                    .user_id
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| actor_token.client_id.to_string());
                let previous: Option<serde_json::Value> = subject
                    .act
                    .as_deref()
                    .and_then(|act| serde_json::from_str(act).ok());
                let chain = match previous {
                    Some(previous) => serde_json::json!({"sub": actor_sub, "act": [previous]}),
                    None => serde_json::json!({"sub": actor_sub}),
                };
                Some(serde_json::to_string(&chain).unwrap_or_default())
            }
            None => None,
        };
        let user_id = subject.user_id;
        let family_id = random_token(40)?;
        let bound_jkt = dpop.map(|proof| proof.jkt.clone());
        // Mint the ID token BEFORE the pair is issued (see
        // `exchange_code`): a signing failure must not orphan a pair
        // the caller never sees.
        let id_token = if let Some(user_id) = user_id {
            let lifetime_minutes = client
                .access_token_minutes
                .unwrap_or(self.access_token_minutes);
            let (expires_in, _) = expiry_unix(now_unix(), lifetime_minutes);
            self.mint_id_token(
                user_id,
                client,
                &granted_scopes,
                expires_in,
                subject.nonce.as_deref(),
                subject.auth_time,
                subject.acr.as_deref(),
            )
            .await?
        } else {
            None
        };
        let mut pair = self
            .issue_token(
                user_id,
                client,
                None,
                &granted_scopes,
                true,
                false,
                &family_id,
                subject.nonce.as_deref(),
                subject.auth_time,
                bound_jkt.as_deref().or(subject.dpop_jkt.as_deref()),
                subject.authorization_details.as_deref(),
                resource.as_deref(),
                act.as_deref(),
                subject.acr.as_deref(),
                subject.amr.as_deref(),
            )
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?;
        pair.id_token = id_token;
        self.record_audit(
            "token_issued",
            Some(client.id),
            user_id,
            None,
            serde_json::json!({"grant": "token_exchange", "family_id": family_id}),
        )
        .await;
        Ok(pair)
    }

    // -- consent (step 11) ----------------------------------------------

    /// Record that `user_id` consented to `scopes` for `client_id`,
    /// merging with any scopes already remembered.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().grant_consent()` instead"
    )]
    pub async fn grant_consent(
        &self,
        user_id: i64,
        client_id: i64,
        scopes: &[String],
    ) -> laravel::Result<()> {
        let existing = self.remembered_consent(user_id, client_id).await?;
        let mut merged = existing;
        for scope in scopes {
            if !merged.iter().any(|held| held == scope) {
                merged.push(scope.clone());
            }
        }
        let scopes_json = serde_json::to_string(&merged).unwrap_or_else(|_| "[]".into());
        let now = now_unix();
        // Delete + insert in one transaction: no unique index
        // on (user_id, client_id), so a retry could duplicate
        // the consent row.
        db::transaction(async |_tx| {
            db::table("oauth_consents")
                .filter(db::col("user_id").eq(user_id))
                .filter(db::col("client_id").eq(client_id))
                .delete()
                .await?;
            db::table("oauth_consents")
                .insert(db::values! {
                    user_id: user_id,
                    client_id: client_id,
                    scopes: scopes_json,
                    granted_at: now,
                })
                .await?;
            Ok(())
        })
        .await?;
        self.record_audit(
            "consent_granted",
            Some(client_id),
            Some(user_id),
            None,
            serde_json::json!({"scopes": merged}),
        )
        .await;
        Ok(())
    }

    /// The scopes `user_id` already consented to for `client_id`,
    /// or an empty list when there is no remembered consent.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().remembered_consent()` instead"
    )]
    pub async fn remembered_consent(
        &self,
        user_id: i64,
        client_id: i64,
    ) -> laravel::Result<Vec<String>> {
        let Some(row) = db::table("oauth_consents")
            .filter(db::col("user_id").eq(user_id))
            .filter(db::col("client_id").eq(client_id))
            .first::<ConsentRow>()
            .await?
        else {
            return Ok(Vec::new());
        };
        Ok(serde_json::from_str(&row.scopes).unwrap_or_default())
    }

    /// Forget a user's consent for a client, so the next
    /// authorization shows the consent screen again.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().revoke_consent()` instead"
    )]
    pub async fn revoke_consent(&self, user_id: i64, client_id: i64) -> laravel::Result<()> {
        db::table("oauth_consents")
            .filter(db::col("user_id").eq(user_id))
            .filter(db::col("client_id").eq(client_id))
            .delete()
            .await?;
        self.record_audit(
            "consent_revoked",
            Some(client_id),
            Some(user_id),
            None,
            serde_json::json!({}),
        )
        .await;
        Ok(())
    }

    // -- client extended configuration (steps 3, 7, 10) -----------------

    /// Set a client's public keys for JWT client authentication
    /// (RFC 7523): either a JWKS URI or an inline JWKS document.
    /// At least one must be given; an inline JWKS must parse as a
    /// JSON object with a `keys` array. Returns the updated client.
    #[deprecated(since = "0.4.0", note = "use `passport.clients().set_jwks()` instead")]
    pub async fn set_client_jwks(
        &self,
        id: i64,
        jwks_uri: Option<String>,
        jwks: Option<String>,
    ) -> laravel::Result<Client> {
        let Some(mut client) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        if let Some(uri) = jwks_uri.as_deref() {
            if !valid_server_fetch_uri(uri) {
                return Err(laravel::Error::msg(format!(
                    "`{uri}` isn't a valid JWKS URI (https, or http on localhost)"
                )));
            }
        }
        if let Some(jwks) = jwks.as_deref() {
            let parsed: serde_json::Value = serde_json::from_str(jwks)
                .map_err(|_| laravel::Error::msg("jwks is not valid JSON"))?;
            if !parsed.get("keys").is_some_and(serde_json::Value::is_array) {
                return Err(laravel::Error::msg(
                    "jwks must be a JWKS document with a `keys` array",
                ));
            }
        }
        client.jwks_uri = jwks_uri.clone();
        client.jwks = jwks.clone();
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! { jwks_uri: jwks_uri, jwks: jwks })
            .await?;
        Ok(client)
    }

    /// Set a client's logout URIs (OIDC RP-Initiated Logout): the
    /// front-channel URI, the back-channel URI, and the post-logout
    /// redirect URIs. Each URI is validated like a redirect URI.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().set_logout_uris()` instead"
    )]
    pub async fn set_client_logout_uris(
        &self,
        id: i64,
        frontchannel_logout_uri: Option<String>,
        backchannel_logout_uri: Option<String>,
        post_logout_redirect_uris: Vec<String>,
    ) -> laravel::Result<Client> {
        let Some(mut client) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        // The backchannel URI is POSTed to server-side, so it
        // gets the stricter server-fetch rule; the frontchannel
        // and post-logout URIs are browser redirects.
        if let Some(uri) = backchannel_logout_uri.as_deref() {
            if !valid_server_fetch_uri(uri) {
                return Err(laravel::Error::msg(format!(
                    "`{uri}` isn't a valid backchannel logout URI (https, public host)"
                )));
            }
        }
        for uri in frontchannel_logout_uri
            .iter()
            .chain(post_logout_redirect_uris.iter())
        {
            if !valid_redirect_uri(uri) {
                return Err(laravel::Error::msg(format!(
                    "`{uri}` isn't a valid URI (https, or http on localhost, no fragment)"
                )));
            }
        }
        client.frontchannel_logout_uri = frontchannel_logout_uri.clone();
        client.backchannel_logout_uri = backchannel_logout_uri.clone();
        client.post_logout_redirect_uris = post_logout_redirect_uris.clone();
        let post_logout =
            serde_json::to_string(&post_logout_redirect_uris).unwrap_or_else(|_| "[]".into());
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! {
                frontchannel_logout_uri: frontchannel_logout_uri,
                backchannel_logout_uri: backchannel_logout_uri,
                post_logout_redirect_uris: post_logout,
            })
            .await?;
        Ok(client)
    }

    /// Set a client's sector identifier for pairwise subjects (OIDC
    /// Core §8.1). It must be a valid URI.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.clients().set_sector_identifier()` instead"
    )]
    pub async fn set_client_sector_identifier(
        &self,
        id: i64,
        sector_identifier_uri: String,
    ) -> laravel::Result<Client> {
        let Some(mut client) = self.find_client(id).await? else {
            return Err(laravel::Error::msg(format!("no client with ID {id}")));
        };
        if !valid_server_fetch_uri(&sector_identifier_uri) {
            return Err(laravel::Error::msg(format!(
                "`{sector_identifier_uri}` isn't a valid sector identifier URI"
            )));
        }
        client.sector_identifier_uri = Some(sector_identifier_uri.clone());
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! { sector_identifier_uri: sector_identifier_uri })
            .await?;
        Ok(client)
    }

    /// Revoke every token that acts for `user_id` for one client —
    /// the logout case (RP-initiated logout revokes the session's
    /// tokens for that client, not the user's tokens everywhere).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().revoke_tokens_for_client()` instead"
    )]
    pub async fn revoke_tokens_for_user_client(
        &self,
        user_id: i64,
        client_id: i64,
    ) -> laravel::Result<u64> {
        let now = now_unix();
        let mut revoked = 0;
        revoked += db::table("oauth_access_tokens")
            .filter(db::col("user_id").eq(user_id))
            .filter(db::col("client_id").eq(client_id))
            .update(db::values! { revoked: true })
            .await?;
        revoked += laravel::db::query!(
            "UPDATE oauth_refresh_tokens SET revoked = true, revoked_at = {now} WHERE access_token_id IN (SELECT id FROM oauth_access_tokens WHERE user_id = {user_id} AND client_id = {client_id})"
        )
        .update()
        .await?;
        Ok(revoked)
    }

    // -- user-facing token management (session auth) ------------------

    /// The user's own tokens, for the settings page the app builds
    /// on top of the `GET /oauth/tokens` endpoint: personal access
    /// tokens and every token issued to a client for this user.
    /// Only live (unrevoked, unexpired) tokens are listed. The `id`
    /// is the token row id — the SHA-256 of an opaque token, or the
    /// `jti` of a JWT token — which is what `revoke_user_token`
    /// takes. There is no `last_used` field: the server does not
    /// record token use (adding it would mean a write on every API
    /// call), so the app cannot show it.
    #[deprecated(since = "0.4.0", note = "use `passport.users().list_tokens()` instead")]
    pub async fn list_user_tokens(&self, user_id: i64) -> laravel::Result<Vec<UserTokenSummary>> {
        let rows = db::table("oauth_access_tokens")
            .filter(db::col("user_id").eq(user_id))
            .filter(db::col("revoked").eq(false))
            .order_by(db::col("id"))
            .get::<AccessTokenRow>()
            .await?;
        let now = now_unix();
        let mut out = Vec::new();
        for row in rows {
            if row.expires_at.is_some_and(|expires_at| expires_at <= now) {
                continue;
            }
            let client_name = self
                .find_client(row.client_id)
                .await?
                .map(|client| client.name);
            out.push(UserTokenSummary {
                id: row.id.clone(),
                client_id: row.client_id,
                client_name,
                name: row.name,
                scopes: serde_json::from_str(&row.scopes).unwrap_or_default(),
                expires_at: row.expires_at,
            });
        }
        Ok(out)
    }

    /// Revoke one of the user's own tokens, by row id (see
    /// [`Passport::list_user_tokens`]). Session auth only — no
    /// client credentials. Returns whether a token of this user was
    /// revoked; another user's token id reads as "not found".
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().revoke_token()` instead"
    )]
    pub async fn revoke_user_token(&self, user_id: i64, token_id: &str) -> laravel::Result<bool> {
        if token_id.len() > MAX_JWT_LEN {
            return Ok(false);
        }
        let Some(row) = db::table("oauth_access_tokens")
            .filter(db::col("id").eq(token_id))
            .first::<AccessTokenRow>()
            .await?
        else {
            return Ok(false);
        };
        if row.user_id != Some(user_id) {
            return Ok(false);
        }
        let now = now_unix();
        let id = row.id.clone();
        db::table("oauth_access_tokens")
            .filter(db::col("id").eq(id.clone()))
            .update(db::values! { revoked: true })
            .await?;
        db::table("oauth_refresh_tokens")
            .filter(db::col("access_token_id").eq(id))
            .update(db::values! { revoked: true, revoked_at: now })
            .await?;
        self.record_audit(
            "token_revoked",
            Some(row.client_id),
            Some(user_id),
            None,
            serde_json::json!({"by": "user"}),
        )
        .await;
        Ok(true)
    }

    /// The clients the user has authorized, for the settings page
    /// behind `GET /oauth/authorized-apps`: one entry per client
    /// with live tokens for this user, with the scopes granted and
    /// when consent was recorded (when the consent row exists).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().list_authorized_clients()` instead"
    )]
    pub async fn list_authorized_clients(
        &self,
        user_id: i64,
    ) -> laravel::Result<Vec<AuthorizedClientSummary>> {
        let rows = db::table("oauth_access_tokens")
            .filter(db::col("user_id").eq(user_id))
            .filter(db::col("revoked").eq(false))
            .order_by(db::col("id"))
            .get::<AccessTokenRow>()
            .await?;
        let now = now_unix();
        // client_id -> (scopes, name)
        let mut by_client: Vec<(i64, Vec<String>, String)> = Vec::new();
        for row in rows {
            if row.expires_at.is_some_and(|expires_at| expires_at <= now) {
                continue;
            }
            let scopes: Vec<String> = serde_json::from_str(&row.scopes).unwrap_or_default();
            match by_client.iter_mut().find(|(id, _, _)| *id == row.client_id) {
                Some((_, held_scopes, _)) => {
                    for scope in scopes {
                        if !held_scopes.iter().any(|held| held == &scope) {
                            held_scopes.push(scope);
                        }
                    }
                }
                None => {
                    let name = self
                        .find_client(row.client_id)
                        .await?
                        .map(|client| client.name)
                        .unwrap_or_default();
                    by_client.push((row.client_id, scopes, name));
                }
            }
        }
        let mut out = Vec::new();
        for (client_id, scopes, name) in by_client {
            let granted_at = db::table("oauth_consents")
                .filter(db::col("user_id").eq(user_id))
                .filter(db::col("client_id").eq(client_id))
                .first::<ConsentRow>()
                .await?
                .map(|row| row.granted_at);
            out.push(AuthorizedClientSummary {
                client_id,
                name,
                scopes,
                granted_at,
            });
        }
        Ok(out)
    }

    /// Revoke an authorized app for a user: every token for that
    /// client+user, and the remembered consent for the client (so
    /// the next authorize shows the consent screen again). Returns
    /// how many token rows were revoked.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().revoke_authorized_app()` instead"
    )]
    pub async fn revoke_authorized_app(
        &self,
        user_id: i64,
        client_id: i64,
    ) -> laravel::Result<u64> {
        let revoked = self
            .revoke_tokens_for_user_client(user_id, client_id)
            .await?;
        self.revoke_consent(user_id, client_id).await?;
        self.record_audit(
            "authorized_app_revoked",
            Some(client_id),
            Some(user_id),
            None,
            serde_json::json!({}),
        )
        .await;
        Ok(revoked)
    }

    /// The signed back-channel logout token (OIDC Back-Channel
    /// Logout §2.6) for a client: `iss`, `sub`, `aud` (the client),
    /// `iat`, `jti`, `sid` when given, and the backchannel-logout
    /// event. The caller POSTs it as `logout_token` to the client's
    /// `backchannel_logout_uri`.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.users().backchannel_logout_token()` instead"
    )]
    pub fn backchannel_logout_token(
        &self,
        client_id: i64,
        user_id: i64,
        sid: Option<&str>,
    ) -> Result<String, PassportError> {
        let now = now_unix();
        let jti = random_token(40)?;
        let claims = serde_json::json!({
            "iss": self.issuer,
            "sub": self.subject_for(user_id, &Client {
                id: client_id,
                user_id: None,
                name: String::new(),
                redirect_uris: Vec::new(),
                personal_access_client: false,
                revoked: false,
                has_secret: false,
                pkce_required: None,
                access_token_minutes: None,
                refresh_token_minutes: None,
                allowed_scopes: None,
                jwks_uri: None,
                jwks: None,
                token_endpoint_auth_method: None,
                grant_types: None,
                response_types: None,
                sector_identifier_uri: None,
                frontchannel_logout_uri: None,
                backchannel_logout_uri: None,
                post_logout_redirect_uris: Vec::new(),
                skip_consent: false,
                resource_server: false,
                secret_encrypted: false,
            }),
            "aud": client_id.to_string(),
            "iat": now,
            "exp": now + 300,
            "jti": jti,
            "sid": sid,
            "events": {"http://schemas.openid.net/event/backchannel-logout": {}},
        });
        self.sign_jwt(&claims)
    }

    // -- DPoP nonces (step 4c) ------------------------------------------

    /// Issue a `DPoP-Nonce` value: a random token the server
    /// remembers for 300 seconds. The client must include it as the
    /// `nonce` claim in its next DPoP proof.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.tokens().issue_dpop_nonce()` instead"
    )]
    pub async fn issue_dpop_nonce(&self) -> Result<String, PassportError> {
        let nonce = random_token(32)?;
        let id = hash_token(&nonce);
        let expires_at = now_unix() + 300;
        db::transaction(async |_tx| {
            db::table("oauth_dpop_nonces")
                .insert(db::values! { id: id, expires_at: expires_at })
                .await
        })
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        Ok(nonce)
    }

    /// Claim a DPoP nonce the client presented: it must be one this
    /// server issued and not yet used. Single-use — the row is
    /// deleted on claim.
    pub(crate) async fn claim_dpop_nonce(&self, nonce: &str) -> Result<(), PassportError> {
        if nonce.len() > MAX_CREDENTIAL_LEN {
            return Err(PassportError::InvalidDpopProof(
                "the DPoP nonce is unknown".into(),
            ));
        }
        let id = hash_token(nonce);
        let now = now_unix();
        let claimed = laravel::db::query!(
            "DELETE FROM oauth_dpop_nonces WHERE id = {id} AND expires_at > {now}"
        )
        .delete()
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        if claimed == 0 {
            return Err(PassportError::InvalidDpopProof(
                "the DPoP nonce is unknown or already used".into(),
            ));
        }
        Ok(())
    }

    // -- dynamic registration (RFC 7591/7592, step 8) -------------------

    /// Register a client dynamically (RFC 7591). Returns the client
    /// id, the secret (confidential clients only, shown once), and
    /// the registration access token (RFC 7592, shown once) that
    /// manages the client. The registration token is stored hashed.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.registration().register()` instead"
    )]
    pub async fn register_client(
        &self,
        params: ClientRegistration,
    ) -> laravel::Result<DynamicRegistration> {
        let name = params
            .client_name
            .clone()
            .unwrap_or_else(|| "Registered client".to_string());
        if params.redirect_uris.is_empty() {
            return Err(laravel::Error::msg("at least one redirect URI is required"));
        }
        let method = params
            .token_endpoint_auth_method
            .as_deref()
            .unwrap_or("client_secret_basic");
        let public = method == "none";
        Self::validate_client_input(&name, &params.redirect_uris, public)
            .map_err(|error| laravel::Error::msg(error.to_string()))?;
        let supported = self.grant_types_supported();
        if let Some(grants) = params.grant_types.as_deref() {
            for grant in grants {
                if !supported.iter().any(|held| held == grant) {
                    return Err(laravel::Error::msg(format!(
                        "grant type `{grant}` is not supported by this server"
                    )));
                }
            }
        }
        if let Some(response_types) = params.response_types.as_deref() {
            for response_type in response_types {
                if response_type != "code" {
                    return Err(laravel::Error::msg(format!(
                        "response type `{response_type}` is not supported (only code)"
                    )));
                }
            }
        }
        if !self
            .token_endpoint_auth_methods_supported()
            .iter()
            .any(|held| held == method)
            && method != "none"
        {
            return Err(laravel::Error::msg(format!(
                "token endpoint auth method `{method}` is not supported"
            )));
        }
        if let Some(scope) = params.scope.as_deref() {
            self.validate_scopes(&split_scopes(scope))
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
        }
        if let Some(jwks) = params.jwks.as_deref() {
            let parsed: serde_json::Value = serde_json::from_str(jwks)
                .map_err(|_| laravel::Error::msg("jwks is not valid JSON"))?;
            if !parsed.get("keys").is_some_and(serde_json::Value::is_array) {
                return Err(laravel::Error::msg(
                    "jwks must be a JWKS document with a `keys` array",
                ));
            }
        }
        // The URIs the server fetches or POSTs to (JWKS, sector,
        // logout) are validated like redirect URIs: registration is
        // open by default, so an unvalidated `jwks_uri` or
        // `backchannel_logout_uri` would store an SSRF target. The
        // post-logout URIs are client redirect URIs, like
        // `redirect_uris` above.
        for uri in [
            params.jwks_uri.as_deref(),
            params.sector_identifier_uri.as_deref(),
            params.backchannel_logout_uri.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if !valid_server_fetch_uri(uri) {
                return Err(laravel::Error::msg(format!(
                    "`{uri}` isn't a valid URI (https, or http on localhost, no fragment)"
                )));
            }
        }
        if let Some(uri) = params.frontchannel_logout_uri.as_deref() {
            if !valid_redirect_uri(uri) {
                return Err(laravel::Error::msg(format!(
                    "`{uri}` isn't a valid frontchannel logout URI"
                )));
            }
        }
        if let Some(uris) = params.post_logout_redirect_uris.as_deref() {
            for uri in uris {
                if !valid_client_redirect_uri(uri, public) {
                    return Err(laravel::Error::msg(format!(
                        "`{uri}` isn't a valid post-logout redirect URI"
                    )));
                }
            }
        }
        let (client, secret) = if public {
            let client = self
                .create_public_client(&name, None, &params.redirect_uris)
                .await?;
            (client, None)
        } else {
            let (client, secret) = self
                .create_client(&name, None, &params.redirect_uris, false)
                .await?;
            (client, Some(secret))
        };
        // Record the registration-time configuration on the client.
        let grant_types = params
            .grant_types
            .as_deref()
            .map(|grants| serde_json::to_string(grants).unwrap_or_else(|_| "[]".into()));
        let response_types = params
            .response_types
            .as_deref()
            .map(|types| serde_json::to_string(types).unwrap_or_else(|_| "[]".into()));
        let post_logout = params
            .post_logout_redirect_uris
            .as_deref()
            .map(|uris| serde_json::to_string(uris).unwrap_or_else(|_| "[]".into()));
        db::table("oauth_clients")
            .filter(db::col("id").eq(client.id))
            .update(db::values! {
                token_endpoint_auth_method: method,
                grant_types: grant_types,
                response_types: response_types,
                jwks_uri: params.jwks_uri,
                jwks: params.jwks,
                sector_identifier_uri: params.sector_identifier_uri,
                frontchannel_logout_uri: params.frontchannel_logout_uri,
                backchannel_logout_uri: params.backchannel_logout_uri,
                post_logout_redirect_uris: post_logout,
                // The registered scope restriction is persisted,
                // not just validated: dropping it would let the
                // client use every server scope it asked to be
                // narrowed from.
                allowed_scopes: params
                    .scope
                    .as_deref()
                    .map(|scope| split_scopes(scope).join(",")),
            })
            .await?;
        // The registration access token (RFC 7592): random, hashed.
        let registration_token =
            random_token(40).map_err(|error| laravel::Error::msg(error.to_string()))?;
        let now = now_unix();
        db::transaction(async |_tx| {
            db::table("oauth_registration_tokens")
                .insert(db::values! {
                    id: hash_token(&registration_token),
                    client_id: client.id,
                    created_at: now,
                })
                .await
        })
        .await?;
        self.record_audit(
            "client_created",
            Some(client.id),
            None,
            None,
            serde_json::json!({"via": "dynamic_registration"}),
        )
        .await;
        Ok(DynamicRegistration {
            client_id: client.id,
            client_secret: secret,
            client_id_issued_at: now,
            client_secret_expires_at: 0,
            registration_access_token: registration_token,
            registration_client_uri: format!(
                "{}{}/register/{}",
                self.issuer.trim_end_matches('/'),
                self.prefix,
                client.id
            ),
        })
    }

    /// The client a registration access token (RFC 7592) belongs to,
    /// or `None` when the token is unknown.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.registration().client_for_token()` instead"
    )]
    pub async fn client_for_registration_token(
        &self,
        token: &str,
    ) -> laravel::Result<Option<Client>> {
        if token.len() > MAX_CREDENTIAL_LEN {
            return Ok(None);
        }
        let Some(row) = db::table("oauth_registration_tokens")
            .filter(db::col("id").eq(hash_token(token)))
            .first::<RegistrationTokenRow>()
            .await?
        else {
            return Ok(None);
        };
        self.find_client(row.client_id).await
    }

    /// Update a dynamically registered client (RFC 7592): its name,
    /// redirect URIs, and auth method. The caller must already have
    /// checked the registration token.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.registration().update()` instead"
    )]
    pub async fn update_registered_client(
        &self,
        id: i64,
        name: Option<String>,
        redirect_uris: Option<Vec<String>>,
        token_endpoint_auth_method: Option<String>,
    ) -> laravel::Result<Client> {
        self.update_registered_client_with_options(
            id,
            name,
            redirect_uris,
            token_endpoint_auth_method,
            None,
            None,
            None,
        )
        .await
    }

    /// Update a dynamically registered client (RFC 7592), with the
    /// registration-time fields [`Passport::register_client`]
    /// accepts: grant types, response types, and scope (the client's
    /// allowed scopes). Every value is validated before anything is
    /// persisted, so a bad field cannot half-apply an update — the
    /// auth method used to be validated after the name and redirect
    /// URIs were already stored.
    // The seven parameters are the update's inputs; bundling them
    // would only rename the call sites, so the lint is allowed here.
    #[allow(clippy::too_many_arguments)]
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.registration().update_with_options()` instead"
    )]
    pub async fn update_registered_client_with_options(
        &self,
        id: i64,
        name: Option<String>,
        redirect_uris: Option<Vec<String>>,
        token_endpoint_auth_method: Option<String>,
        grant_types: Option<Vec<String>>,
        response_types: Option<Vec<String>>,
        scope: Option<Vec<String>>,
    ) -> laravel::Result<Client> {
        if let Some(method) = token_endpoint_auth_method.as_deref() {
            if !self
                .token_endpoint_auth_methods_supported()
                .iter()
                .any(|held| held == method)
                && method != "none"
            {
                return Err(laravel::Error::msg(format!(
                    "token endpoint auth method `{method}` is not supported"
                )));
            }
        }
        if let Some(grants) = grant_types.as_deref() {
            let supported = self.grant_types_supported();
            for grant in grants {
                if !supported.iter().any(|held| held == grant) {
                    return Err(laravel::Error::msg(format!(
                        "grant type `{grant}` is not supported by this server"
                    )));
                }
            }
        }
        if let Some(response_types) = response_types.as_deref() {
            for response_type in response_types {
                if response_type != "code" {
                    return Err(laravel::Error::msg(format!(
                        "response type `{response_type}` is not supported (only code)"
                    )));
                }
            }
        }
        if let Some(scopes) = scope.as_deref() {
            self.validate_scopes(scopes)
                .map_err(|error| laravel::Error::msg(error.to_string()))?;
        }
        let mut client = self.update_client(id, name, redirect_uris).await?;
        if let Some(method) = token_endpoint_auth_method.as_deref() {
            client.token_endpoint_auth_method = Some(method.to_owned());
        }
        if let Some(grants) = grant_types.as_deref() {
            client.grant_types = Some(grants.to_vec());
        }
        if let Some(response_types) = response_types.as_deref() {
            client.response_types = Some(response_types.to_vec());
        }
        if let Some(scopes) = scope.as_deref() {
            client.allowed_scopes = Some(scopes.to_vec());
        }
        let grant_types = client
            .grant_types
            .as_deref()
            .map(|grants| serde_json::to_string(grants).unwrap_or_else(|_| "[]".into()));
        let response_types = client
            .response_types
            .as_deref()
            .map(|types| serde_json::to_string(types).unwrap_or_else(|_| "[]".into()));
        let allowed_scopes = client
            .allowed_scopes
            .as_deref()
            .map(|scopes| scopes.join(","));
        db::table("oauth_clients")
            .filter(db::col("id").eq(id))
            .update(db::values! {
                token_endpoint_auth_method: client.token_endpoint_auth_method.clone(),
                grant_types: grant_types,
                response_types: response_types,
                allowed_scopes: allowed_scopes,
            })
            .await?;
        Ok(client)
    }

    /// Delete a dynamically registered client (RFC 7592): revoke it
    /// and its tokens, and delete its registration tokens.
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.registration().delete()` instead"
    )]
    pub async fn delete_registered_client(&self, id: i64) -> laravel::Result<()> {
        self.revoke_client(id).await?;
        db::table("oauth_registration_tokens")
            .filter(db::col("client_id").eq(id))
            .delete()
            .await?;
        Ok(())
    }

    // -- CIBA (step 17) --------------------------------------------------

    /// Start a backchannel authentication request (CIBA Core §7.1):
    /// store the request and return its `auth_req_id`, how long it
    /// lives (600 seconds), and the poll interval (5 seconds). The
    /// user is authenticated out-of-band by the app's CIBA
    /// authenticator hook — this method only records the request.
    /// The caller must have authenticated the client first: a revoked
    /// client is rejected with `InvalidClient`.
    // The eight parameters are the request's inputs; bundling them
    // would only rename the call sites, so the lint is allowed here.
    #[allow(clippy::too_many_arguments)]
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.grants().create_ciba_request()` instead"
    )]
    pub async fn create_ciba_request(
        &self,
        client: &Client,
        scopes: &[String],
        login_hint: Option<String>,
        binding_message: Option<String>,
        user_code: Option<String>,
        client_notification_token: Option<String>,
        client_notification_endpoint: Option<String>,
        requested_expiry: Option<u64>,
    ) -> Result<(String, u64, u64), PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        self.validate_scopes_for_client(client, scopes)?;
        // The notification endpoint is POSTed to server-side, so it
        // is validated like the other server-fetched URIs (https, or
        // http on loopback — `valid_redirect_uri` also bounds it to
        // 2048 chars). The other stored strings are bounded too, so
        // unbounded input cannot be stored.
        if let Some(endpoint) = client_notification_endpoint.as_deref() {
            if !valid_server_fetch_uri(endpoint) {
                return Err(PassportError::InvalidRequest(
                    "client_notification_endpoint isn't a valid URI (https, or http on localhost, no fragment)".into(),
                ));
            }
        }
        for (name, value) in [
            ("login_hint", login_hint.as_deref()),
            ("binding_message", binding_message.as_deref()),
            ("user_code", user_code.as_deref()),
            (
                "client_notification_token",
                client_notification_token.as_deref(),
            ),
        ] {
            if let Some(value) = value {
                if value.len() > MAX_CIBA_FIELD_LEN {
                    return Err(PassportError::InvalidRequest(format!(
                        "{name} is longer than {MAX_CIBA_FIELD_LEN} characters"
                    )));
                }
            }
        }
        let auth_req_id = random_token(40)?;
        let expires_in = requested_expiry.unwrap_or(600).clamp(1, 600);
        let now = now_unix();
        let expires_at = now.saturating_add(expires_in as i64);
        db::transaction(async |_tx| {
            db::table("oauth_ciba_requests")
                .insert(db::values! {
                    id: hash_token(&auth_req_id),
                    client_id: client.id,
                    user_id: Option::<i64>::None,
                    scopes: serde_json::to_string(scopes).unwrap_or_else(|_| "[]".into()),
                    login_hint: login_hint,
                    binding_message: binding_message,
                    user_code: user_code,
                    client_notification_token: client_notification_token,
                    client_notification_endpoint: client_notification_endpoint,
                    status: "pending",
                    expires_at: expires_at,
                    created_at: now,
                })
                .await
        })
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        Ok((auth_req_id, expires_in, 5))
    }

    /// Poll a CIBA request (the `urn:openid:params:grant-type:ciba`
    /// grant): while the app's authenticator has not decided, the
    /// answer is `authorization_pending`; once it approves, the poll
    /// issues the token pair (with an ID token when `openid` was
    /// requested); once it denies, the answer is `access_denied`.
    /// The request is consumed when it issues tokens. The caller
    /// must have authenticated the client first: a revoked client is
    /// rejected with `InvalidClient`.
    #[deprecated(since = "0.4.0", note = "use `passport.grants().poll_ciba()` instead")]
    pub async fn poll_ciba(
        &self,
        auth_req_id: &str,
        client: &Client,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        if client.revoked {
            return Err(PassportError::InvalidClient);
        }
        if auth_req_id.len() > MAX_CREDENTIAL_LEN {
            return Err(PassportError::InvalidGrant(
                "the auth_req_id is unknown".into(),
            ));
        }
        let Some(row) = db::table("oauth_ciba_requests")
            .filter(db::col("id").eq(hash_token(auth_req_id)))
            .first::<CibaRequestRow>()
            .await
            .map_err(|error| PassportError::Storage(error.to_string()))?
        else {
            return Err(PassportError::InvalidGrant(
                "the auth_req_id is unknown".into(),
            ));
        };
        if row.client_id != client.id {
            return Err(PassportError::InvalidGrant(
                "the auth_req_id belongs to another client".into(),
            ));
        }
        let now = now_unix();
        if row.expires_at <= now {
            return Err(PassportError::ExpiredToken(
                "the auth_req_id has expired".into(),
            ));
        }
        match row.status.as_str() {
            "denied" => {
                return Err(PassportError::AccessDenied(
                    "the user denied the authentication request".into(),
                ));
            }
            "approved" => {
                return self.issue_ciba_pair(&row, client, dpop).await;
            }
            _ => {}
        }
        // Still pending: ask the app's authenticator.
        let scopes: Vec<String> = serde_json::from_str(&row.scopes).unwrap_or_default();
        let decision = self
            .ciba_authenticate(CibaAuthRequest {
                client_id: client.id,
                scope: scopes.clone(),
                login_hint: row.login_hint.clone(),
                binding_message: row.binding_message.clone(),
                user_code: row.user_code.clone(),
            })
            .await;
        match decision {
            CibaDecision::Pending => Err(PassportError::AuthorizationPending(
                "the user has not authenticated yet".into(),
            )),
            CibaDecision::Deny => {
                db::table("oauth_ciba_requests")
                    .filter(db::col("id").eq(row.id.clone()))
                    .update(db::values! { status: "denied" })
                    .await
                    .map_err(|error| PassportError::Storage(error.to_string()))?;
                self.notify_ciba(&row, client, None).await;
                Err(PassportError::AccessDenied(
                    "the user denied the authentication request".into(),
                ))
            }
            CibaDecision::Approve(user_id) => {
                db::table("oauth_ciba_requests")
                    .filter(db::col("id").eq(row.id.clone()))
                    .update(db::values! { status: "approved", user_id: user_id })
                    .await
                    .map_err(|error| PassportError::Storage(error.to_string()))?;
                let row = CibaRequestRow {
                    user_id: Some(user_id),
                    status: "approved".to_string(),
                    ..row
                };
                self.notify_ciba(&row, client, Some(user_id)).await;
                self.issue_ciba_pair(&row, client, dpop).await
            }
        }
    }

    /// Issue the token pair for an approved CIBA request, and consume
    /// the request so it cannot issue twice.
    async fn issue_ciba_pair(
        &self,
        row: &CibaRequestRow,
        client: &Client,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        let Some(user_id) = row.user_id else {
            return Err(PassportError::InvalidGrant(
                "the CIBA request has no user".into(),
            ));
        };
        if !self.user_valid(user_id).await {
            return Err(PassportError::InvalidGrant(
                "the user is no longer valid (deleted or suspended)".into(),
            ));
        }
        let scopes: Vec<String> = serde_json::from_str(&row.scopes).unwrap_or_default();
        let family_id = random_token(40)?;
        let id = row.id.clone();
        // The auth time is fixed once, so the minted ID token and
        // the stored access token agree on it.
        let auth_time = now_unix();
        // Mint the ID token BEFORE the transaction commits (see
        // `exchange_code`): a signing failure must not consume the
        // request while the caller never sees the pair.
        let lifetime_minutes = client
            .access_token_minutes
            .unwrap_or(self.access_token_minutes);
        let (expires_in, _) = expiry_unix(now_unix(), lifetime_minutes);
        let id_token = self
            .mint_id_token(
                user_id,
                client,
                &scopes,
                expires_in,
                None,
                Some(auth_time),
                None,
            )
            .await?;
        let pair = db::transaction(async |tx| {
            let claimed = laravel::db::query!(
                tx,
                "DELETE FROM oauth_ciba_requests WHERE id = {id} AND status = 'approved'"
            )
            .delete()
            .await?;
            if claimed == 0 {
                return Ok(None);
            }
            let pair = self
                .insert_pair_tx(
                    tx,
                    Some(user_id),
                    client,
                    None,
                    &scopes,
                    true,
                    false,
                    &family_id,
                    None,
                    Some(auth_time),
                    dpop.map(|proof| proof.jkt.as_str()),
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .await?;
            Ok(Some(pair))
        })
        .await
        .map_err(|error| PassportError::Storage(error.to_string()))?;
        let Some(mut pair) = pair else {
            return Err(PassportError::InvalidGrant(
                "the auth_req_id was already used".into(),
            ));
        };
        // The ID token was minted before the transaction (see
        // above).
        pair.id_token = id_token;
        self.record_audit(
            "token_issued",
            Some(client.id),
            Some(user_id),
            None,
            serde_json::json!({"grant": "ciba", "family_id": family_id}),
        )
        .await;
        Ok(pair)
    }

    /// Notify the client that a CIBA request was decided (CIBA Core
    /// §7.3, ping mode): POST a signed notification JWT to the
    /// client's notification endpoint. Best-effort, with a short
    /// timeout — a failed delivery is logged, never fatal. With no
    /// notification endpoint there is nothing to send.
    async fn notify_ciba(&self, row: &CibaRequestRow, client: &Client, user_id: Option<i64>) {
        let Some(endpoint) = row.client_notification_endpoint.as_deref() else {
            return;
        };
        let now = now_unix();
        let claims = serde_json::json!({
            "iss": self.issuer,
            "aud": client.id.to_string(),
            "sub": user_id.map(|id| id.to_string()),
            "auth_req_id": row.id.clone(),
            // The client presents this token when it asks for the
            // backchannel authentication; the notification echoes
            // it so the client can tell this notification came from
            // the server it registered the request with (CIBA Core
            // §7.3).
            "client_notification_token": row.client_notification_token,
            "iat": now,
            "exp": now + 300,
            "jti": random_token(32).unwrap_or_default(),
        });
        let Ok(token) = self.sign_jwt(&claims) else {
            log::warn!(
                "passport: could not sign the CIBA notification for client {}",
                client.id
            );
            return;
        };
        let body = serde_json::json!({
            "auth_req_id": row.id.clone(),
            "notification_token": token,
        });
        let result = server_fetch_client()
            .post(endpoint)
            .json(body)
            .timeout(std::time::Duration::from_secs(5))
            .await;
        if let Err(error) = result {
            log::warn!(
                "passport: CIBA notification to {} failed: {error}",
                endpoint
            );
        }
    }

    // -- admin API (step 14) ----------------------------------------------

    /// Admin statistics: token counts for the last 24 hours, active
    /// tokens, revocations, the top 10 clients by tokens issued, and
    /// device-code approvals. Counts come from the audit trail (for
    /// events) and the token tables (for live state).
    #[deprecated(since = "0.4.0", note = "use `passport.admin().stats()` instead")]
    pub async fn admin_stats(&self) -> laravel::Result<serde_json::Value> {
        let now = now_unix();
        let day_ago = now - 86_400;
        let issued_24h = self
            .list_audit_events(
                AuditFilter {
                    event: Some("token_issued".to_string()),
                    client_id: None,
                    user_id: None,
                },
                u64::MAX,
            )
            .await?
            .into_iter()
            .filter(|event| event.occurred_at >= day_ago)
            .count();
        let revoked_24h = self
            .list_audit_events(
                AuditFilter {
                    event: Some("token_revoked".to_string()),
                    client_id: None,
                    user_id: None,
                },
                u64::MAX,
            )
            .await?
            .into_iter()
            .filter(|event| event.occurred_at >= day_ago)
            .count();
        let device_approvals = self
            .list_audit_events(
                AuditFilter {
                    event: Some("device_approved".to_string()),
                    client_id: None,
                    user_id: None,
                },
                u64::MAX,
            )
            .await?
            .into_iter()
            .filter(|event| event.occurred_at >= day_ago)
            .count();
        let access_rows = db::table("oauth_access_tokens")
            .get::<AccessTokenRow>()
            .await?;
        let active_access = access_rows
            .iter()
            .filter(|row| !row.revoked && row.expires_at.is_none_or(|expires_at| expires_at > now))
            .count();
        let mut by_client: Vec<(i64, u64)> = Vec::new();
        for row in &access_rows {
            match by_client.iter_mut().find(|(id, _)| *id == row.client_id) {
                Some((_, count)) => *count += 1,
                None => by_client.push((row.client_id, 1)),
            }
        }
        by_client.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        by_client.truncate(10);
        let refresh_rows = db::table("oauth_refresh_tokens")
            .get::<RefreshTokenRow>()
            .await?;
        let active_refresh = refresh_rows
            .iter()
            .filter(|row| !row.revoked && row.expires_at.is_none_or(|expires_at| expires_at > now))
            .count();
        Ok(serde_json::json!({
            "tokens_issued_24h": issued_24h,
            "active_access_tokens": active_access,
            "active_refresh_tokens": active_refresh,
            "revocations_24h": revoked_24h,
            "device_approvals_24h": device_approvals,
            "top_clients": by_client
                .iter()
                .map(|(client_id, count)| serde_json::json!({"client_id": client_id, "tokens_issued": count}))
                .collect::<Vec<_>>(),
        }))
    }

    /// The access tokens for the admin API, optionally filtered by
    /// client or user, newest first, paginated in Rust (the tables
    /// are small in the deployments this API targets). Each token is
    /// JSON with its id, user, client, scopes, expiry, revocation
    /// state, and DPoP binding.
    #[deprecated(since = "0.4.0", note = "use `passport.admin().tokens()` instead")]
    pub async fn admin_tokens(
        &self,
        client_id: Option<i64>,
        user_id: Option<i64>,
        limit: u64,
        offset: u64,
    ) -> laravel::Result<Vec<serde_json::Value>> {
        let rows = db::table("oauth_access_tokens")
            .order_by(db::col("id").desc())
            .get::<AccessTokenRow>()
            .await?;
        let tokens: Vec<serde_json::Value> = rows
            .into_iter()
            .filter(|row| client_id.is_none_or(|id| row.client_id == id))
            .filter(|row| user_id.is_none_or(|id| row.user_id == Some(id)))
            .skip(offset as usize)
            .take(limit as usize)
            .map(|row| {
                serde_json::json!({
                    "id": row.id,
                    "user_id": row.user_id,
                    "client_id": row.client_id,
                    "name": row.name,
                    "scopes": serde_json::from_str::<Vec<String>>(&row.scopes).unwrap_or_default(),
                    "revoked": row.revoked,
                    "expires_at": row.expires_at,
                    "family_id": row.family_id,
                    "dpop_jkt": row.dpop_jkt,
                    "resource": row.resource,
                })
            })
            .collect();
        Ok(tokens)
    }

    /// Every client, for the admin API, paginated.
    #[deprecated(since = "0.4.0", note = "use `passport.admin().clients()` instead")]
    pub async fn admin_clients(&self, limit: u64, offset: u64) -> laravel::Result<Vec<Client>> {
        let rows = db::table("oauth_clients")
            .order_by("id")
            .get::<ClientRow>()
            .await?;
        Ok(rows
            .into_iter()
            .map(Client::from)
            .skip(offset as usize)
            .take(limit as usize)
            .collect())
    }

    /// Delete expired auth codes and expired or revoked tokens. Returns
    /// how many rows were removed. Revoked refresh tokens are deleted
    /// only once expired: they are the reuse tripwire, and deleting
    /// them early would make a stolen token's reuse look like an
    /// unknown token instead of triggering family revocation.
    /// Deletes run in batches of 1000 so a large table does not hold
    /// locks for one long delete (A-L7).
    #[deprecated(
        since = "0.4.0",
        note = "use `passport.admin().purge_expired()` instead"
    )]
    pub async fn purge_expired(&self) -> laravel::Result<u64> {
        let now = now_unix();
        let mut removed = 0;
        removed += Self::delete_batch("oauth_auth_codes", PurgeFilter::Expired, now).await?;
        removed += Self::delete_batch("oauth_auth_codes", PurgeFilter::Revoked, now).await?;
        removed += Self::delete_batch("oauth_access_tokens", PurgeFilter::Expired, now).await?;
        removed += Self::delete_batch("oauth_access_tokens", PurgeFilter::Revoked, now).await?;
        removed += Self::delete_batch("oauth_refresh_tokens", PurgeFilter::Expired, now).await?;
        removed +=
            Self::delete_batch("oauth_refresh_tokens", PurgeFilter::RevokedExpired, now).await?;
        // Device codes have no refresh token to protect them: an
        // expired one is dead, and a denied one is terminal, so both
        // are removed. An approved code is consumed (deleted) by the
        // poll that issues its pair.
        removed += Self::delete_batch("oauth_device_codes", PurgeFilter::Expired, now).await?;
        // Pushed requests are single-use and short-lived; an expired
        // one can never be resolved.
        removed += Self::delete_batch("oauth_par_requests", PurgeFilter::Expired, now).await?;
        // Used DPoP proof ids are remembered only for the window in
        // which the proof could still be accepted; past that they
        // are dead weight.
        removed += Self::delete_batch("oauth_dpop_jtis", PurgeFilter::Expired, now).await?;
        // Client-assertion jtis and DPoP nonces are single-use and
        // short-lived; expired ones are dead weight. CIBA requests
        // past expiry can never be polled. Audit rows are kept —
        // they are the trail, not cache — and are never purged here.
        removed +=
            Self::delete_batch("oauth_client_assertion_jtis", PurgeFilter::Expired, now).await?;
        // Lockout counters whose window and lock have both passed
        // are dead weight; a live lock or a still-counting window
        // is kept.
        let lockout_cutoff = now.saturating_sub(
            i64::try_from(self.client_auth_failure_window_seconds.max(1)).unwrap_or(i64::MAX),
        );
        removed += laravel::db::query!(
            "DELETE FROM oauth_client_auth_lockouts WHERE window_started_at <= {lockout_cutoff} AND (locked_until IS NULL OR locked_until <= {now})"
        )
        .delete()
        .await?;
        removed += Self::delete_batch("oauth_dpop_nonces", PurgeFilter::Expired, now).await?;
        removed += Self::delete_batch("oauth_ciba_requests", PurgeFilter::Expired, now).await?;
        Ok(removed)
    }

    /// Delete rows from one table in batches of 1000, by filter.
    async fn delete_batch(table: &str, filter: PurgeFilter, now: i64) -> laravel::Result<u64> {
        let mut removed = 0;
        loop {
            let deleted = match (table, filter) {
                ("oauth_auth_codes", PurgeFilter::Expired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_auth_codes WHERE id IN (SELECT id FROM oauth_auth_codes WHERE expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_auth_codes", _) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_auth_codes WHERE id IN (SELECT id FROM oauth_auth_codes WHERE revoked = true LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_access_tokens", PurgeFilter::Expired) => {
                    // An access token is deleted only once no live
                    // refresh token references it: the refresh token
                    // reads the client, scopes, user and name from its
                    // access token on rotation, and a revoked refresh
                    // token is the reuse tripwire, so deleting the
                    // access token first would cascade-delete the
                    // refresh row (the `access_token_id` foreign key)
                    // and break both. An expired access token whose
                    // refresh token is still live lingers until that
                    // refresh token expires.
                    laravel::db::query!(
                        "DELETE FROM oauth_access_tokens WHERE id IN (SELECT id FROM oauth_access_tokens WHERE expires_at < {now} AND id NOT IN (SELECT access_token_id FROM oauth_refresh_tokens WHERE expires_at IS NULL OR expires_at >= {now}) LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_access_tokens", _) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_access_tokens WHERE id IN (SELECT id FROM oauth_access_tokens WHERE revoked = true AND id NOT IN (SELECT access_token_id FROM oauth_refresh_tokens WHERE expires_at IS NULL OR expires_at >= {now}) LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_device_codes", PurgeFilter::Expired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_device_codes WHERE id IN (SELECT id FROM oauth_device_codes WHERE expires_at < {now} OR status = 'denied' LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_par_requests", PurgeFilter::Expired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_par_requests WHERE id IN (SELECT id FROM oauth_par_requests WHERE expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_dpop_jtis", PurgeFilter::Expired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_dpop_jtis WHERE id IN (SELECT id FROM oauth_dpop_jtis WHERE expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_client_assertion_jtis", PurgeFilter::Expired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_client_assertion_jtis WHERE id IN (SELECT id FROM oauth_client_assertion_jtis WHERE expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_dpop_nonces", PurgeFilter::Expired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_dpop_nonces WHERE id IN (SELECT id FROM oauth_dpop_nonces WHERE expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                ("oauth_ciba_requests", PurgeFilter::Expired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_ciba_requests WHERE id IN (SELECT id FROM oauth_ciba_requests WHERE expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                (_, PurgeFilter::RevokedExpired) => {
                    laravel::db::query!(
                        "DELETE FROM oauth_refresh_tokens WHERE id IN (SELECT id FROM oauth_refresh_tokens WHERE revoked = true AND expires_at IS NOT NULL AND expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
                _ => {
                    laravel::db::query!(
                        "DELETE FROM oauth_refresh_tokens WHERE id IN (SELECT id FROM oauth_refresh_tokens WHERE expires_at IS NOT NULL AND expires_at < {now} LIMIT 1000)"
                    )
                    .delete()
                    .await?
                }
            };
            removed += deleted;
            if deleted == 0 {
                break;
            }
        }
        Ok(removed)
    }
}

/// What a purge batch deletes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PurgeFilter {
    /// Rows whose expiry has passed.
    Expired,
    /// Rows that are revoked.
    Revoked,
    /// Revoked rows whose expiry has also passed (the refresh-token
    /// reuse tripwire survives until expiry).
    RevokedExpired,
}
