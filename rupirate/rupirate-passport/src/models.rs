//! The types a Passport server stores and hands out: OAuth clients,
//! access tokens, and token responses.

use std::fmt;

use laravel::db;
use serde::Serialize;

/// An OAuth client: an application that asks users to authorize it.
#[derive(Debug, Clone)]
pub struct Client {
    /// The client's ID.
    pub id: i64,
    /// The user who owns the client, when clients belong to users.
    pub user_id: Option<i64>,
    /// The client's display name.
    pub name: String,
    /// The redirect URIs the client may use, exactly as registered.
    pub redirect_uris: Vec<String>,
    /// Whether this client issues personal access tokens.
    pub personal_access_client: bool,
    /// Whether the client was revoked.
    pub revoked: bool,
    /// Whether the row holds a secret (i.e. the client is confidential).
    pub(crate) has_secret: bool,
    /// Whether this client must use PKCE, overriding the server-wide
    /// `pkce_mode`. `None` means "follow the server default".
    pub pkce_required: Option<bool>,
    /// The access-token lifetime for this client, in minutes.
    /// `None` means "the server-wide `access_token_minutes`".
    pub access_token_minutes: Option<u64>,
    /// The refresh-token lifetime for this client, in minutes.
    /// `None` means "the server-wide `refresh_token_minutes`".
    pub refresh_token_minutes: Option<u64>,
    /// The scopes this client may request. `None` means "any scope
    /// the server grants"; `Some` narrows it to this list (the
    /// `openid` protocol scope is never restricted).
    pub allowed_scopes: Option<Vec<String>>,
    /// The client's JWKS URI (RFC 7523), when it registers its
    /// public keys by URL instead of inline.
    pub jwks_uri: Option<String>,
    /// The client's public keys as an inline JWKS document (RFC
    /// 7523), when it registers them inline instead of by URL.
    pub jwks: Option<String>,
    /// The token endpoint auth method the client registered
    /// (`client_secret_basic`, `client_secret_post`,
    /// `private_key_jwt`, `client_secret_jwt`, `none`). `None`
    /// means "any method this server supports".
    pub token_endpoint_auth_method: Option<String>,
    /// The grant types the client registered (RFC 7591). `None`
    /// means "any grant this server supports".
    pub grant_types: Option<Vec<String>>,
    /// The response types the client registered (RFC 7591). `None`
    /// means "any response type this server supports".
    pub response_types: Option<Vec<String>>,
    /// The sector identifier for pairwise subjects (OIDC Core
    /// §8.1). `None` means "the host of the first redirect URI".
    pub sector_identifier_uri: Option<String>,
    /// The front-channel logout URI (OIDC RP-Initiated Logout).
    pub frontchannel_logout_uri: Option<String>,
    /// The back-channel logout URI (OIDC Back-Channel Logout).
    pub backchannel_logout_uri: Option<String>,
    /// The post-logout redirect URIs the client registered.
    pub post_logout_redirect_uris: Vec<String>,
    /// Whether this first-party client skips the consent screen at
    /// authorize (Laravel Passport's `skipsAuthorization`). The user
    /// must still be authenticated. Only for apps you control and
    /// trust — a third-party client with this flag is a hole.
    pub skip_consent: bool,
    /// Whether this client is a resource server allowed to
    /// introspect other clients' tokens. Off by default: without
    /// the flag, a token only answers to the client it was issued
    /// to. Only for services you control and trust — a resource
    /// server can read the details of any token it introspects.
    pub resource_server: bool,
    /// Whether the stored secret is encrypted (AES-256-GCM) rather
    /// than a SHA-256 hash. Recorded for parity with the row; the
    /// check itself reads the `enc:v1:` prefix on the stored value.
    #[allow(dead_code)]
    pub(crate) secret_encrypted: bool,
}

