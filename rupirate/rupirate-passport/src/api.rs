//! The concept API: one class per concept, reached from
//! [`Passport`].
//!
//! `Passport` itself is the server: configuration, hooks, scope and
//! metadata questions, and the entry points below. Everything that
//! acts on one concept lives on that concept's class, so the call
//! site says what it is touching:
//!
//! ```ignore
//! let (client, secret) = passport.clients().create("My App", None, &uris, false).await?;
//! let pair = passport.tokens().personal_access(user_id, client.id, "api", &[]).await?;
//! passport.users().revoke_all_tokens(user_id).await?;
//! ```
//!
//! Each class is a borrowed view of the same [`Passport`] service
//! (no new state, no extra container registration): resolve
//! `Passport` once, then call `clients()`, `tokens()`, `grants()`,
//! `users()`, `admin()`, `audit()`, `keys()`, or `registration()`.
//!
//! The old flat methods on `Passport` (`create_client`,
//! `revoke_token`, `admin_stats`, ...) still work, but they are
//! deprecated aliases for these classes and will be removed in a
//! future release. New code should use the concept classes.

use crate::dpop::DpopProof;
use crate::models::{AccessToken, Client, DeviceCodeResponse, TokenPair};
use crate::passport::{
    AuditEvent, AuditFilter, AuthCodeOptions, AuthorizedClientSummary, ClientOptions,
    ClientRegistration, DeviceApproval, DynamicRegistration, Introspection, ParParams, ParResponse,
    Passport, PassportError, UserTokenSummary,
};

macro_rules! concept {
    ($name:ident, $doc:expr) => {
        #[doc = $doc]
        pub struct $name<'a> {
            passport: &'a Passport,
        }

        impl<'a> $name<'a> {
            pub(crate) fn new(passport: &'a Passport) -> Self {
                Self { passport }
            }

            /// The underlying [`Passport`] service.
            pub fn passport(&self) -> &'a Passport {
                self.passport
            }
        }
    };
}

concept!(
    Clients,
    "Client management and client authentication: create, find, \
     update, rotate, revoke, and authenticate the OAuth clients. \
     Reached with [`Passport::clients`]."
);
concept!(
    Tokens,
    "Access and refresh tokens: issue personal access tokens, \
     validate, introspect, and revoke tokens and token families. \
     Reached with [`Passport::tokens`]."
);
concept!(
    Grants,
    "The OAuth grants: authorization codes, client credentials, \
     refresh, device flow, pushed authorization requests, token \
     exchange, and CIBA. Reached with [`Passport::grants`]."
);
concept!(
    Users,
    "What a user has granted: their tokens, their authorized \
     clients, and their remembered consent. Reached with \
     [`Passport::users`]."
);
concept!(
    Admin,
    "The admin API's service side: statistics, token and client \
     listings, and purging expired rows. Reached with \
     [`Passport::admin`]."
);
concept!(
    Audit,
    "The audit trail: record events and read them back. Reached \
     with [`Passport::audit`]."
);
concept!(
    SigningKeys,
    "The RS256 signing keys: add, retire, and inspect the current \
     key. Reached with [`Passport::keys`]."
);
concept!(
    Registration,
    "Dynamic client registration (RFC 7591/7592): register a \
     client and manage it with its registration token. Reached \
     with [`Passport::registration`]."
);

impl Passport {
    /// Client management and client authentication.
    pub fn clients(&self) -> Clients<'_> {
        Clients::new(self)
    }

    /// Access and refresh tokens.
    pub fn tokens(&self) -> Tokens<'_> {
        Tokens::new(self)
    }

    /// The OAuth grants (authorization code, client credentials,
    /// refresh, device, PAR, token exchange, CIBA).
    pub fn grants(&self) -> Grants<'_> {
        Grants::new(self)
    }

    /// A user's tokens, authorized clients, and consent.
    pub fn users(&self) -> Users<'_> {
        Users::new(self)
    }

    /// Admin statistics, listings, and purging.
    pub fn admin(&self) -> Admin<'_> {
        Admin::new(self)
    }

    /// The audit trail.
    pub fn audit(&self) -> Audit<'_> {
        Audit::new(self)
    }

    /// The RS256 signing keys.
    pub fn keys(&self) -> SigningKeys<'_> {
        SigningKeys::new(self)
    }

    /// Dynamic client registration (RFC 7591/7592).
    pub fn registration(&self) -> Registration<'_> {
        Registration::new(self)
    }
}

