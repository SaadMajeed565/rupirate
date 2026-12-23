//! The `Sanctum` service: personal access tokens, SPA cookie auth,
//! and test helpers.
//!
//! A token's plaintext is `{id}|{secret}`. Only the SHA-256 hash of
//! the secret is stored, so a leaked database never reveals a usable
//! token, and the plaintext is shown exactly once, when the token is
//! created. The secret is the configured prefix, 40 random
//! characters, and an 8-character crc32b checksum (upstream Laravel
//! format), so a truncated or mistyped token is recognisable.
//!
//! The guard ([`crate::SanctumGuard`]) authenticates in three ways,
//! in order: a test's `acting_as`, a first-party session (SPA mode,
//! when the request comes from a stateful domain), then the bearer
//! token. The abilities middleware ([`crate::CheckAbilities`]) and
//! handlers read the current token through
//! [`Sanctum::current_token`], which returns the transient token for
//! session-authenticated requests.

use std::sync::{Arc, RwLock};

use rand::distr::Alphanumeric;
use rand::Rng;
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use laravel::auth::Authenticatable;
use laravel::context;
use laravel::http::Request;
use laravel::model::{create, update};
use laravel::time::{Span, Timestamp};

use crate::config::SanctumConfig;
use crate::crc::crc32b_hex;
use crate::models::PersonalAccessToken;

/// The context key the current token's id is stored under. `0` means
/// a transient token (a session-authenticated request, or a test's
/// `acting_as`); database ids start at 1.
pub const SANCTUM_TOKEN_ID_KEY: &str = "sanctum_token_id";

/// The context key the transient token's data is stored under, when
/// the current token is transient (id `0`).
pub const SANCTUM_TRANSIENT_TOKEN_KEY: &str = "sanctum_transient_token";

/// A callback that finds the token in a request, instead of the
/// `Authorization: Bearer` header. Upstream Laravel's
/// `Sanctum::getAccessTokenFromRequestUsing`. Return `None` to fall
/// back to the bearer header.
pub type TokenRetrievalCallback = dyn Fn(&Request) -> Option<String> + Send + Sync;

/// A callback that decides whether a token authenticates, after
/// Sanctum's own checks. Upstream Laravel's
/// `Sanctum::authenticateAccessTokensUsing`. It receives the token
/// and whether the token passed Sanctum's own checks (known id,
/// matching secret, right user type, not expired). Returning `false`
/// refuses a valid token; returning `true` cannot admit an invalid
/// one — a token that failed Sanctum's checks never authenticates,
/// whatever the callback says.
pub type TokenAuthenticationCallback = dyn Fn(&PersonalAccessToken, bool) -> bool + Send + Sync;

/// The token as created: the row, plus the plaintext shown once.
pub struct NewAccessToken {
    /// The stored token row.
    pub token: PersonalAccessToken,
    /// The plaintext token (`{id}|{secret}`) — show it now; it cannot
    /// be recovered later.
    pub plain_text_token: String,
}

/// The user a test is acting as, stored on the service until
/// [`Sanctum::stop_acting_as`]. Only the type, the id, and the
/// abilities are kept — the guard loads the user itself, so a test
/// that deletes the user mid-test gets a guest, not a stale user.
#[derive(Clone, Debug)]
pub(crate) struct ActingAs {
    pub(crate) tokenable_type: String,
    pub(crate) tokenable_id: String,
    pub(crate) abilities: Vec<String>,
}

/// A transient token's data, as stashed in the request context.
/// A `PersonalAccessToken` row cannot be stashed directly: the
/// `#[model]` macro derives `Serialize` but not `Deserialize`, so
/// the context (which round-trips values through JSON) cannot read
/// it back. The row is rebuilt from these fields instead.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct TransientTokenData {
    tokenable_type: String,
    tokenable_id: String,
    abilities: Vec<String>,
}

/// The sanctum service, registered as a singleton by the provider.
pub struct Sanctum {
    config: SanctumConfig,
    acting_as: RwLock<Option<ActingAs>>,
    token_retrieval_callback: RwLock<Option<Arc<TokenRetrievalCallback>>>,
    token_authentication_callback: RwLock<Option<Arc<TokenAuthenticationCallback>>>,
}

impl Sanctum {
    pub fn new(config: SanctumConfig) -> Self {
        Self {
            config,
            acting_as: RwLock::new(None),
            token_retrieval_callback: RwLock::new(None),
            token_authentication_callback: RwLock::new(None),
        }
    }

    /// The package's configuration.
    pub fn config(&self) -> &SanctumConfig {
        &self.config
    }

    /// The current request's token id, from the context, if the guard
    /// authenticated one. `0` means a transient token (a
    /// session-authenticated request, or a test's `acting_as`).
    pub fn current_token_id() -> Option<i64> {
        context::get::<i64>(SANCTUM_TOKEN_ID_KEY)
    }