/// Split a loopback `http` URI into (scheme, host, port, path).
/// Returns `None` when the URI is not a loopback `http` URI. The
/// host is one of `localhost`, `127.0.0.1`, or `[::1]`; the port is
/// the port when one is present, else `None`; the path is the part
/// after the host and port, or empty when absent.
fn split_loopback_uri(uri: &str) -> Option<(&str, &str, Option<&str>, &str)> {
    // The authority is parsed strictly: no userinfo, backslash,
    // fragment, controls, or spaces, and the port must be a real
    // port. `http://localhost:123@evil.example/callback` has
    // browser host `evil.example`; it must never compare equal
    // to a registered loopback URI.
    if uri.contains(['\\', '#']) || uri.chars().any(|c| c.is_control() || c == ' ') {
        return None;
    }
    let rest = uri.strip_prefix("http://")?;
    let (host, after) = if let Some(after_bracket) = rest.strip_prefix("[::1]") {
        ("[::1]", after_bracket)
    } else {
        match rest.find([':', '/', '?']) {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        }
    };
    if host != "localhost" && host != "127.0.0.1" && host != "[::1]" {
        return None;
    }
    let (port, path) = if let Some(after_colon) = after.strip_prefix(':') {
        let port_len = after_colon
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let (port, path) = after_colon.split_at(port_len);
        if port.is_empty()
            || port.len() > 5
            || port
                .parse::<u32>()
                .map(|n| n == 0 || n > 65_535)
                .unwrap_or(true)
        {
            return None;
        }
        (Some(port), path)
    } else {
        (None, after)
    };
    if !(path.is_empty() || path.starts_with('/') || path.starts_with('?')) {
        return None;
    }
    Some(("http", host, port, path))
}

impl Client {
    /// Whether `redirect_uri` is one of the client's registered URIs.
    /// An exact match is required — no prefix or pattern matching —
    /// except for loopback URIs (RFC 8252 section 7.3): a loopback
    /// redirect URI matches a registered loopback URI with the same
    /// scheme, host, and path, whatever the port, because a native
    /// app may listen on any ephemeral port the operating system
    /// gives it at the time of the request.
    pub fn allows_redirect_uri(&self, redirect_uri: &str) -> bool {
        if self.redirect_uris.iter().any(|uri| uri == redirect_uri) {
            return true;
        }
        let Some((scheme, host, _, path)) = split_loopback_uri(redirect_uri) else {
            return false;
        };
        self.redirect_uris.iter().any(|uri| {
            let Some((held_scheme, held_host, _, held_path)) = split_loopback_uri(uri) else {
                return false;
            };
            held_scheme == scheme && held_host == host && held_path == path
        })
    }

    /// Whether the client is confidential (has a secret). Public
    /// clients authenticate with PKCE instead.
    pub fn is_confidential(&self) -> bool {
        self.has_secret
    }

    /// Whether this client must use PKCE: its own `pkce_required`
    /// column wins; otherwise the server-wide `pkce_mode` decides
    /// (public clients by default).
    pub fn pkce_required(&self, pkce_mode: &str) -> bool {
        // A `none` client presents no credential, so PKCE is the
        // only thing binding a code to it: required even when a
        // secret from before a method update is still on the row
        // (which would otherwise read as confidential) and even
        // when the per-client column or the mode says otherwise.
        if self.token_endpoint_auth_method.as_deref() == Some("none") {
            return true;
        }
        match self.pkce_required {
            Some(required) => required,
            None => match pkce_mode {
                "all" => true,
                "off" => false,
                _ => !self.is_confidential(), // "public" (and any unknown value)
            },
        }
    }
}

/// A bearer token that was issued and is still valid.
#[derive(Debug, Clone)]
pub struct AccessToken {
    /// The token's ID (the SHA-256 of the token string itself).
    pub id: String,
    /// The user the token acts for, or `None` for client-credentials
    /// tokens.
    pub user_id: Option<i64>,
    /// The client the token was issued to.
    pub client_id: i64,
    /// The token's name, for personal access tokens.
    pub name: Option<String>,
    /// The scopes the token carries.
    pub scopes: Vec<String>,
    /// Unix seconds when the token expires, or `None` when it never does.
    pub expires_at: Option<i64>,
    /// The token family this token belongs to.
    pub family_id: String,
    /// The OIDC nonce the token was issued with, when the grant
    /// included the `openid` scope.
    pub nonce: Option<String>,
    /// When the user authenticated, in Unix seconds — the `auth_time`
    /// claim of ID tokens minted from this token.
    pub auth_time: Option<i64>,
    /// The JWK SHA-256 thumbprint (`cnf.jkt`, RFC 9449 §6.1) of the
    /// public key this token is bound to, when it is DPoP-bound.
    /// `None` means an ordinary bearer token.
    pub dpop_jkt: Option<String>,
    /// The rich authorization details (RFC 9396) the token carries,
    /// as JSON text.
    pub authorization_details: Option<String>,
    /// The resource indicators (RFC 8707) the token is for,
    /// space-delimited.
    pub resource: Option<String>,
    /// The actor chain (RFC 8693), as JSON text — the `act` claim's
    /// value for JWT access tokens.
    pub act: Option<String>,
    /// The satisfied authentication context class (OIDC step-up).
    pub acr: Option<String>,
    /// The authentication methods used (OIDC step-up), as JSON.
    pub amr: Option<String>,
}

