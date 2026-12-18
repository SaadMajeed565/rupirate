use std::marker::PhantomData;

use laravel::auth::{Authenticatable, RequestGuard};
use laravel::context;
use laravel::http::middleware::TokenMismatch;
use laravel::http::{Method, Request};
use laravel::model::Model;
use serde::de::DeserializeOwned;
use subtle::ConstantTimeEq;

use crate::events::TokenAuthenticated;
use crate::sanctum::{id_from_string, id_string, SANCTUM_TOKEN_ID_KEY};
use crate::Sanctum;

/// Authenticate requests with a personal access token, or with a
/// first-party session (SPA mode), or with a test's `acting_as`.
///
/// The guard tries, in order:
///
/// 1. **`acting_as`**: a test called `Sanctum::acting_as(user,
///    abilities)`. The user is loaded and a transient token with
///    those abilities is stashed, so `current_token()` and the
///    abilities middleware work. Only when the acting-as type
///    matches this guard's user type.
/// 2. **Session (SPA)**: only when the request comes from a
///    first-party frontend (`Sanctum::from_frontend`, i.e. its
///    `Referer` or `Origin` matches a stateful domain). The
///    session user is loaded through the framework's session
///    guard, and a transient token with `["*"]` is stashed, so
///    `current_token()` returns a token and `tokenCan` is always
///    true — upstream Laravel's `TransientToken`. A request from
///    anywhere else never consults the session, so a third-party
///    site cannot ride a logged-in user's session. A
///    state-changing session request (anything but GET, HEAD, or
///    OPTIONS) must also pass a CSRF check: the `Sec-Fetch-Site:
///    same-origin` header, or a token matching the session's CSRF
///    token in the `X-CSRF-TOKEN` header (plain) or the
///    `X-XSRF-TOKEN` header (the encrypted XSRF-TOKEN cookie
///    value). A failed CSRF check is a `403` with an
///    `X-CSRF-Error: token-mismatch` header, exactly like the
///    framework's own `PreventRequestForgery` middleware.
/// 3. **Bearer token**: the request's `Authorization: Bearer
///    {id}|{secret}` token is looked up (or the token a
///    retrieval callback returns), its secret is checked against
///    the stored hash, and the owning user is loaded — but only
///    when the token belongs to this guard's user type
///    (`tokenable_type` must equal the model's type name), so a
///    token minted for one user model can never authenticate as
///    another model with the same id. The token's id is stashed in
///    the context (`sanctum_token_id`) so the abilities middleware
///    and handlers can reload it. A token-authentication callback,
///    if registered, may refuse a valid token. A successful bearer
///    authentication fires the [`TokenAuthenticated`] event.
///
/// Register the guard as a service, then use it on API routes:
///
/// ```no_run
/// # use laravel::Application;
/// # use laravel::auth::{Authenticatable, Authenticate, Authenticated, RememberToken};
/// # use laravel::hash::PasswordHash;
/// # use laravel::model::model;
/// # use laravel::time::Timestamp;
/// # use rupirate_sanctum::SanctumGuard;
/// # #[model]
/// # #[derive(Authenticatable)]
/// # pub struct User {
/// #     pub id: i64,
/// #     pub email: String,
/// #     #[serde(skip)]
/// #     pub password: PasswordHash,
/// #     #[serde(skip)]
/// #     pub remember_token: Option<RememberToken>,
/// #     pub created_at: Timestamp,
/// #     pub updated_at: Timestamp,
/// # }
/// # async fn show(user: Authenticated<User>) -> String {
/// #     user.0.email.clone()
/// # }
/// Application::configure()
///     .with_services(|services| {
///         services.singleton(|_| async move {
///             Ok(SanctumGuard::<User>::new())
///         });
///     })
///     .with_routing(|routing, _| {
///         routing.api(|route| {
///             route
///                 .middleware(Authenticate::via::<SanctumGuard<User>>())
///                 .group(|route| {
///                     route.get("/me", show);
///                 });
///         });
///     });
/// ```
///
/// For SPA mode, attach
/// [`EnsureFrontendRequestsAreStateful`](crate::EnsureFrontendRequestsAreStateful)
/// before the guard on the API routes, so the session is started
/// for first-party requests, and set `SANCTUM_STATEFUL_DOMAINS`
/// to the SPA's origin. See the README's SPA section.
///
/// The guard loads the user with the model's own `find`, so it works
/// for any model user. Users stored some other way can build their own
/// guard on [`Sanctum::find_token`].
pub struct SanctumGuard<U> {
    _user: PhantomData<fn() -> U>,
}