    /// The current request's token, from the context, if the guard
    /// authenticated one. Expiry is re-checked on every call: the guard
    /// validated it at auth time, but the token may have expired since,
    /// and a caller must never be handed a dead token. A transient
    /// token (id `0`) is rebuilt from the data the guard stashed; it
    /// never expires.
    pub async fn current_token(&self) -> laravel::Result<Option<PersonalAccessToken>> {
        match Self::current_token_id() {
            Some(0) => Ok(
                context::get::<TransientTokenData>(SANCTUM_TRANSIENT_TOKEN_KEY).map(|data| {
                    PersonalAccessToken::transient(
                        &data.tokenable_type,
                        &data.tokenable_id,
                        &data.abilities,
                    )
                }),
            ),
            Some(id) => {
                let token = PersonalAccessToken::find(id).await?;
                Ok(token.filter(|token| !token.is_expired()))
            }
            None => Ok(None),
        }
    }

    /// Stash a transient token for the current request: id `0` plus
    /// the data [`current_token`](Self::current_token) rebuilds the
    /// row from. Called by the guard for session-authenticated
    /// requests and for `acting_as`.
    pub(crate) fn stash_transient_token(
        tokenable_type: &str,
        tokenable_id: &str,
        abilities: &[String],
    ) {
        context::add(SANCTUM_TOKEN_ID_KEY, 0i64);
        context::add(
            SANCTUM_TRANSIENT_TOKEN_KEY,
            TransientTokenData {
                tokenable_type: tokenable_type.to_owned(),
                tokenable_id: tokenable_id.to_owned(),
                abilities: abilities.to_vec(),
            },
        );
    }

    /// Authenticate as `user` with `abilities`, without issuing a
    /// real token. Upstream Laravel's `Sanctum::actingAs`. For
    /// feature tests only: the next requests the test makes are
    /// authenticated as this user, with a transient token carrying
    /// these abilities, so `current_token()` and the abilities
    /// middleware work. The state lives on this service (one per
    /// application), so it lasts until the test calls
    /// [`stop_acting_as`](Self::stop_acting_as) or the application
    /// is dropped. It never touches the database and never issues a
    /// token that could leak into production — but only tests should
    /// call it: production code that calls it authenticates every
    /// later request as that user.
    pub fn acting_as<U: Authenticatable>(&self, user: &U, abilities: &[&str]) {
        let acting = ActingAs {
            tokenable_type: std::any::type_name::<U>().to_owned(),
            tokenable_id: id_string(&user.auth_id()),
            abilities: abilities
                .iter()
                .map(|ability| ability.to_string())
                .collect(),
        };
        *self
            .acting_as
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(acting);
        log::debug!(
            "sanctum: acting as {} id {}",
            std::any::type_name::<U>(),
            id_string(&user.auth_id())
        );
    }