#[allow(deprecated)]
impl Clients<'_> {
    /// Create a confidential client; returns it and its secret
    /// (shown once). See the deprecated
    /// `Passport::create_client` for the full contract.
    pub async fn create(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
        personal_access: bool,
    ) -> laravel::Result<(Client, String)> {
        self.passport
            .create_client(name, user_id, redirect_uris, personal_access)
            .await
    }

    /// Create a confidential client with per-client options.
    pub async fn create_with_options(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
        personal_access: bool,
        options: ClientOptions,
    ) -> laravel::Result<(Client, String)> {
        self.passport
            .create_client_with_options(name, user_id, redirect_uris, personal_access, options)
            .await
    }

    /// Create a public client (no secret; PKCE is mandatory).
    pub async fn create_public(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
    ) -> laravel::Result<Client> {
        self.passport
            .create_public_client(name, user_id, redirect_uris)
            .await
    }

    /// Create a public client with per-client options.
    pub async fn create_public_with_options(
        &self,
        name: &str,
        user_id: Option<i64>,
        redirect_uris: &[String],
        options: ClientOptions,
    ) -> laravel::Result<Client> {
        self.passport
            .create_public_client_with_options(name, user_id, redirect_uris, options)
            .await
    }

    /// The clients owned by `user_id`.
    pub async fn list(&self, user_id: i64) -> laravel::Result<Vec<Client>> {
        self.passport.list_clients(user_id).await
    }

    /// The client with this ID, or `None`.
    pub async fn find(&self, id: i64) -> laravel::Result<Option<Client>> {
        self.passport.find_client(id).await
    }

    /// Rename a client and/or replace its redirect URIs.
    pub async fn update(
        &self,
        id: i64,
        name: Option<String>,
        redirect_uris: Option<Vec<String>>,
    ) -> laravel::Result<Client> {
        self.passport.update_client(id, name, redirect_uris).await
    }

    /// Replace a client's per-client options.
    pub async fn update_options(&self, id: i64, options: ClientOptions) -> laravel::Result<Client> {
        self.passport.update_client_options(id, options).await
    }

    /// Set whether the consent screen is skipped for this client.
    pub async fn set_skip_consent(&self, id: i64, skip_consent: bool) -> laravel::Result<()> {
        self.passport
            .set_client_skip_consent(id, skip_consent)
            .await
    }

    /// Mark a client as a resource server (it may introspect other
    /// clients' tokens), or unmark it.
    pub async fn set_resource_server(&self, id: i64, resource_server: bool) -> laravel::Result<()> {
        self.passport
            .set_client_resource_server(id, resource_server)
            .await
    }

    /// Issue a client a fresh secret and return it, once.
    pub async fn rotate_secret(&self, id: i64) -> laravel::Result<String> {
        self.passport.rotate_client_secret(id).await
    }

    /// Authenticate a client by id and secret, with the per-client
    /// failure lockout applied.
    pub async fn authenticate(
        &self,
        id: i64,
        secret: Option<&str>,
    ) -> Result<Client, PassportError> {
        self.passport.authenticate_client(id, secret).await
    }

    /// Authenticate a client with a JWT assertion (RFC 7523:
    /// `private_key_jwt` or `client_secret_jwt`), with the
    /// per-client failure lockout applied.
    pub async fn authenticate_jwt(
        &self,
        assertion: &str,
        token_endpoint_url: &str,
    ) -> Result<Client, PassportError> {
        self.passport
            .authenticate_client_jwt(assertion, token_endpoint_url)
            .await
    }

    /// Revoke a client and all of its tokens and codes.
    pub async fn revoke(&self, id: i64) -> laravel::Result<()> {
        self.passport.revoke_client(id).await
    }

    /// Set a client's registered JWKS (inline or by URI), for
    /// `private_key_jwt`.
    pub async fn set_jwks(
        &self,
        id: i64,
        jwks_uri: Option<String>,
        jwks: Option<String>,
    ) -> laravel::Result<Client> {
        self.passport.set_client_jwks(id, jwks_uri, jwks).await
    }

    /// Set a client's front/back-channel logout URIs and its
    /// post-logout redirect URIs.
    pub async fn set_logout_uris(
        &self,
        id: i64,
        frontchannel_logout_uri: Option<String>,
        backchannel_logout_uri: Option<String>,
        post_logout_redirect_uris: Vec<String>,
    ) -> laravel::Result<Client> {
        self.passport
            .set_client_logout_uris(
                id,
                frontchannel_logout_uri,
                backchannel_logout_uri,
                post_logout_redirect_uris,
            )
            .await
    }

    /// Set a client's sector identifier URI (pairwise subjects).
    pub async fn set_sector_identifier(
        &self,
        id: i64,
        sector_identifier_uri: String,
    ) -> laravel::Result<Client> {
        self.passport
            .set_client_sector_identifier(id, sector_identifier_uri)
            .await
    }

    /// Whether PKCE is required for this client.
    pub fn pkce_required_for(&self, client: &Client) -> bool {
        self.passport.pkce_required_for(client)
    }

    /// When this client's authentication lockout ends (Unix
    /// seconds), or `None` when it is not locked out. The token
    /// endpoint never reveals this; it is for operators.
    pub async fn auth_locked_until(&self, id: i64) -> Result<Option<i64>, PassportError> {
        self.passport.client_auth_locked_until(id).await
    }

    /// End this client's authentication lockout now and clear its
    /// failure counter. Returns whether a lockout row existed.
    /// Audited as `client_auth_unlocked`.
    pub async fn unlock_auth(&self, id: i64) -> laravel::Result<bool> {
        self.passport.unlock_client_auth(id).await
    }
}