impl<U> SanctumGuard<U> {
    pub fn new() -> Self {
        Self { _user: PhantomData }
    }
}

impl<U> Default for SanctumGuard<U> {
    fn default() -> Self {
        Self::new()
    }
}

impl<U> RequestGuard for SanctumGuard<U>
where
    U: Model + Authenticatable<Id = U::Key>,
    U::Key: DeserializeOwned,
{
    type User = U;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<U>> {
        let sanctum = laravel::resolve::<Sanctum>().await?;

        // 1. A test acting as a user. The type must match this
        // guard's user type, exactly like a bearer token's.
        if let Some(acting) = sanctum.acting_as_state() {
            if acting.tokenable_type == std::any::type_name::<U>() {
                Sanctum::stash_transient_token(
                    &acting.tokenable_type,
                    &acting.tokenable_id,
                    &acting.abilities,
                );
                let id = id_from_string::<U::Key>(&acting.tokenable_id)?;
                return laravel::model::__query::<U>().find(id).await;
            }
            log::debug!(
                "sanctum: acting as {} presented to a {} guard",
                acting.tokenable_type,
                std::any::type_name::<U>()
            );
        }

        // 2. A first-party session (SPA mode). Only when the request
        // comes from a stateful domain — a third-party request never
        // consults the session. `request.user` fails (Err) when no
        // session guard authenticates this user type, or when no
        // session is started; that is not an error, it just means
        // "no session user", so fall through to the bearer token.
        if sanctum.from_frontend(request) {
            if let Ok(Some(user)) = request.user::<U>().await {
                if is_state_changing(request) {
                    verify_csrf(request)?;
                }
                Sanctum::stash_transient_token(
                    std::any::type_name::<U>(),
                    &id_string(&user.auth_id()),
                    &["*".to_owned()],
                );
                return Ok(Some(user));
            }
        }

        // 3. A bearer token, from the `Authorization` header or from
        // the retrieval callback.
        let plain_text_token = match sanctum.token_retrieval_callback() {
            Some(callback) => {
                callback(request).or_else(|| request.bearer_token().map(str::to_owned))
            }
            None => request.bearer_token().map(str::to_owned),
        };
        let Some(plain_text_token) = plain_text_token else {
            return Ok(None);
        };
        let Some(token) = sanctum.find_token(&plain_text_token).await? else {
            return Ok(None);
        };
        // The token belongs to exactly one user type. A token minted
        // for another model must not authenticate this one, even when
        // the two models share the id space (both tables start at 1).
        // The check runs before the token id is stashed in the context
        // and before the id is parsed, so a cross-type token also
        // cannot 500 the request through a key-type mismatch.
        let type_ok = token.tokenable_type == std::any::type_name::<U>();
        // The authentication callback may refuse a valid token, but
        // it cannot admit one that failed Sanctum's checks.
        if let Some(callback) = sanctum.token_authentication_callback() {
            let valid = type_ok && !token.is_expired();
            if !callback(&token, valid) {
                log::debug!(
                    "sanctum: token {} refused by the authentication callback",
                    token.id
                );
                return Ok(None);
            }
        }
        if !type_ok {
            log::warn!(
                "sanctum: token {} belongs to {}, presented to a {} guard",
                token.id,
                token.tokenable_type,
                std::any::type_name::<U>()
            );
            return Ok(None);
        }
        context::add(SANCTUM_TOKEN_ID_KEY, token.id);
        // A listener that fails does not fail the request: the event
        // is informational, and authentication already succeeded.
        if let Err(error) = laravel::event::dispatch(TokenAuthenticated {
            token: token.clone(),
        })
        .await
        {
            log::warn!("sanctum: TokenAuthenticated dispatch failed: {error}");
        }
        let id = id_from_string::<U::Key>(&token.tokenable_id)?;
        // `find` is a generated inherent method on each model, so generic
        // code goes through the query builder — the same `__query` the
        // framework's own `model::Users` provider uses.
        laravel::model::__query::<U>().find(id).await
    }
}