impl AccessToken {
    /// Whether the token carries `scope`. A wildcard held scope
    /// satisfies any scope in its namespace (`notes.*` covers
    /// `notes.read`); a bare `*` covers everything.
    pub fn token_can(&self, scope: &str) -> bool {
        self.scopes
            .iter()
            .any(|held| crate::passport::scope_matches(held, scope))
    }

    /// Whether the token carries every scope in `scopes`.
    pub fn token_can_all(&self, scopes: &[&str]) -> bool {
        scopes.iter().all(|scope| self.token_can(scope))
    }

    /// Whether the token has expired.
    pub fn is_expired(&self) -> bool {
        match self.expires_at {
            Some(expires_at) => expires_at <= crate::passport::now_unix(),
            None => false,
        }
    }
}

/// A token response, as the token endpoint returns it (RFC 6749 §5.1).
///
/// `Debug` is hand-written: the pair holds live tokens, which must
/// never appear in logs or panic output (same redaction pattern as
/// `ClientRow`).
#[derive(Clone, Serialize)]
pub struct TokenPair {
    /// The bearer token.
    pub access_token: String,
    /// `Bearer` for a bearer token, `DPoP` for a DPoP-bound token.
    pub token_type: String,
    /// Seconds until the access token expires.
    pub expires_in: u64,
    /// The refresh token, when the grant issues one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// The granted scopes, space-delimited, when any were granted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The OpenID Connect ID token, when the grant included the
    /// `openid` scope. An RS256 JWT; verify it against the JWKS at
    /// `/.well-known/jwks.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    /// The rich authorization details (RFC 9396) the grant carried,
    /// echoed back when the grant carried any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_details: Option<serde_json::Value>,
    /// The resource indicators (RFC 8707) the token is for,
    /// space-delimited, when the grant carried any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

impl fmt::Debug for TokenPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenPair")
            .field("access_token", &"[redacted]")
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[redacted]"),
            )
            .field("scope", &self.scope)
            // An ID token is a signed JWT, not a bearer secret, but
            // it still identifies the user — redact it like the rest.
            .field("id_token", &self.id_token.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

/// A row of the `oauth_clients` table.
///
/// `Debug` is hand-written: the row holds the client secret, which
/// must never appear in logs or panic output (same redaction pattern
/// as the other secret-bearing types in this workspace).
#[derive(db::FromRow)]
pub(crate) struct ClientRow {
    pub id: i64,
    pub user_id: Option<i64>,
    pub name: String,
    pub secret: Option<String>,
    pub redirect_uris: String,
    pub personal_access_client: bool,
    pub revoked: bool,
    pub pkce_required: Option<bool>,
    pub access_token_minutes: Option<i64>,
    pub refresh_token_minutes: Option<i64>,
    pub allowed_scopes: Option<String>,
    pub jwks_uri: Option<String>,
    pub jwks: Option<String>,
    pub token_endpoint_auth_method: Option<String>,
    pub grant_types: Option<String>,
    pub response_types: Option<String>,
    pub sector_identifier_uri: Option<String>,
    pub frontchannel_logout_uri: Option<String>,
    pub backchannel_logout_uri: Option<String>,
    pub post_logout_redirect_uris: Option<String>,
    #[allow(dead_code)]
    pub tls_client_auth_subject_dn: Option<String>,
    /// Whether the `secret` column holds an encrypted secret rather
    /// than a SHA-256 hash. Added by migration 000016; older rows
    /// (and rows written before the migration ran) read as false.
    #[allow(dead_code)]
    pub secret_encrypted: Option<bool>,
    /// Whether the client skips the consent screen. Added by
    /// migration 000016; older rows read as false.
    #[allow(dead_code)]
    pub skip_consent: Option<bool>,
    /// Whether the client is a resource server allowed to
    /// introspect other clients' tokens. Added by migration
    /// 000017; older rows read as false.
    #[allow(dead_code)]
    pub resource_server: Option<bool>,
}

impl fmt::Debug for ClientRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientRow")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field("name", &self.name)
            .field("secret", &self.secret.as_ref().map(|_| "[redacted]"))
            .field("redirect_uris", &self.redirect_uris)
            .field("personal_access_client", &self.personal_access_client)
            .field("revoked", &self.revoked)
            .field("pkce_required", &self.pkce_required)
            .finish()
    }
}