#[allow(deprecated)]
impl Tokens<'_> {
    /// Issue a personal access token for a user.
    pub async fn personal_access(
        &self,
        user_id: i64,
        client_id: i64,
        name: &str,
        scopes: &[String],
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .personal_access_token(user_id, client_id, name, scopes)
            .await
    }

    /// Issue a personal access token, optionally DPoP-bound.
    pub async fn personal_access_with_dpop(
        &self,
        user_id: i64,
        client_id: i64,
        name: &str,
        scopes: &[String],
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .personal_access_token_with_dpop(user_id, client_id, name, scopes, dpop)
            .await
    }

    /// Validate an access token; `None` when it is unknown,
    /// revoked, or expired.
    pub async fn validate(&self, token: &str) -> laravel::Result<Option<AccessToken>> {
        self.passport.validate_token(token).await
    }

    /// Validate an access token for one resource indicator.
    pub async fn validate_for_resource(
        &self,
        token: &str,
        resource: &str,
    ) -> laravel::Result<Option<AccessToken>> {
        self.passport
            .validate_token_for_resource(token, resource)
            .await
    }

    /// Introspect a token (RFC 7662).
    pub async fn introspect(&self, token: &str) -> laravel::Result<Introspection> {
        self.passport.introspect(token).await
    }

    /// Revoke an access token (and its refresh tokens).
    pub async fn revoke(&self, token: &str) -> laravel::Result<bool> {
        self.passport.revoke_token(token).await
    }

    /// Revoke a refresh token.
    pub async fn revoke_refresh(&self, token: &str) -> laravel::Result<bool> {
        self.passport.revoke_refresh_token(token).await
    }

    /// Revoke an access token only when it belongs to `client_id`.
    pub async fn revoke_for_client(&self, token: &str, client_id: i64) -> laravel::Result<bool> {
        self.passport
            .revoke_token_for_client(token, client_id)
            .await
    }

    /// Revoke a refresh token only when it belongs to `client_id`.
    pub async fn revoke_refresh_for_client(
        &self,
        token: &str,
        client_id: i64,
    ) -> laravel::Result<bool> {
        self.passport
            .revoke_refresh_token_for_client(token, client_id)
            .await
    }

    /// Revoke every token in a family.
    pub async fn revoke_family(&self, family_id: &str) -> laravel::Result<u64> {
        self.passport.revoke_family(family_id).await
    }

    /// Mint a real token for a user, for tests (`acting_as`).
    pub async fn acting_as(&self, user_id: i64, scopes: &[String]) -> laravel::Result<String> {
        self.passport.acting_as(user_id, scopes).await
    }

    /// Issue a single-use DPoP nonce (RFC 9449).
    pub async fn issue_dpop_nonce(&self) -> Result<String, PassportError> {
        self.passport.issue_dpop_nonce().await
    }

    /// Validate a DPoP proof (RFC 9449).
    pub async fn validate_dpop_proof(
        &self,
        proof: &str,
        method: &str,
        url: &str,
        expected_ath: Option<&str>,
    ) -> Result<DpopProof, PassportError> {
        self.passport
            .validate_dpop_proof(proof, method, url, expected_ath)
            .await
    }
}