/// Decrypt the `X-XSRF-TOKEN` header (the encrypted XSRF-TOKEN
/// cookie value, as JavaScript sends it). The cookie value
/// decrypts to `{hmac}|{token}`: a name-bound HMAC prefix, then
/// the session token. The prefix is stripped (everything up to
/// the first `|`); when there is no `|` the whole value is the
/// token. The framework's name check is not replicated here: the
/// result is compared against the session token, so only the
/// XSRF-TOKEN cookie's value — whose tail is the session token —
/// can pass. A value encrypted for another cookie decrypts to
/// that cookie's data, which is not the session token.
fn decrypt_xsrf_token(encrypted: &str, request: &Request) -> Option<String> {
    let decrypted = match request.encrypter() {
        Ok(encrypter) => encrypter.decrypt_string(encrypted).ok()?,
        Err(_) => return None,
    };
    match decrypted.split_once('|') {
        Some((_, token)) => Some(token.to_owned()),
        None => Some(decrypted),
    }
}

/// Whether the request changes state: anything but GET, HEAD, or
/// OPTIONS. Only those requests need a CSRF check.
fn is_state_changing(request: &Request) -> bool {
    !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    )
}

/// Check a session-authenticated request's CSRF token. The
/// `Sec-Fetch-Site: same-origin` header vouches for the request
/// (the browser only sends it for same-origin fetches), so it
/// passes. Otherwise the token must match the session's CSRF token,
/// in constant time, from the `X-CSRF-TOKEN` header (the plain
/// token) or the `X-XSRF-TOKEN` header (the encrypted XSRF-TOKEN
/// cookie value, decrypted first). A missing or wrong token
/// returns the framework's `TokenMismatch` error: a `403` whose
/// response carries an `X-CSRF-Error: token-mismatch` header, so
/// clients can tell it apart from an authorization `403`. The
/// `_token` form field is not read: the framework's
/// request input is not public to this crate, so form clients send
/// the token in a header.
fn verify_csrf(request: &Request) -> laravel::Result<()> {
    if request
        .header("sec-fetch-site")
        .is_some_and(|site| site.eq_ignore_ascii_case("same-origin"))
    {
        return Ok(());
    }
    let session_token = match request.session() {
        Ok(session) => session.token(),
        Err(_) => String::new(),
    };
    if session_token.is_empty() {
        return Err(TokenMismatch.into());
    }
    // An empty header counts as no token, like the framework's own
    // check, so it does not block the X-XSRF-TOKEN fallback.
    let mut presented: Option<String> = request
        .header("x-csrf-token")
        .filter(|token| !token.is_empty())
        .map(str::to_owned);
    if presented.is_none() {
        if let Some(encrypted) = request.header("x-xsrf-token") {
            presented = decrypt_xsrf_token(encrypted, request);
        }
    }
    let Some(presented) = presented else {
        return Err(TokenMismatch.into());
    };
    let matches = presented
        .as_bytes()
        .ct_eq(session_token.as_bytes())
        .unwrap_u8()
        == 1;
    if matches {
        Ok(())
    } else {
        Err(TokenMismatch.into())
    }
}
