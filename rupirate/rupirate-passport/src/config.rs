use laravel::config::Section;

/// Configuration for the passport package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct PassportConfig {
    /// Register the package's routes under `prefix`.
    #[env("PASSPORT_ROUTES", default = true)]
    pub routes: bool,

    /// The URL prefix of the package's routes.
    #[env("PASSPORT_PREFIX", default = "/oauth")]
    pub prefix: String,

    /// Where the authorize screen sends guests to log in.
    #[env("PASSPORT_LOGIN_URL", default = "/login")]
    pub login_url: String,

    /// Access token lifetime, in minutes.
    #[env("PASSPORT_ACCESS_TOKEN_MINUTES", default = 60)]
    pub access_token_minutes: u64,

    /// Refresh token lifetime, in minutes.
    #[env("PASSPORT_REFRESH_TOKEN_MINUTES", default = 20160)]
    pub refresh_token_minutes: u64,

    /// Authorization code lifetime, in minutes.
    #[env("PASSPORT_AUTH_CODE_MINUTES", default = 10)]
    pub auth_code_minutes: u64,

    /// Personal access token lifetime, in minutes.
    #[env("PASSPORT_PERSONAL_TOKEN_MINUTES", default = 525600)]
    pub personal_token_minutes: u64,

    /// The scopes tokens may carry, comma-separated
    /// (`PASSPORT_SCOPES=read,write`). A token may only request scopes
    /// from this list; an empty list means tokens carry no scopes at all.
    #[env("PASSPORT_SCOPES", default = "")]
    pub scopes: String,

    /// Which clients must use PKCE (RFC 7636). `public` (the default)
    /// requires S256 PKCE for public clients (those with no secret) and
    /// leaves it optional for confidential clients; `all` requires it
    /// for every client; `off` restores the old behaviour where any
    /// client may omit PKCE — only for a migration window, because it
    /// leaves public clients exposed to authorization-code interception.
    /// A per-client `pkce_required` column overrides this default.
    #[env("PASSPORT_PKCE_MODE", default = "public")]
    pub pkce_mode: String,

    /// Seconds after a refresh-token rotation during which presenting
    /// the old refresh token returns the already-issued pair instead
    /// of revoking the token family. Protects legitimate clients that
    /// retry a refresh after a network timeout. `0` is strict mode:
    /// any reuse of a rotated token revokes the family at once.
    #[env("PASSPORT_REFRESH_REUSE_GRACE_SECONDS", default = 10)]
    pub refresh_reuse_grace_seconds: u64,

    /// Whether presenting an already-rotated refresh token revokes the
    /// whole token family (`true`, the default) or is just an
    /// `invalid_grant` (`false`). `false` records families and logs
    /// reuse but does not revoke, for a cautious rollout — the
    /// attacker's rotated pair then stays live until it expires.
    #[env("PASSPORT_REFRESH_REUSE_REVOKES_FAMILY", default = true)]
    pub refresh_reuse_revokes_family: bool,

    /// How many requests per minute each client (by IP address) may
    /// make to the token, revocation, and introspection endpoints.
    /// `0` disables the throttle.
    #[env("PASSPORT_TOKEN_RATE_LIMIT_PER_MINUTE", default = 60)]
    pub token_rate_limit_per_minute: u32,

    /// The issuer (`iss`) of ID tokens and JWT access tokens, and the
    /// base URL of the discovery document. Production must set this
    /// to the app's base URL (e.g. `https://auth.example.com`); the
    /// default is the local development URL.
    #[env("PASSPORT_ISSUER", default = "http://localhost:8000")]
    pub issuer: String,

    /// The PEM of the RSA private key that signs ID tokens and JWT
    /// access tokens (PKCS#8, or PKCS#1). Empty means "generate an
    /// ephemeral RSA-2048 keypair on first use" — the key changes on
    /// every restart, so production must set a key. The public key is
    /// derived from the private key; set `jwt_public_key_pem` too
    /// only when the private key is elsewhere.
    #[env("PASSPORT_JWT_PRIVATE_KEY_PEM", default = "")]
    pub jwt_private_key_pem: String,

    /// The PEM of the RSA public key that verifies tokens
    /// (SubjectPublicKeyInfo). Only needed when the private key is
    /// not configured here (the server verifies but never signs).
    #[env("PASSPORT_JWT_PUBLIC_KEY_PEM", default = "")]
    pub jwt_public_key_pem: String,

    /// Extra RSA public keys (SubjectPublicKeyInfo PEMs) that verify
    /// tokens, for key rotation: the JWKS publishes every key here
    /// alongside the current signing key, so tokens signed with a
    /// retiring key keep verifying until it is retired. One format:
    /// either a JSON array of PEM strings
    /// (`["-----BEGIN PUBLIC KEY-----\n..."]`) or PEM blocks
    /// concatenated with newlines. Private keys are never accepted
    /// here — only public keys.
    #[env("PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM", default = "")]
    pub jwt_additional_public_keys_pem: String,

    /// The base64-encoded 32-byte key that encrypts client secrets
    /// at rest (AES-256-GCM) so `client_secret_jwt` can use the raw
    /// secret as its HMAC key (RFC 7523 §2.2). Generate with
    /// `openssl rand -base64 32`. When empty, new secrets are stored
    /// as SHA-256 hashes (as before) and `client_secret_jwt` is not
    /// advertised. Losing this key means rotating every client
    /// secret stored encrypted with it.
    #[env("PASSPORT_SECRET_ENCRYPTION_KEY", default = "")]
    pub secret_encryption_key: String,

    /// The scopes granted when a token request asks for no scope
    /// (comma- or space-separated, `PASSPORT_DEFAULT_SCOPES=read`).
    /// Empty (the default) means "no scopes", as before.
    #[env("PASSPORT_DEFAULT_SCOPES", default = "")]
    pub default_scopes: String,

    /// The access-token format: `opaque` (the default) issues random
    /// strings, `jwt` issues RS256 JWTs. A JWT access token is still
    /// recorded in `oauth_access_tokens` (its `jti` is the row id),
    /// so revocation works exactly as for opaque tokens — a revoked
    /// JWT is rejected. Switching formats does not invalidate tokens
    /// already issued: validation accepts both shapes regardless of
    /// this setting.
    #[env("PASSPORT_ACCESS_TOKEN_FORMAT", default = "opaque")]
    pub access_token_format: String,

    /// How long a device authorization (RFC 8628) lives, in minutes,
    /// before the device code expires.
    #[env("PASSPORT_DEVICE_CODE_MINUTES", default = 10)]
    pub device_code_minutes: u64,

    /// The verification URI shown to the user during a device flow
    /// (RFC 8628) — the page where they enter the user code.
    /// `{prefix}` is replaced with the package prefix (`/oauth` by
    /// default). Set a full URL in production
    /// (`https://auth.example.com/oauth/device`); the default is the
    /// path form, for apps that serve the page themselves.
    #[env("PASSPORT_DEVICE_VERIFICATION_URI", default = "{prefix}/device")]
    pub device_verification_uri: String,

    /// How long a pushed authorization request (RFC 9126) lives, in
    /// seconds, before its `request_uri` expires. A pushed request
    /// is single-use: it is deleted when the authorize page resolves
    /// it, so the lifetime only bounds how long the client may wait
    /// before sending the user to authorize.
    #[env("PASSPORT_PAR_REQUEST_SECONDS", default = 60)]
    pub par_request_seconds: u64,

    /// The subject identifier type (OIDC Core §8.1): `public` (the
    /// default — `sub` is the user id) or `pairwise` (a different
    /// `sub` per sector, so clients in different sectors cannot
    /// correlate users).
    #[env("PASSPORT_SUBJECT_TYPE", default = "public")]
    pub subject_type: String,

    /// Human-readable descriptions for scopes, as
    /// `scope=description` pairs separated by commas
    /// (`PASSPORT_SCOPE_DESCRIPTIONS=read=Read your data,write=Modify
    /// your data`). Shown on the authorize page next to each scope's
    /// checkbox. Scopes without a description show no description.
    #[env("PASSPORT_SCOPE_DESCRIPTIONS", default = "")]
    pub scope_descriptions: String,

    /// The resource indicators (RFC 8707) clients may ask for,
    /// comma-separated. When empty (the default), the `resource`
    /// parameter is rejected with `invalid_target`: no resource
    /// restriction is enforced and none is advertised. Set this to
    /// the list of resource server identifiers the server serves.
    #[env("PASSPORT_ALLOWED_RESOURCES", default = "")]
    pub allowed_resources: String,

    /// Whether dynamic client registration (RFC 7591) requires a
    /// bearer token. When `false` (the default) anyone may register
    /// a client — apps that need a gated registry should put the
    /// route behind their own check or set this to `true` and set
    /// `registration_token`.
    #[env("PASSPORT_REGISTRATION_REQUIRES_TOKEN", default = false)]
    pub registration_requires_token: bool,

    /// The bearer token that gates dynamic registration when
    /// `registration_requires_token` is `true`. Empty by default.
    #[env("PASSPORT_REGISTRATION_TOKEN", default = "")]
    pub registration_token: String,

    /// Whether the admin API (`{prefix}/admin/*`) is enabled.
    /// `false` by default; the API stays disabled unless this is
    /// `true` AND `admin_token` is set — a flag without a token
    /// logs a warning and leaves the API off.
    #[env("PASSPORT_ADMIN_API", default = false)]
    pub admin_api: bool,

    /// The bearer token that gates the admin API. Empty by default.
    #[env("PASSPORT_ADMIN_TOKEN", default = "")]
    pub admin_token: String,

    /// How many failed client-authentication attempts (wrong,
    /// missing, or over-long secret, or a bad `client_secret_jwt` /
    /// `private_key_jwt` signature) one client may make
    /// inside the failure window before it is locked out. The
    /// lockout is per client, so it holds against guessing spread
    /// over many IP addresses, where the per-IP token throttle does
    /// not. `0` disables the lockout entirely (and the lockout table
    /// is never read, so an app that has not run the lockout
    /// migration yet can set `0` until it does).
    #[env("PASSPORT_CLIENT_AUTH_MAX_FAILURES", default = 10)]
    pub client_auth_max_failures: u32,

    /// The window, in seconds, over which failed client
    /// authentication attempts are counted. Failures older than the
    /// window stop counting: the counter restarts at the next
    /// failure. A successful authentication clears the counter at
    /// once.
    #[env("PASSPORT_CLIENT_AUTH_FAILURE_WINDOW_SECONDS", default = 900)]
    pub client_auth_failure_window_seconds: u64,

    /// How long, in seconds, a client stays locked out once it
    /// reaches `client_auth_max_failures`. While locked, every
    /// authentication for that client is refused with the same
    /// `invalid_client` error as a wrong secret, including one with
    /// the correct secret. An operator can end a lockout early with
    /// `passport.clients().unlock_auth(id)`.
    #[env("PASSPORT_CLIENT_AUTH_LOCKOUT_SECONDS", default = 900)]
    pub client_auth_lockout_seconds: u64,
}

impl PassportConfig {
    /// Whether PKCE is required for this client under the configured
    /// `pkce_mode` (before the per-client override is considered).
    pub fn pkce_required_by_mode(&self, confidential: bool) -> bool {
        match self.pkce_mode.as_str() {
            "all" => true,
            "off" => false,
            _ => !confidential, // "public" (and any unknown value): public clients only
        }
    }
}