#[allow(deprecated)]
impl Grants<'_> {
    /// Create an authorization code for a user and client.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_auth_code(
        &self,
        user_id: i64,
        client_id: i64,
        scopes: &[String],
        redirect_uri: Option<String>,
        code_challenge: Option<String>,
        code_challenge_method: Option<String>,
    ) -> laravel::Result<String> {
        self.passport
            .create_auth_code(
                user_id,
                client_id,
                scopes,
                redirect_uri,
                code_challenge,
                code_challenge_method,
            )
            .await
    }

    /// Create an authorization code with OIDC/DPoP/RAR options.
    #[allow(clippy::too_many_arguments)]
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
        self.passport
            .create_auth_code_with_options(
                user_id,
                client_id,
                scopes,
                redirect_uri,
                code_challenge,
                code_challenge_method,
                options,
            )
            .await
    }

    /// Exchange an authorization code for a token pair.
    pub async fn exchange_code(
        &self,
        code: &str,
        client: &Client,
        redirect_uri: Option<&str>,
        code_verifier: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .exchange_code(code, client, redirect_uri, code_verifier)
            .await
    }

    /// Exchange an authorization code, optionally DPoP-bound.
    pub async fn exchange_code_with_dpop(
        &self,
        code: &str,
        client: &Client,
        redirect_uri: Option<&str>,
        code_verifier: Option<&str>,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .exchange_code_with_dpop(code, client, redirect_uri, code_verifier, dpop)
            .await
    }

    /// The client-credentials grant.
    pub async fn client_credentials(
        &self,
        client: &Client,
        scopes: &[String],
    ) -> Result<TokenPair, PassportError> {
        self.passport.client_credentials(client, scopes).await
    }

    /// The client-credentials grant, optionally DPoP-bound.
    pub async fn client_credentials_with_dpop(
        &self,
        client: &Client,
        scopes: &[String],
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .client_credentials_with_dpop(client, scopes, dpop)
            .await
    }

    /// The client-credentials grant with rich authorization
    /// details and a resource indicator.
    pub async fn client_credentials_with_dpop_and_details(
        &self,
        client: &Client,
        scopes: &[String],
        dpop: Option<&DpopProof>,
        authorization_details: Option<&str>,
        resource: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .client_credentials_with_dpop_and_details(
                client,
                scopes,
                dpop,
                authorization_details,
                resource,
            )
            .await
    }

    /// The refresh-token grant (rotates the pair).
    pub async fn refresh(
        &self,
        refresh_token: &str,
        client: &Client,
    ) -> Result<TokenPair, PassportError> {
        self.passport.refresh(refresh_token, client).await
    }

    /// The refresh-token grant with an optional DPoP proof.
    pub async fn refresh_with_dpop(
        &self,
        refresh_token: &str,
        client: &Client,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .refresh_with_dpop(refresh_token, client, dpop)
            .await
    }

    /// The refresh-token grant with DPoP, rich authorization
    /// details, and a resource indicator.
    pub async fn refresh_with_dpop_and_details(
        &self,
        refresh_token: &str,
        client: &Client,
        dpop: Option<&DpopProof>,
        authorization_details: Option<&str>,
        resource: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .refresh_with_dpop_and_details(
                refresh_token,
                client,
                dpop,
                authorization_details,
                resource,
            )
            .await
    }

    /// Start the device flow (RFC 8628) for a client.
    pub async fn request_device_code(
        &self,
        client: &Client,
        scopes: &[String],
    ) -> Result<DeviceCodeResponse, PassportError> {
        self.passport.request_device_code(client, scopes).await
    }

    /// Approve or deny a device user code.
    pub async fn approve_device_code(
        &self,
        user_code: &str,
        user_id: i64,
        approve: bool,
    ) -> Result<DeviceApproval, PassportError> {
        self.passport
            .approve_device_code(user_code, user_id, approve)
            .await
    }

    /// Poll a device code for its token pair.
    pub async fn poll_device_code(
        &self,
        device_code: &str,
        client: &Client,
    ) -> Result<TokenPair, PassportError> {
        self.passport.poll_device_code(device_code, client).await
    }

    /// Poll a device code with rich authorization details and a
    /// resource indicator.
    pub async fn poll_device_code_with_options(
        &self,
        device_code: &str,
        client: &Client,
        authorization_details: Option<&str>,
        resource: Option<&str>,
    ) -> Result<TokenPair, PassportError> {
        self.passport
            .poll_device_code_with_options(device_code, client, authorization_details, resource)
            .await
    }

    /// Push an authorization request (RFC 9126 PAR).
    pub async fn push_authorization_request(
        &self,
        client: &Client,
        response_type: Option<&str>,
        params: ParParams,
    ) -> Result<ParResponse, PassportError> {
        self.passport
            .push_authorization_request(client, response_type, params)
            .await
    }

    /// Resolve a pushed authorization request by its
    /// `request_uri` (single-use).
    pub async fn resolve_par_request(
        &self,
        request_uri: &str,
    ) -> Result<Option<ParParams>, PassportError> {
        self.passport.resolve_par_request(request_uri).await
    }

    /// Token exchange (RFC 8693).
    #[allow(clippy::too_many_arguments)]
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
        self.passport
            .exchange_token(
                subject_token,
                subject_token_type,
                actor_token,
                actor_token_type,
                requested_token_type,
                scopes,
                resources,
                client,
                dpop,
            )
            .await
    }

    /// Start a CIBA backchannel authentication request.
    #[allow(clippy::too_many_arguments)]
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
        self.passport
            .create_ciba_request(
                client,
                scopes,
                login_hint,
                binding_message,
                user_code,
                client_notification_token,
                client_notification_endpoint,
                requested_expiry,
            )
            .await
    }

    /// Poll a CIBA request for its token pair.
    pub async fn poll_ciba(
        &self,
        auth_req_id: &str,
        client: &Client,
        dpop: Option<&DpopProof>,
    ) -> Result<TokenPair, PassportError> {
        self.passport.poll_ciba(auth_req_id, client, dpop).await
    }
}