impl From<ClientRow> for Client {
    fn from(row: ClientRow) -> Self {
        let redirect_uris = serde_json::from_str(&row.redirect_uris).unwrap_or_default();
        let has_secret = row
            .secret
            .as_deref()
            .is_some_and(|secret| !secret.is_empty());
        Self {
            id: row.id,
            user_id: row.user_id,
            name: row.name,
            redirect_uris,
            personal_access_client: row.personal_access_client,
            revoked: row.revoked,
            has_secret,
            pkce_required: row.pkce_required,
            access_token_minutes: row
                .access_token_minutes
                .and_then(|minutes| u64::try_from(minutes).ok()),
            refresh_token_minutes: row
                .refresh_token_minutes
                .and_then(|minutes| u64::try_from(minutes).ok()),
            allowed_scopes: row
                .allowed_scopes
                .as_deref()
                .map(crate::passport::split_scopes),
            jwks_uri: row.jwks_uri,
            jwks: row.jwks,
            token_endpoint_auth_method: row.token_endpoint_auth_method,
            grant_types: row
                .grant_types
                .as_deref()
                .map(|json| serde_json::from_str(json).unwrap_or_default()),
            response_types: row
                .response_types
                .as_deref()
                .map(|json| serde_json::from_str(json).unwrap_or_default()),
            sector_identifier_uri: row.sector_identifier_uri,
            frontchannel_logout_uri: row.frontchannel_logout_uri,
            backchannel_logout_uri: row.backchannel_logout_uri,
            post_logout_redirect_uris: row
                .post_logout_redirect_uris
                .as_deref()
                .map(|json| serde_json::from_str(json).unwrap_or_default())
                .unwrap_or_default(),
            skip_consent: row.skip_consent.unwrap_or(false),
            resource_server: row.resource_server.unwrap_or(false),
            secret_encrypted: row.secret_encrypted.unwrap_or(false),
        }
    }
}

/// A row of the `oauth_access_tokens` table.
#[derive(Debug, db::FromRow)]
pub(crate) struct AccessTokenRow {
    pub id: String,
    pub user_id: Option<i64>,
    pub client_id: i64,
    pub name: Option<String>,
    pub scopes: String,
    pub revoked: bool,
    pub expires_at: Option<i64>,
    pub family_id: String,
    pub nonce: Option<String>,
    pub auth_time: Option<i64>,
    /// The JWK SHA-256 thumbprint of the DPoP key the token is
    /// bound to, or `None` for a bearer token.
    pub dpop_jkt: Option<String>,
    /// The rich authorization details (RFC 9396), as JSON text.
    pub authorization_details: Option<String>,
    /// The resource indicators (RFC 8707), space-delimited.
    pub resource: Option<String>,
    /// The actor chain (RFC 8693), as JSON text.
    pub act: Option<String>,
    /// The satisfied `acr` (OIDC step-up).
    pub acr: Option<String>,
    /// The `amr` values (OIDC step-up), as a JSON array.
    pub amr: Option<String>,
}