    /// Stop acting as a user (see [`acting_as`](Self::acting_as)).
    /// Requests after this are guests again, unless they carry a
    /// bearer token or a session.
    pub fn stop_acting_as(&self) {
        *self
            .acting_as
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// The user the service is acting as, if any. Read by the guard.
    pub(crate) fn acting_as_state(&self) -> Option<ActingAs> {
        self.acting_as
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Register a callback that finds the token in a request,
    /// instead of the `Authorization: Bearer` header. Upstream
    /// Laravel's `Sanctum::getAccessTokenFromRequestUsing`. The
    /// callback receives the request and returns the plaintext
    /// token (`{id}|{secret}`), or `None` to fall back to the bearer
    /// header. Use it when tokens arrive somewhere else — a cookie,
    /// a query parameter, a custom header — but never accept a token
    /// from a place an attacker can set without the user knowing,
    /// such as a query parameter on a GET that a browser follows.
    pub fn set_token_retrieval_callback<F>(&self, callback: F)
    where
        F: Fn(&Request) -> Option<String> + Send + Sync + 'static,
    {
        *self
            .token_retrieval_callback
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(callback));
    }

    /// Register the token-retrieval callback while building the
    /// service by hand (`Sanctum::new(config)
    /// .with_token_retrieval_callback(...)`). For a
    /// provider-constructed service use
    /// [`set_token_retrieval_callback`](Self::set_token_retrieval_callback)
    /// instead.
    pub fn with_token_retrieval_callback<F>(self, callback: F) -> Self
    where
        F: Fn(&Request) -> Option<String> + Send + Sync + 'static,
    {
        self.set_token_retrieval_callback(callback);
        self
    }

    /// The registered token-retrieval callback, if any. Read by the
    /// guard.
    pub(crate) fn token_retrieval_callback(&self) -> Option<Arc<TokenRetrievalCallback>> {
        self.token_retrieval_callback
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Register a callback that decides whether a token
    /// authenticates, after Sanctum's own checks. Upstream Laravel's
    /// `Sanctum::authenticateAccessTokensUsing`. See
    /// [`TokenAuthenticationCallback`] for what the callback may and
    /// may not do.
    pub fn set_token_authentication_callback<F>(&self, callback: F)
    where
        F: Fn(&PersonalAccessToken, bool) -> bool + Send + Sync + 'static,
    {
        *self
            .token_authentication_callback
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(callback));
    }

    /// Register the token-authentication callback while building the
    /// service by hand. For a provider-constructed service use
    /// [`set_token_authentication_callback`](Self::set_token_authentication_callback)
    /// instead.
    pub fn with_token_authentication_callback<F>(self, callback: F) -> Self
    where
        F: Fn(&PersonalAccessToken, bool) -> bool + Send + Sync + 'static,
    {
        self.set_token_authentication_callback(callback);
        self
    }

    /// The registered token-authentication callback, if any. Read by
    /// the guard.
    pub(crate) fn token_authentication_callback(&self) -> Option<Arc<TokenAuthenticationCallback>> {
        self.token_authentication_callback
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Whether the request comes from a first-party frontend: its
    /// `Origin` header, else its `Referer` header, names a host
    /// matching one of the configured stateful domains. Only the
    /// header's authority (`host` or `host:port`) is matched,
    /// against the domain as a glob (`*` matches any run of
    /// characters, so `*.example.com` covers every subdomain).
    /// The path, query, fragment, and userinfo never take part:
    /// they are text an attacker controls on their own page, so
    /// matching them would let `https://evil.com/.example.com/`
    /// claim a wildcard domain. `Origin` wins over `Referer` when
    /// both are present, because the browser sets `Origin` from
    /// the page's real origin while a referer can be shaped by
    /// the page's URL. The placeholder
    /// `__SANCTUM_CURRENT_REQUEST_HOST__` in a stateful domain is
    /// replaced by the request's own host before matching. No
    /// header, or no match, means the request is not from a
    /// frontend: the guard must not consult the session for it, or
    /// a third-party site could ride a logged-in user's session.
    pub fn from_frontend(&self, request: &Request) -> bool {
        let Some(header) = request
            .header("origin")
            .or_else(|| request.header("referer"))
        else {
            return false;
        };
        let Some(authority) = authority_of(header) else {
            return false;
        };
        let host = authority_of(&Self::current_request_host(request)).unwrap_or_default();
        self.config.stateful_domains.iter().any(|domain| {
            let domain = domain.replace("__SANCTUM_CURRENT_REQUEST_HOST__", &host);
            stateful_domain_matches(&domain, header, &authority)
        })
    }

    /// The request's host (its `Host` header), as upstream Laravel's
    /// `Sanctum::currentRequestHost`. Used for the
    /// `__SANCTUM_CURRENT_REQUEST_HOST__` placeholder in stateful
    /// domains.
    pub fn current_request_host(request: &Request) -> String {
        request.host()
    }

    /// The application's own URL with its port, as upstream Laravel's
    /// `Sanctum::currentApplicationUrlWithPort`. Built from the
    /// `APP_URL` config: a URL without a port gets `:80` for `http`
    /// and `:443` for `https`. Empty when the application does not
    /// set `APP_URL`.
    pub fn current_application_url_with_port(&self) -> String {
        let url = self.config.app_url.trim().trim_end_matches('/');
        if url.is_empty() {
            return String::new();
        }
        let (scheme, rest) = match url.split_once("://") {
            Some((scheme, rest)) => (scheme, rest),
            None => ("http", url),
        };
        let host = rest.split('/').next().unwrap_or(rest);
        if host.contains(':') {
            return url.to_owned();
        }
        let port = if scheme.eq_ignore_ascii_case("https") {
            443
        } else {
            80
        };
        format!("{scheme}://{host}:{port}")
    }

    /// Create a token for a user. `abilities` are names like `["read",
    /// "write"]`, or `["*"]` for every ability. `expires_at` overrides
    /// the configured `SANCTUM_EXPIRATION` (minutes); `None` means the
    /// configured default, or no expiry when that is `0`.
    ///
    /// Inputs are validated: the name is capped at 255 characters,
    /// at most 100 abilities, each at most 255 characters and never
    /// empty. Abilities are stored verbatim — exact, case-sensitive
    /// strings, so `"read"`, `"Read"` and `"read "` are three different
    /// abilities. Never pass user input through as abilities.
    pub async fn create_token<U: Authenticatable>(
        &self,
        user: &U,
        name: &str,
        abilities: &[&str],
        expires_at: Option<Timestamp>,
    ) -> laravel::Result<NewAccessToken> {
        validate_token_inputs(name, abilities)?;
        let secret = generate_secret(&self.config.token_prefix);
        let expires_at = match expires_at {
            Some(at) => Some(at),
            None if self.config.expiration_minutes > 0 => {
                Some(expiry_from_now(self.config.expiration_minutes)?)
            }
            None => None,
        };
        // Transaction-wrapped: a lost-connection retry hitting
        // the unique token hash would error while the row stays
        // live and the plaintext is never returned.
        let token = laravel::db::transaction(async |_tx| {
            create!(PersonalAccessToken {
                tokenable_type: std::any::type_name::<U>().to_owned(),
                tokenable_id: id_string(&user.auth_id()),
                name: name.to_owned(),
                token: hash_secret(&secret),
                abilities: serde_json::to_string(abilities)?,
                last_used_at: None,
                expires_at,
            })
            .await
        })
        .await?;
        log::info!(
            "sanctum: token {} created for {} id {} (name {:?})",
            token.id,
            std::any::type_name::<U>(),
            token.tokenable_id,
            name
        );
        Ok(NewAccessToken {
            plain_text_token: format!("{}|{}", token.id, secret),
            token,
        })
    }

    /// Find the token a plaintext token names, or `None` when the id is
    /// unknown, the secret does not match, or the token has expired.
    /// A found token's `last_used_at` is refreshed (best effort — a
    /// failed refresh never rejects a valid token), unless the
    /// `refresh_last_used_at` config is off. Failures are logged
    /// (warn) with the token id and the reason — never the secret —
    /// so a leaked token being probed is detectable; successes log at
    /// debug so normal traffic stays quiet.
    pub async fn find_token(
        &self,
        plain_text_token: &str,
    ) -> laravel::Result<Option<PersonalAccessToken>> {
        // A real token is `{id}|{secret}` — a few digits, a `|`, and
        // the secret (a prefix, 40 random characters, and an
        // 8-character checksum). Anything longer cannot be one of
        // ours, so it is rejected before the hash (and before the
        // database lookup) instead of hashing an unbounded attacker
        // string. The cap grows with the configured prefix, so a
        // long prefix never rejects a token the application issued.
        let max_len = MAX_PLAIN_TEXT_TOKEN_LEN + self.config.token_prefix.len();
        if plain_text_token.len() > max_len {
            log::debug!("sanctum: bearer token over {max_len} chars rejected");
            return Ok(None);
        }
        let Some((id, secret)) = plain_text_token.split_once('|') else {
            return Ok(None);
        };
        let Ok(id) = id.parse::<i64>() else {
            return Ok(None);
        };
        let Some(mut token) = PersonalAccessToken::find(id).await? else {
            // Spend the same hash a wrong secret spends, so the
            // response time does not say whether the id exists.
            let _ = verify_hash(DUMMY_TOKEN_HASH, secret);
            log::warn!("sanctum: authentication failed for unknown token id {id}");
            return Ok(None);
        };
        if !verify_hash(&token.token, secret) {
            log::warn!("sanctum: authentication failed for token {id} (wrong secret)");
            return Ok(None);
        }
        if token.is_expired() {
            log::warn!("sanctum: authentication failed for token {id} (expired)");
            return Ok(None);
        }
        if self.config.refresh_last_used_at {
            let _ = update!(token {
                last_used_at: Timestamp::now()
            })
            .await;
        }
        log::debug!("sanctum: token {id} authenticated");
        Ok(Some(token))
    }

    /// Revoke one token. A transient token is a no-op: nothing is
    /// stored, so there is nothing to delete, and revoking it must
    /// not touch the database (a transient token has id `0`, and
    /// deleting id `0` would be a no-op anyway — the explicit check
    /// keeps the intent visible).
    pub async fn revoke(&self, token: PersonalAccessToken) -> laravel::Result<()> {
        if token.is_transient() {
            log::debug!("sanctum: transient token cannot be revoked (nothing is stored)");
            return Ok(());
        }
        let id = token.id;
        token.delete().await?;
        log::info!("sanctum: token {id} revoked");
        Ok(())
    }

    /// Revoke every token belonging to a user. Returns how many were revoked.
    pub async fn revoke_all_for<U: Authenticatable>(&self, user: &U) -> laravel::Result<u64> {
        let count = PersonalAccessToken::query()
            .filter(
                PersonalAccessToken::tokenable_type.eq(std::any::type_name::<U>().to_owned())
                    & PersonalAccessToken::tokenable_id.eq(id_string(&user.auth_id())),
            )
            .delete()
            .await?;
        log::info!(
            "sanctum: revoked {count} token(s) for {} id {}",
            std::any::type_name::<U>(),
            id_string(&user.auth_id())
        );
        Ok(count)
    }

    /// Every token belonging to a user, oldest first. The rows carry
    /// only the stored hash, never the plaintext, so they are safe to
    /// show to the user — this is how an operator finds the leaked
    /// token to revoke, instead of nuking all of the user's tokens.
    pub async fn list_tokens_for<U: Authenticatable>(
        &self,
        user: &U,
    ) -> laravel::Result<Vec<PersonalAccessToken>> {
        PersonalAccessToken::query()
            .filter(
                PersonalAccessToken::tokenable_type.eq(std::any::type_name::<U>().to_owned())
                    & PersonalAccessToken::tokenable_id.eq(id_string(&user.auth_id())),
            )
            .order_by(PersonalAccessToken::id.asc())
            .get()
            .await
    }

    /// Revoke one of a user's tokens by id. Scoped to the user, so it
    /// cannot touch another user's token. Returns whether a token was
    /// revoked.
    pub async fn revoke_for_user<U: Authenticatable>(
        &self,
        user: &U,
        token_id: i64,
    ) -> laravel::Result<bool> {
        let deleted = PersonalAccessToken::query()
            .filter(
                PersonalAccessToken::id.eq(token_id)
                    & PersonalAccessToken::tokenable_type.eq(std::any::type_name::<U>().to_owned())
                    & PersonalAccessToken::tokenable_id.eq(id_string(&user.auth_id())),
            )
            .delete()
            .await?;
        if deleted > 0 {
            log::info!(
                "sanctum: token {token_id} revoked for {} id {}",
                std::any::type_name::<U>(),
                id_string(&user.auth_id())
            );
        }
        Ok(deleted > 0)
    }

    /// Revoke every token stored under a given type name and id — the
    /// escape hatch for tokens orphaned by a user-model move (the
    /// stored type name no longer matches the model's current path)
    /// or by a deleted user. Prefer `revoke_all_for` when the user
    /// object still exists.
    pub async fn revoke_all_for_type(
        &self,
        tokenable_type: &str,
        tokenable_id: &str,
    ) -> laravel::Result<u64> {
        let count = PersonalAccessToken::query()
            .filter(
                PersonalAccessToken::tokenable_type.eq(tokenable_type.to_owned())
                    & PersonalAccessToken::tokenable_id.eq(tokenable_id.to_owned()),
            )
            .delete()
            .await?;
        log::info!("sanctum: revoked {count} token(s) for {tokenable_type} id {tokenable_id}");
        Ok(count)
    }

    /// Delete every expired token. Returns how many were deleted.
    pub async fn prune_expired(&self) -> laravel::Result<u64> {
        let pruned = PersonalAccessToken::query()
            .filter(PersonalAccessToken::expires_at.lt(Timestamp::now()))
            .delete()
            .await?;
        log::info!("sanctum: pruned {pruned} expired token(s)");
        Ok(pruned)
    }

    /// Delete tokens that expired more than `hours` ago, and, when
    /// the configured `expiration_minutes` is set, tokens created
    /// more than `expiration_minutes + hours * 60` minutes ago (a
    /// token whose expiry was never set still ages out this way).
    /// Upstream Laravel's `sanctum:prune-expired --hours=N`
    /// (default 24). Returns how many were deleted.
    pub async fn prune_expired_older_than(&self, hours: u64) -> laravel::Result<u64> {
        let cutoff = hours_ago(hours)?;
        let mut pruned = PersonalAccessToken::query()
            .filter(PersonalAccessToken::expires_at.lt(cutoff))
            .delete()
            .await?;
        if self.config.expiration_minutes > 0 {
            let total_minutes = self
                .config
                .expiration_minutes
                .checked_add(hours.checked_mul(60).ok_or_else(|| {
                    laravel::Error::msg("sanctum:prune-expired --hours is too large")
                })?)
                .ok_or_else(|| laravel::Error::msg("sanctum:prune-expired --hours is too large"))?;
            let created_cutoff = minutes_ago(total_minutes)?;
            pruned += PersonalAccessToken::query()
                .filter(PersonalAccessToken::created_at.lt(created_cutoff))
                .delete()
                .await?;
        }
        log::info!("sanctum: pruned {pruned} token(s) expired for more than {hours} hour(s)");
        Ok(pruned)
    }
}

/// A token secret: the configured prefix, 40 random alphanumeric
/// characters, and an 8-character crc32b checksum of the two, in
/// upstream Laravel's format. The checksum is not a secret and is
/// not verified on lookup — it only helps a human spot a truncated
/// or mistyped token.
fn generate_secret(prefix: &str) -> String {
    let random: String = rand::rng()
        .sample_iter(&Alphanumeric)
        .take(40)
        .map(char::from)
        .collect();
    let base = format!("{prefix}{random}");
    format!("{base}{}", crc32b_hex(&base))
}

/// The SHA-256 hex of a token secret — what the database stores.
fn hash_secret(secret: &str) -> String {
    let digest = Sha256::digest(secret.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether `secret` hashes to the stored hash, in constant time.
fn verify_hash(stored: &str, secret: &str) -> bool {
    stored
        .as_bytes()
        .ct_eq(hash_secret(secret).as_bytes())
        .unwrap_u8()
        == 1
}

/// Tag for a string id whose plain form would be ambiguous: one
/// that itself parses as JSON (`"victim"` with the quotes, `42`,
/// `true`, `[1]`) or that starts with the tag. Such ids are
/// stored as the tag plus their JSON encoding, so the stored
/// form round-trips to exactly the same string and can never
/// collide with another user's id. The control character cannot
/// appear in a plain id a database would hand back unchanged
/// from the old encoding without being this tag.
const TAGGED_STRING_ID_PREFIX: &str = "\u{1}json:";

/// Serialize a user id for storage: a plain string for ordinary
/// string ids (so existing rows and the Laravel-shaped column
/// keep their meaning), JSON for non-string ids, and the tagged
/// JSON form for string ids whose plain form would parse as
/// JSON — `"victim"` (quotes included) must not store, or read
/// back, as the different user `victim`.
pub(crate) fn id_string<Id: Serialize>(id: &Id) -> String {
    match serde_json::to_value(id) {
        Ok(serde_json::Value::String(id)) => {
            if id.starts_with(TAGGED_STRING_ID_PREFIX)
                || serde_json::from_str::<serde_json::Value>(&id).is_ok()
            {
                format!("{TAGGED_STRING_ID_PREFIX}{}", serde_json::Value::String(id))
            } else {
                id
            }
        }
        Ok(id) => id.to_string(),
        Err(_) => String::new(),
    }
}

/// Parse an id back from [`id_string`]. A tagged value is JSON.
/// Anything else is first read as the literal string it is —
/// legacy rows stored string ids raw, so a legacy `"victim"`
/// (quotes included) is that quoted user, never `victim` — and
/// only when the target type cannot be a string (a numeric key)
/// is the value read as JSON, which is how legacy numeric ids
/// (`42`) still parse.
pub(crate) fn id_from_string<Id: DeserializeOwned>(value: &str) -> laravel::Result<Id> {
    if let Some(json) = value.strip_prefix(TAGGED_STRING_ID_PREFIX) {
        return Ok(serde_json::from_str(json)?);
    }
    match serde_json::from_value::<Id>(serde_json::Value::String(value.to_owned())) {
        Ok(id) => Ok(id),
        Err(_) => Ok(serde_json::from_str(value)?),
    }
}

/// The authority (`host` or `host:port`, lowercased, IPv6 brackets
/// removed, port normalized) of an `Origin`/`Referer` header value
/// or a bare host. `None` for anything a browser would not send as
/// an origin: a non-HTTP scheme, userinfo, a percent-encoded or
/// backslashed authority, a bad port, or an overlong value. The
/// path, query, and fragment are discarded unread.
fn authority_of(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 2048 {
        return None;
    }
    if value
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let rest = match value.split_once("://") {
        Some((scheme, rest)) => {
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return None;
            }
            rest
        }
        None => value,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Userinfo (`https://app.example@evil.com/`) means the host is
    // the part after the `@`; a serialized origin never carries
    // it, so refuse the value instead of guessing.
    if authority.is_empty() || authority.contains('@') || authority.contains('%') {
        return None;
    }
    normalize_authority(authority)
}

/// The scheme of a header value or configured domain, when it
/// carries one: `Some("https")` for `https://…`, `None` for a
/// bare host. Only http/https count; anything else is refused
/// by [`authority_of`] before matching.
fn scheme_of(value: &str) -> Option<String> {
    let (scheme, _) = value.trim().split_once("://")?;
    if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
        Some(scheme.to_ascii_lowercase())
    } else {
        None
    }
}

/// Whether one configured stateful `domain` matches a request
/// whose `Origin`/`Referer` is `header` (authority already
/// extracted). A domain configured WITH a scheme
/// (`https://app.example.com`) matches only that scheme: an
/// `http://` origin must not ride a session the operator
/// scoped to https. A schemeless domain keeps matching both,
/// as upstream Sanctum's host-only list does.
fn stateful_domain_matches(domain: &str, header: &str, authority: &str) -> bool {
    match domain_authority(domain) {
        Some((scheme, pattern)) => {
            scheme.is_none_or(|scheme| scheme_of(header).as_deref() == Some(&scheme))
                && glob_matches(&pattern, authority)
        }
        None => false,
    }
}

/// A configured stateful domain as a matchable authority pattern:
/// the same normalization as [`authority_of`], with `*` allowed in
/// the host part for wildcard domains. The configured scheme, if
/// any, travels with the pattern so it is not discarded.
fn domain_authority(domain: &str) -> Option<(Option<String>, String)> {
    let domain = domain.trim();
    if domain.is_empty() || domain.len() > 320 {
        return None;
    }
    if !domain.contains('*') {
        return authority_of(domain).map(|authority| (scheme_of(domain), authority));
    }
    if domain
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\' || c == '@' || c == '%')
    {
        return None;
    }
    let rest = match domain.split_once("://") {
        Some((scheme, rest)) => {
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return None;
            }
            rest
        }
        None => domain,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty()
        || !authority.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '*' | ':' | '[' | ']')
        })
    {
        return None;
    }
    Some((scheme_of(domain), authority.to_ascii_lowercase()))
}