#[allow(deprecated)]
impl Users<'_> {
    /// Revoke every token that acts for a user.
    pub async fn revoke_all_tokens(&self, user_id: i64) -> laravel::Result<u64> {
        self.passport.revoke_all_for_user(user_id).await
    }

    /// A user's live tokens, for a settings page.
    pub async fn list_tokens(&self, user_id: i64) -> laravel::Result<Vec<UserTokenSummary>> {
        self.passport.list_user_tokens(user_id).await
    }

    /// Revoke one of a user's tokens by id.
    pub async fn revoke_token(&self, user_id: i64, token_id: &str) -> laravel::Result<bool> {
        self.passport.revoke_user_token(user_id, token_id).await
    }

    /// The clients a user has authorized.
    pub async fn list_authorized_clients(
        &self,
        user_id: i64,
    ) -> laravel::Result<Vec<AuthorizedClientSummary>> {
        self.passport.list_authorized_clients(user_id).await
    }

    /// Revoke a user's authorization of one client (its tokens
    /// and remembered consent).
    pub async fn revoke_authorized_app(
        &self,
        user_id: i64,
        client_id: i64,
    ) -> laravel::Result<u64> {
        self.passport
            .revoke_authorized_app(user_id, client_id)
            .await
    }

    /// Revoke a user's tokens for one client.
    pub async fn revoke_tokens_for_client(
        &self,
        user_id: i64,
        client_id: i64,
    ) -> laravel::Result<u64> {
        self.passport
            .revoke_tokens_for_user_client(user_id, client_id)
            .await
    }

    /// Remember a user's consent for a client and scopes.
    pub async fn grant_consent(
        &self,
        user_id: i64,
        client_id: i64,
        scopes: &[String],
    ) -> laravel::Result<()> {
        self.passport
            .grant_consent(user_id, client_id, scopes)
            .await
    }

    /// The scopes a user has already consented to for a client.
    pub async fn remembered_consent(
        &self,
        user_id: i64,
        client_id: i64,
    ) -> laravel::Result<Vec<String>> {
        self.passport.remembered_consent(user_id, client_id).await
    }

    /// Forget a user's remembered consent for a client.
    pub async fn revoke_consent(&self, user_id: i64, client_id: i64) -> laravel::Result<()> {
        self.passport.revoke_consent(user_id, client_id).await
    }

    /// The `sub` for a user as seen by a client (public or
    /// pairwise, per config).
    pub fn subject_for(&self, user_id: i64, client: &Client) -> String {
        self.passport.subject_for(user_id, client)
    }

    /// A signed back-channel logout token for a client and user.
    pub fn backchannel_logout_token(
        &self,
        client_id: i64,
        user_id: i64,
        sid: Option<&str>,
    ) -> Result<String, PassportError> {
        self.passport
            .backchannel_logout_token(client_id, user_id, sid)
    }
}