impl From<AccessTokenRow> for AccessToken {
    fn from(row: AccessTokenRow) -> Self {
        Self {
            id: row.id,
            user_id: row.user_id,
            client_id: row.client_id,
            name: row.name,
            scopes: serde_json::from_str(&row.scopes).unwrap_or_default(),
            expires_at: row.expires_at,
            family_id: row.family_id,
            nonce: row.nonce,
            auth_time: row.auth_time,
            dpop_jkt: row.dpop_jkt,
            authorization_details: row.authorization_details,
            resource: row.resource,
            act: row.act,
            acr: row.acr,
            amr: row.amr,
        }
    }
}

/// The `cnf` (confirmation) claim (RFC 7800, RFC 9449 §6.1): the
/// JWK SHA-256 thumbprint of the public key a token is bound to.
/// Present in introspection responses and in JWT access tokens for
/// DPoP-bound tokens; absent for bearer tokens.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Cnf {
    /// The RFC 7638 SHA-256 thumbprint of the bound public key.
    pub jkt: String,
}

/// A row of the `oauth_refresh_tokens` table.
#[derive(Debug, db::FromRow)]
pub(crate) struct RefreshTokenRow {
    pub id: String,
    pub access_token_id: String,
    pub revoked: bool,
    pub expires_at: Option<i64>,
    pub family_id: String,
    pub replaced_by: Option<String>,
    pub revoked_at: Option<i64>,
}

/// A row of the `oauth_auth_codes` table.
#[derive(Debug, db::FromRow)]
pub(crate) struct AuthCodeRow {
    pub id: String,
    pub user_id: i64,
    pub client_id: i64,
    pub scopes: String,
    pub redirect_uri: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    pub expires_at: i64,
    pub revoked: bool,
    pub nonce: Option<String>,
    pub auth_time: Option<i64>,
    /// The token family the code issued (written back at claim
    /// time), or `None` for a code that never issued a pair.
    /// Used to revoke the family when the code is replayed.
    pub family_id: Option<String>,
    /// The DPoP key thumbprint the code is bound to (RFC 9449 §10).
    pub dpop_jkt: Option<String>,
    /// The rich authorization details (RFC 9396), as JSON text.
    pub authorization_details: Option<String>,
    /// The resource indicators (RFC 8707), space-delimited.
    pub resource: Option<String>,
    /// The satisfied `acr` (OIDC step-up).
    pub acr: Option<String>,
}

/// A row of the `oauth_device_codes` table (RFC 8628).
#[derive(Debug, db::FromRow)]
pub(crate) struct DeviceCodeRow {
    /// The SHA-256 of the device code.
    pub id: String,
    /// The SHA-256 of the user code (normalized, no dash). Loaded
    /// with the row but never read: the code is the lookup key, so
    /// by the time the row is in hand its value is already known.
    #[allow(dead_code)]
    pub user_code: String,
    pub client_id: i64,
    pub scopes: String,
    pub user_id: Option<i64>,
    /// `pending`, `approved`, or `denied`.
    pub status: String,
    pub expires_at: i64,
    pub last_polled_at: Option<i64>,
    pub interval_seconds: i64,
}

/// The device authorization response (RFC 8628 §3.2), as the device
/// code endpoint returns it. The codes are shown once, at issuance —
/// only their hashes are stored.
#[derive(Clone, serde::Serialize)]
pub struct DeviceCodeResponse {
    /// The code the device polls with. Shown once.
    pub device_code: String,
    /// The short code the user types on the verification page.
    /// Shown once, as `XXXX-XXXX`.
    pub user_code: String,
    /// The verification URI, as a path or URL.
    pub verification_uri: String,
    /// The verification URI with the user code filled in.
    pub verification_uri_complete: String,
    /// Seconds until the codes expire.
    pub expires_in: u64,
    /// Seconds the device must wait between polls.
    pub interval: u64,
}

/// A row of the `oauth_par_requests` table (RFC 9126).
#[derive(Debug, db::FromRow)]
pub(crate) struct ParRequestRow {
    /// The SHA-256 of the `request_uri`'s random part.
    pub id: String,
    /// The client that pushed the request. Loaded with the row but
    /// never read: the client id is inside `params` too, and the
    /// authorize page trusts the stored parameters, not this column.
    #[allow(dead_code)]
    pub client_id: i64,
    /// The authorize parameters, as JSON.
    pub params: String,
    /// When the request expires. Loaded with the row but never read:
    /// expiry is enforced by the conditional delete that claims the
    /// request, not by reading this column.
    #[allow(dead_code)]
    pub expires_at: i64,
}