/// Normalize one authority: lowercase host, one trailing dot
/// removed, IPv6 brackets removed, and a port that is digits in
/// range or absent.
fn normalize_authority(authority: &str) -> Option<String> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        match after.strip_prefix(':') {
            Some(port) => (host, Some(port)),
            None if after.is_empty() => (host, None),
            None => return None,
        }
    } else if authority.matches(':').count() == 1 {
        let (host, port) = authority.split_once(':')?;
        (host, Some(port))
    } else {
        // No colon (a plain host) or several (a bare IPv6 literal
        // such as the default `::1` stateful domain).
        (authority, None)
    };
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    if host.is_empty()
        || host.len() > 253
        || host.starts_with('.')
        || host.contains("..")
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | ':'))
    {
        return None;
    }
    match port {
        None => Some(host),
        Some(port) => {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let port: u32 = port.parse().ok()?;
            if port == 0 || port > 65_535 {
                return None;
            }
            Some(format!("{host}:{port}"))
        }
    }
}

/// Whether `pattern` matches `value`, where `*` matches any run of
/// characters (including empty and `/`) and every other character
/// matches literally. Used for stateful-domain globs
/// (`{domain}/*`, and `*.example.com` for subdomains).
fn glob_matches(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (mut p, mut v) = (0usize, 0usize);
    let (mut star_p, mut star_v) = (None, 0usize);
    while v < value.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star_p = Some(p);
            star_v = v;
            p += 1;
        } else if p < pattern.len() && pattern[p] == value[v] {
            p += 1;
            v += 1;
        } else if let Some(sp) = star_p {
            p = sp + 1;
            star_v += 1;
            v = star_v;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

/// Limits for `create_token` inputs. Names and abilities are stored
/// verbatim, so these caps keep a programming error from writing an
/// unbounded row.
const MAX_TOKEN_NAME_LEN: usize = 255;
const MAX_ABILITIES: usize = 100;
const MAX_ABILITY_LEN: usize = 255;

/// The longest bearer token `find_token` will hash, before the
/// configured prefix is added. A real token is `{id}|{secret}` —
/// a few digits, a `|`, and the secret (40 random characters plus
/// an 8-character checksum).
const MAX_PLAIN_TEXT_TOKEN_LEN: usize = 256;

/// The SHA-256 hex of a fixed non-secret, verified against when a
/// presented token id is unknown so that path costs the same hash
/// as a wrong secret.
const DUMMY_TOKEN_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn validate_token_inputs(name: &str, abilities: &[&str]) -> laravel::Result<()> {
    if name.len() > MAX_TOKEN_NAME_LEN {
        return Err(laravel::Error::msg(format!(
            "token name is too long ({} chars, max {MAX_TOKEN_NAME_LEN})",
            name.len()
        )));
    }
    if abilities.len() > MAX_ABILITIES {
        return Err(laravel::Error::msg(format!(
            "too many abilities ({} given, max {MAX_ABILITIES})",
            abilities.len()
        )));
    }
    for ability in abilities {
        if ability.is_empty() {
            return Err(laravel::Error::msg("abilities must not be empty strings"));
        }
        if ability.len() > MAX_ABILITY_LEN {
            return Err(laravel::Error::msg(format!(
                "ability is too long ({} chars, max {MAX_ABILITY_LEN})",
                ability.len()
            )));
        }
    }
    Ok(())
}

/// `now + minutes`, or an error when the result is out of range.
/// The `u64` config value is converted checked (a cast would wrap
/// negative past `i64::MAX`), the span is built checked (`Span::
/// minutes` panics outside ±10,518,456,960), and the addition is
/// checked too (jiff panics on overflow) — so an absurd
/// `SANCTUM_EXPIRATION` fails the call with a clear error, never a
/// 500.
fn expiry_from_now(minutes: u64) -> laravel::Result<Timestamp> {
    let minutes = i64::try_from(minutes)
        .map_err(|_| laravel::Error::msg("SANCTUM_EXPIRATION is too large"))?;
    let span = Span::new()
        .try_minutes(minutes)
        .map_err(|_| laravel::Error::msg("SANCTUM_EXPIRATION is too large"))?;
    Timestamp::now()
        .checked_add(span)
        .map_err(|_| laravel::Error::msg("SANCTUM_EXPIRATION is too large"))
}

/// `now - minutes`, checked the same way as
/// [`expiry_from_now`].
fn minutes_ago(minutes: u64) -> laravel::Result<Timestamp> {
    let minutes = i64::try_from(minutes)
        .map_err(|_| laravel::Error::msg("the requested time is too large"))?;
    let span = Span::new()
        .try_minutes(minutes)
        .map_err(|_| laravel::Error::msg("the requested time is too large"))?;
    Timestamp::now()
        .checked_sub(span)
        .map_err(|_| laravel::Error::msg("the requested time is too large"))
}

/// `now - hours`, checked the same way as [`expiry_from_now`].
fn hours_ago(hours: u64) -> laravel::Result<Timestamp> {
    let minutes = hours
        .checked_mul(60)
        .ok_or_else(|| laravel::Error::msg("the requested time is too large"))?;
    minutes_ago(minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_is_prefix_plus_40_random_plus_checksum() {
        let secret = generate_secret("");
        assert_eq!(secret.len(), 48, "40 random + 8 checksum");
        assert!(secret.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(secret, generate_secret(""), "secrets are random");
        // The last 8 characters are the crc32b of the first 40.
        assert_eq!(&secret[40..], crc32b_hex(&secret[..40]));
    }

    #[test]
    fn secret_with_prefix() {
        let secret = generate_secret("sk_live_");
        assert!(secret.starts_with("sk_live_"));
        assert_eq!(secret.len(), "sk_live_".len() + 48);
        let base = &secret[..secret.len() - 8];
        assert_eq!(&secret[secret.len() - 8..], crc32b_hex(base));
    }

    #[test]
    fn hash_and_verify_round_trip() {
        let hash = hash_secret("correct horse battery staple");
        assert_eq!(hash.len(), 64);
        assert!(verify_hash(&hash, "correct horse battery staple"));
        assert!(!verify_hash(&hash, "wrong"));
        assert!(!verify_hash(&hash, ""));
        assert!(!verify_hash("short", "correct horse battery staple"));
    }

    #[test]
    fn id_string_round_trip() {
        assert_eq!(id_string(&42i64), "42");
        assert_eq!(id_string(&"abc".to_owned()), "abc");
        assert_eq!(id_from_string::<i64>("42").unwrap(), 42);
        assert_eq!(id_from_string::<String>("abc").unwrap(), "abc");
        // a string id that looks numeric stays a string
        assert_eq!(id_from_string::<String>("42").unwrap(), "42");
    }

    #[test]
    fn quoted_string_id_is_not_the_unquoted_user() {
        // SECURITY: the user whose id is `"victim"` (quotes
        // included) used to store raw and read back through JSON
        // parsing as the different user `victim`.
        let quoted = "\"victim\"".to_owned();
        let stored = id_string(&quoted);
        assert_ne!(stored, id_string(&"victim".to_owned()));
        assert_eq!(id_from_string::<String>(&stored).unwrap(), quoted);
        // A legacy raw row for the quoted user also reads back
        // as the quoted user, never as `victim`.
        assert_eq!(id_from_string::<String>("\"victim\"").unwrap(), quoted);
        // Other JSON-shaped string ids round-trip and stay
        // distinct from the non-string values they resemble.
        for id in ["42", "true", "null", "[1]", "{\"a\":1}", "\u{1}json:\"x\""] {
            let stored = id_string(&id.to_owned());
            assert_eq!(id_from_string::<String>(&stored).unwrap(), id, "{id}");
        }
        assert_ne!(id_string(&"42".to_owned()), id_string(&42i64));
        assert_eq!(
            id_from_string::<String>(&id_string(&"42".to_owned())).unwrap(),
            "42"
        );
    }

    #[test]
    fn authority_of_reads_only_the_host() {
        assert_eq!(
            authority_of("https://app.example.com/dashboard").as_deref(),
            Some("app.example.com")
        );
        assert_eq!(
            authority_of("http://localhost:3000").as_deref(),
            Some("localhost:3000")
        );
        assert_eq!(
            authority_of("https://APP.Example.COM.:0443/x").as_deref(),
            Some("app.example.com:443")
        );
        assert_eq!(
            authority_of("http://[::1]:8000/").as_deref(),
            Some("::1:8000")
        );
        assert_eq!(authority_of("::1").as_deref(), Some("::1"));
        // Attacker-shaped values never yield the claimed host.
        for bad in [
            "https://evil.com/.example.com/",
            "https://app.example.com@evil.com/",
            "https://app.example.com:443@evil.com/",
            "javascript://app.example.com/",
            "https://app.example.com:99999/",
            "https://app.example.com:abc/",
            "https:///app.example.com/",
            "null",
            "",
        ] {
            assert_ne!(
                authority_of(bad).as_deref(),
                Some("app.example.com"),
                "{bad}"
            );
        }
        assert_eq!(
            authority_of("https://evil.com/.example.com/").as_deref(),
            Some("evil.com")
        );
        assert!(authority_of("https://app.example.com@evil.com/").is_none());
        assert!(authority_of(&format!("https://{}.example.com/", "a".repeat(3000))).is_none());
    }

    #[test]
    fn glob_matches_basics() {
        assert!(glob_matches("localhost:3000/*", "localhost:3000/"));
        assert!(glob_matches("localhost:3000/*", "localhost:3000/dashboard"));
        assert!(glob_matches("*.example.com/*", "app.example.com/"));
        assert!(glob_matches("*.example.com/*", "a.b.example.com/x/y"));
        assert!(!glob_matches("localhost:3000/*", "evil.example/"));
        assert!(!glob_matches("localhost:3000/*", "localhost:3001/"));
        assert!(!glob_matches("app.example/*", "app.example.evil.com/"));
        assert!(glob_matches("app.example/*", "app.example/"));
        assert!(!glob_matches("app.example/*", "other.example/"));
    }

    #[test]
    fn stateful_domain_scheme_is_enforced_when_configured() {
        // SECURITY: `https://app.example.com` used to match an
        // `http://` Origin because the scheme was discarded.
        assert!(stateful_domain_matches(
            "https://app.example.com",
            "https://app.example.com",
            "app.example.com"
        ));
        assert!(!stateful_domain_matches(
            "https://app.example.com",
            "http://app.example.com",
            "app.example.com"
        ));
        assert!(!stateful_domain_matches(
            "https://*.example.com",
            "http://app.example.com",
            "app.example.com"
        ));
        assert!(stateful_domain_matches(
            "https://*.example.com",
            "https://app.example.com",
            "app.example.com"
        ));
        // Schemeless config keeps matching both schemes.
        assert!(stateful_domain_matches(
            "app.example.com",
            "http://app.example.com",
            "app.example.com"
        ));
        assert!(stateful_domain_matches(
            "app.example.com",
            "https://app.example.com",
            "app.example.com"
        ));
    }

    #[test]
    fn application_url_with_port() {
        let config = SanctumConfig {
            expiration_minutes: 0,
            refresh_last_used_at: true,
            stateful_domains: vec![],
            token_prefix: String::new(),
            routes: true,
            prefix: "sanctum".to_owned(),
            app_url: "https://app.example".to_owned(),
        };
        assert_eq!(
            Sanctum::new(config).current_application_url_with_port(),
            "https://app.example:443"
        );
        let config = SanctumConfig {
            expiration_minutes: 0,
            refresh_last_used_at: true,
            stateful_domains: vec![],
            token_prefix: String::new(),
            routes: true,
            prefix: "sanctum".to_owned(),
            app_url: "http://localhost:8000".to_owned(),
        };
        assert_eq!(
            Sanctum::new(config).current_application_url_with_port(),
            "http://localhost:8000"
        );
        let config = SanctumConfig {
            expiration_minutes: 0,
            refresh_last_used_at: true,
            stateful_domains: vec![],
            token_prefix: String::new(),
            routes: true,
            prefix: "sanctum".to_owned(),
            app_url: String::new(),
        };
        assert_eq!(Sanctum::new(config).current_application_url_with_port(), "");
    }
}