#[allow(deprecated)]
impl Admin<'_> {
    /// Whether the admin API is enabled (flag on and token set).
    pub fn is_enabled(&self) -> bool {
        self.passport.admin_api_enabled()
    }

    /// Whether `bearer` is the configured admin token.
    pub fn token_valid(&self, bearer: Option<&str>) -> bool {
        self.passport.admin_token_valid(bearer)
    }

    /// Aggregate counts for the admin API.
    pub async fn stats(&self) -> laravel::Result<serde_json::Value> {
        self.passport.admin_stats().await
    }

    /// Access tokens for the admin API, paginated.
    pub async fn tokens(
        &self,
        client_id: Option<i64>,
        user_id: Option<i64>,
        limit: u64,
        offset: u64,
    ) -> laravel::Result<Vec<serde_json::Value>> {
        self.passport
            .admin_tokens(client_id, user_id, limit, offset)
            .await
    }

    /// Every client, paginated.
    pub async fn clients(&self, limit: u64, offset: u64) -> laravel::Result<Vec<Client>> {
        self.passport.admin_clients(limit, offset).await
    }

    /// Delete expired codes and tokens (and stale lockout
    /// counters). Returns how many rows were removed.
    pub async fn purge_expired(&self) -> laravel::Result<u64> {
        self.passport.purge_expired().await
    }
}