/// A row of the `oauth_dpop_jtis` table (RFC 9449 §11.1): the hash
/// of a used DPoP proof's `jti`, and when it stops being tracked.
#[derive(Debug, db::FromRow)]
pub(crate) struct DpopJtiRow {
    /// The SHA-256 of the proof's `jti`. Loaded with the row but
    /// never read: it is the lookup key, so by the time the row is
    /// in hand its value is already known.
    #[allow(dead_code)]
    pub id: String,
    pub expires_at: i64,
}

/// A row of the `oauth_client_auth_lockouts` table: the
/// failed-authentication counter for one confidential client.
#[derive(Debug, db::FromRow)]
pub(crate) struct ClientAuthLockoutRow {
    #[allow(dead_code)]
    pub client_id: i64,
    pub failed_attempts: i64,
    /// Read by the conditional `UPDATE` that restarts the window,
    /// not by Rust code.
    #[allow(dead_code)]
    pub window_started_at: i64,
    pub locked_until: Option<i64>,
}

/// A row of the `oauth_audit_log` table (step 13).
#[derive(Debug, db::FromRow)]
pub(crate) struct AuditLogRow {
    pub id: i64,
    pub occurred_at: i64,
    pub event: String,
    pub client_id: Option<i64>,
    pub user_id: Option<i64>,
    pub ip: Option<String>,
    pub details: Option<String>,
}

/// A row of the `oauth_consents` table (step 11).
#[derive(Debug, db::FromRow)]
/// A remembered consent row. The `user_id`/`client_id`/`granted_at`
/// fields are the query's filter/audit columns — the lookup only
/// reads `scopes` back.
#[allow(dead_code)]
pub(crate) struct ConsentRow {
    #[allow(dead_code)]
    pub id: i64,
    pub user_id: i64,
    pub client_id: i64,
    pub scopes: String,
    pub granted_at: i64,
}

/// A row of the `oauth_registration_tokens` table (RFC 7592).
#[derive(Debug, db::FromRow)]
pub(crate) struct RegistrationTokenRow {
    #[allow(dead_code)]
    pub id: String,
    pub client_id: i64,
    #[allow(dead_code)]
    pub created_at: i64,
}

/// A row of the `oauth_client_assertion_jtis` table (RFC 7523).
#[derive(Debug, db::FromRow)]
pub(crate) struct ClientAssertionJtiRow {
    #[allow(dead_code)]
    pub id: String,
    pub expires_at: i64,
}

/// A row of the `oauth_dpop_nonces` table (RFC 9449 DPoP-Nonce).
#[derive(Debug, db::FromRow)]
/// An issued DPoP nonce. Nonces are claimed by deleting the row
/// by value (no row is ever constructed in Rust).
#[allow(dead_code)]
pub(crate) struct DpopNonceRow {
    #[allow(dead_code)]
    pub id: String,
    pub expires_at: i64,
}

/// A row of the `oauth_ciba_requests` table (CIBA Core §7).
#[derive(Debug, db::FromRow)]
pub(crate) struct CibaRequestRow {
    pub id: String,
    pub client_id: i64,
    pub user_id: Option<i64>,
    pub scopes: String,
    pub login_hint: Option<String>,
    pub binding_message: Option<String>,
    pub user_code: Option<String>,
    pub client_notification_token: Option<String>,
    pub client_notification_endpoint: Option<String>,
    pub status: String,
    pub expires_at: i64,
    /// When the request was created (audit trail only — the expiry
    /// is read from `expires_at`).
    #[allow(dead_code)]
    pub created_at: i64,
}

impl std::fmt::Debug for DeviceCodeResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The device and user codes are credentials until they
        // expire; they never belong in a log line.
        f.debug_struct("DeviceCodeResponse")
            .field("device_code", &"[redacted]")
            .field("user_code", &"[redacted]")
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}