#[allow(deprecated)]
impl Audit<'_> {
    /// Record one audit event.
    pub async fn record(
        &self,
        event: &str,
        client_id: Option<i64>,
        user_id: Option<i64>,
        ip: Option<&str>,
        details: serde_json::Value,
    ) {
        self.passport
            .record_audit(event, client_id, user_id, ip, details)
            .await
    }

    /// The audit events matching `filter`, newest first.
    pub async fn list(&self, filter: AuditFilter, limit: u64) -> laravel::Result<Vec<AuditEvent>> {
        self.passport.list_audit_events(filter, limit).await
    }

    /// The audit events matching `filter`, paginated.
    pub async fn list_paged(
        &self,
        filter: AuditFilter,
        limit: u64,
        offset: u64,
    ) -> laravel::Result<Vec<AuditEvent>> {
        self.passport
            .list_audit_events_paged(filter, limit, offset)
            .await
    }
}

#[allow(deprecated)]
impl SigningKeys<'_> {
    /// Add a signing key and make it current; returns its `kid`.
    pub fn add(&self, private_pem: &str) -> Result<String, PassportError> {
        self.passport.add_signing_key(private_pem)
    }

    /// Retire a signing key by `kid`.
    pub fn retire(&self, kid: &str) -> Result<bool, PassportError> {
        self.passport.retire_signing_key(kid)
    }

    /// The current signing key's `kid`.
    pub fn current_kid(&self) -> Result<String, PassportError> {
        self.passport.current_signing_kid()
    }

    /// How many signing/verification keys are loaded.
    pub fn count(&self) -> Result<usize, PassportError> {
        self.passport.signing_key_count()
    }
}

#[allow(deprecated)]
impl Registration<'_> {
    /// Whether dynamic registration requires a bearer token.
    pub fn requires_token(&self) -> bool {
        self.passport.registration_requires_token()
    }

    /// Whether `bearer` is the configured registration token.
    pub fn token_valid(&self, bearer: Option<&str>) -> bool {
        self.passport.registration_token_valid(bearer)
    }

    /// Register a client dynamically (RFC 7591).
    pub async fn register(
        &self,
        params: ClientRegistration,
    ) -> laravel::Result<DynamicRegistration> {
        self.passport.register_client(params).await
    }

    /// The client a registration access token belongs to.
    pub async fn client_for_token(&self, token: &str) -> laravel::Result<Option<Client>> {
        self.passport.client_for_registration_token(token).await
    }

    /// Update a dynamically registered client (RFC 7592).
    pub async fn update(
        &self,
        id: i64,
        name: Option<String>,
        redirect_uris: Option<Vec<String>>,
        token_endpoint_auth_method: Option<String>,
    ) -> laravel::Result<Client> {
        self.passport
            .update_registered_client(id, name, redirect_uris, token_endpoint_auth_method)
            .await
    }

    /// Update a dynamically registered client, with grant,
    /// response-type, and scope lists.
    #[allow(clippy::too_many_arguments)]
    pub async fn update_with_options(
        &self,
        id: i64,
        name: Option<String>,
        redirect_uris: Option<Vec<String>>,
        token_endpoint_auth_method: Option<String>,
        grant_types: Option<Vec<String>>,
        response_types: Option<Vec<String>>,
        scope: Option<Vec<String>>,
    ) -> laravel::Result<Client> {
        self.passport
            .update_registered_client_with_options(
                id,
                name,
                redirect_uris,
                token_endpoint_auth_method,
                grant_types,
                response_types,
                scope,
            )
            .await
    }

    /// Delete a dynamically registered client.
    pub async fn delete(&self, id: i64) -> laravel::Result<()> {
        self.passport.delete_registered_client(id).await
    }
}
