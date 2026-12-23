//! The HTTP layer: the authorization page, the token endpoint, token
//! revocation, and token introspection (RFC 6749, RFC 7009, RFC 7662).

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use laravel::container::Inject;
use laravel::http::{IntoResponse, Json, Redirect, Request, Response, StatusCode};
use laravel::session::Session;
use laravel::validation::Valid;
use laravel::view::{data, view};
use serde_json::json;

use crate::client_auth::CLIENT_ASSERTION_TYPE;
use crate::passport::{split_scopes, Passport, PassportError};

/// What the session guard stores for a signed-in user: their ID, as
/// whatever the app's user model uses for IDs.
#[derive(serde::Deserialize)]
struct AuthSession {
    id: serde_json::Value,
}

/// The signed-in user's ID, when the session guard has one.
///
/// The guard stores the logged-in user under `_auth.web` as
/// `{ id, fingerprint }`. Test requests seed it with
/// `.with_session(json!({ "_auth.web": { "id": 1, "fingerprint": "test" } }))`.
///
/// This only *reads* the session. The `Authenticate` middleware the
/// provider attaches to the authorize routes is what *validates* it
/// (including the fingerprint) — a password change invalidates the
/// session before these handlers ever run (R-H3).
fn current_user_id(session: &Session) -> Option<i64> {
    let stored = session.get::<AuthSession>("_auth.web")?;
    match stored.id {
        serde_json::Value::Number(number) => number.as_i64(),
        serde_json::Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

/// The authorization request the user is answering, as the GET
/// rendered it. Stashed in the session when the consent screen is
/// shown, and read back (and cleared) by the POST — so the POST's
/// hidden fields cannot change which client, redirect, scopes, or
/// PKCE challenge the user actually approved (A-M6). Only the
/// `decision` comes from the POST.
#[derive(serde::Serialize, serde::Deserialize)]
struct AuthorizeRequest {
    client_id: i64,
    redirect_uri: String,
    scope: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    state: Option<String>,
    /// The OIDC `nonce`, when the authorize request supplied one.
    nonce: Option<String>,
    /// The `prompt` parameter, when the authorize request supplied
    /// one (`none`, `login`, `consent`, `select_account`).
    #[serde(default)]
    prompt: Option<String>,
    /// The `max_age` parameter, in seconds.
    #[serde(default)]
    max_age: Option<i64>,
    /// The `acr_values` parameter, space-delimited.
    #[serde(default)]
    acr_values: Option<String>,
    /// The `response_mode` parameter (`query`, `fragment`,
    /// `form_post`, `jwt`, `query.jwt`, `form_post.jwt`,
    /// `fragment.jwt`).
    #[serde(default)]
    response_mode: Option<String>,
    /// The DPoP key thumbprint the code is bound to (RFC 9449 §10).
    #[serde(default)]
    dpop_jkt: Option<String>,
    /// The rich authorization details (RFC 9396), as JSON text.
    #[serde(default)]
    authorization_details: Option<String>,
    /// The resource indicators (RFC 8707), space-delimited.
    #[serde(default)]
    resource: Option<String>,
    /// The OIDC session state (OIDC Session Management §2), for
    /// the `check_session` iframe: `hex(SHA-256(client_id + " " +
    /// origin + " " + opbs))`, where `opbs` is the browser-state
    /// value stored in the session. The RP computes the same value
    /// from the `session_state` this response returns — this server
    /// omits the RP salt from the formula, so the value the RP
    /// computes and the value the iframe computes agree.
    #[serde(default)]
    session_state: Option<String>,
}

/// The session key for the pending authorization request.
const AUTHORIZE_REQUEST_KEY: &str = "passport.authorize_request";

/// Percent-encode a value for a query string.
fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Append `params` to a URL's query string. A `#` fragment, if the URL
/// has one, stays at the end — parameters appended after it would
/// never reach the server (A-L6).
fn append_query(url: &str, params: &[(&str, &str)]) -> String {
    let query = params
        .iter()
        .map(|(key, value)| format!("{}={}", url_encode(key), url_encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    if query.is_empty() {
        return url.to_owned();
    }
    match url.split_once('#') {
        Some((before, fragment)) => {
            let separator = if before.contains('?') { '&' } else { '?' };
            format!("{before}{separator}{query}#{fragment}")
        }
        None => {
            let separator = if url.contains('?') { '&' } else { '?' };
            format!("{url}{separator}{query}")
        }
    }
}

/// Escape a value for an HTML attribute.
fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// An auto-submitting form POST response (the `form_post` response
/// mode, RFC 6749 §4.1.3 / OIDC Core §3.1.2.5): the browser posts
/// `fields` to `redirect_uri` at once. The values are HTML-escaped.
fn form_post_response(redirect_uri: &str, fields: &[(&str, &str)]) -> Response {
    let inputs = fields
        .iter()
        .map(|(name, value)| {
            format!(
                "<input type=\"hidden\" name=\"{}\" value=\"{}\">",
                html_escape(name),
                html_escape(value)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    laravel::axum::response::Html(format!(
        "<!doctype html><html><head><title>Redirecting</title></head><body onload=\"document.forms[0].submit()\"><form method=\"post\" action=\"{}\">\n{inputs}\n<noscript><button type=\"submit\">Continue</button></noscript></form></body></html>",
        html_escape(redirect_uri)
    ))
    .into_response()
}

/// Redirect to a redirect URI with an OAuth error (and the client's
/// `state`, when it gave one, so the client can match the error to
/// the request — A-L5). The `iss` parameter (RFC 9207) names the
/// issuer, so a client talking to two issuers can tell which one
/// answered — a mix-up attack's tell.
fn error_redirect(redirect_uri: &str, error: &str, state: Option<&str>, iss: &str) -> Response {
    let mut params = vec![("error", error), ("iss", iss)];
    if let Some(state) = state.filter(|state| !state.is_empty()) {
        params.push(("state", state));
    }
    Redirect::to(append_query(redirect_uri, &params)).into_response()
}

/// An OAuth error as JSON, with the right status (RFC 6749 §5.2).
/// A storage error's detail is logged server-side and answered with
/// a fixed description — the framework/DB error text must never
/// reach an unauthenticated caller (R-M2).
fn oauth_error(error: &PassportError) -> Response {
    let (status, code) = error.oauth_error();
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
    let description = match error {
        PassportError::Storage(detail) => {
            log::error!("passport: storage error: {detail}");
            "the server couldn't complete the request".to_string()
        }
        other => other.to_string(),
    };
    (
        status,
        Json(json!({
            "error": code,
            "error_description": description,
        })),
    )
        .into_response()
}

fn oauth_error_code(status: u16, code: &str, description: &str) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
    (
        status,
        Json(json!({
            "error": code,
            "error_description": description,
        })),
    )
        .into_response()
}

/// Add the headers RFC 6749 §5.1 requires on token responses: a
/// bearer token must never sit in a cache (R-M6).
fn no_store(response: Response) -> Response {
    response
        .with_header("cache-control", "no-store")
        .with_header("pragma", "no-cache")
}

/// A 401 for a missing or invalid bearer token (RFC 6750 §3): the
/// `WWW-Authenticate` header carries the `invalid_token` error, so
/// the client knows the token was the problem — a bare 401 leaves
/// it guessing which scheme to use. The DPoP 401 already sets its
/// own `WWW-Authenticate: DPoP` header (see `userinfo`); this one
/// is for the bearer paths.
fn bearer_unauthorized(description: &str) -> Response {
    no_store(
        oauth_error_code(401, "invalid_token", description).with_header(
            "www-authenticate",
            format!("Bearer error=\"invalid_token\", error_description=\"{description}\""),
        ),
    )
}

/// The authorization request's query string.
#[laravel::query]
pub struct AuthorizeQuery {
    /// The client asking for access.
    pub client_id: Option<i64>,
    /// Where to send the user back.
    pub redirect_uri: Option<String>,
    /// Must be `code`.
    pub response_type: Option<String>,
    /// The scopes the client is asking for, space-delimited.
    pub scope: Option<String>,
    /// Opaque value the client wants echoed back.
    pub state: Option<String>,
    /// The PKCE challenge.
    pub code_challenge: Option<String>,
    /// The PKCE challenge method (`S256` or `plain`).
    pub code_challenge_method: Option<String>,
    /// The OIDC `nonce`, echoed back in the ID token.
    pub nonce: Option<String>,
    /// A pushed authorization request (RFC 9126): when given, the
    /// other parameters come from the stored request, not the query
    /// string.
    pub request_uri: Option<String>,
    /// A JWT-secured authorization request (RFC 9101).
    pub request: Option<String>,
    /// The OIDC `prompt` parameter.
    pub prompt: Option<String>,
    /// The OIDC `max_age` parameter, in seconds.
    pub max_age: Option<i64>,
    /// The OIDC `acr_values` parameter.
    pub acr_values: Option<String>,
    /// The authorization response mode (JARM: `jwt`, `query.jwt`,
    /// `form_post.jwt`, `fragment.jwt`).
    pub response_mode: Option<String>,
    /// The DPoP key thumbprint the code is bound to (RFC 9449 §10).
    pub dpop_jkt: Option<String>,
    /// The rich authorization details (RFC 9396), as a JSON array.
    pub authorization_details: Option<String>,
    /// The resource indicators (RFC 8707), repeatable in the query
    /// string; only the first value is read here (see `resource`
    /// handling in `authorize_get`).
    pub resource: Option<String>,
}

/// The key of the session value that records when the user
/// authenticated, for `max_age` (OIDC Core §3.1.2.1). Set on the
/// first authorize request in a session: the session itself was
/// created at sign-in, so the first authorize step is the best
/// available approximation of the authentication time.
const AUTH_TIME_KEY: &str = "passport.auth_time";

/// Read a string claim from a JSON object.
fn claim_str(claims: &serde_json::Value, key: &str) -> Option<String> {
    claims
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

/// Read a claim that may be a string or an array of strings, as a
/// space-delimited string.
fn claim_string_list(claims: &serde_json::Value, key: &str) -> Option<String> {
    match claims.get(key) {
        Some(serde_json::Value::String(value)) => Some(value.clone()),
        Some(serde_json::Value::Array(values)) => {
            let parts: Vec<String> = values
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(" "))
            }
        }
        _ => None,
    }
}

/// Resolve a JWT-secured authorization request (RFC 9101): verify
/// the request object's signature against the client's registered
/// keys (RS256/ES256) or secret (HS256), check `iss`/`aud`/`exp`,
/// and read the authorize parameters out of its claims. The
/// `client_id` claim must match `iss`. `request_uri` is supported
/// only for PAR values already issued by this server — the server
/// never fetches client-hosted request objects (see the README).
async fn resolve_jar(passport: &Passport, request_jwt: &str) -> Result<AuthorizeRequest, String> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine as _;
    let payload = request_jwt
        .split('.')
        .nth(1)
        .ok_or_else(|| "the request object is malformed".to_string())?;
    let claims_json = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| "the request object is malformed".to_string())?;
    let unverified: serde_json::Value = serde_json::from_slice(&claims_json)
        .map_err(|_| "the request object is malformed".to_string())?;
    let iss =
        claim_str(&unverified, "iss").ok_or_else(|| "the request object has no iss".to_string())?;
    let client_id: i64 = iss
        .parse()
        .map_err(|_| "the request object's iss is not a client id".to_string())?;
    let client = passport
        .find_client(client_id)
        .await
        .map_err(|_| "the client could not be loaded".to_string())?
        .ok_or_else(|| "unknown client".to_string())?;
    if client.revoked {
        return Err("the client is revoked".to_string());
    }
    // A locked-out client cannot authenticate by any method,
    // including a signed request object; and a bad request-object
    // signature counts toward the lockout, so the HS256 form
    // cannot be used to guess the secret around it.
    if passport
        .client_auth_locked_until(client_id)
        .await
        .map_err(|_| "the client could not be loaded".to_string())?
        .is_some()
    {
        return Err("the client is locked out".to_string());
    }
    let claims = match passport
        .verify_client_signed_jwt(request_jwt, &client)
        .await
    {
        Ok(claims) => claims,
        Err(_) => {
            let _ = passport.record_client_auth_failure(client_id).await;
            return Err("the request object's signature does not verify".to_string());
        }
    };
    let claim_client_id = claim_str(&claims, "client_id").unwrap_or_else(|| iss.clone());
    if claim_client_id != iss {
        return Err("the request object's client_id does not match its iss".to_string());
    }
    let aud_ok = match claims.get("aud") {
        Some(serde_json::Value::String(aud)) => aud == passport.issuer().trim_end_matches('/'),
        Some(serde_json::Value::Array(values)) => values.iter().any(|value| {
            value
                .as_str()
                .is_some_and(|aud| aud == passport.issuer().trim_end_matches('/'))
        }),
        _ => false,
    };
    if !aud_ok {
        return Err("the request object's aud is not this server".to_string());
    }
    // The expiry is checked here, not only by the JWT library:
    // its default 60-second leeway would accept a request object
    // that expired up to a minute ago.
    let exp = claims.get("exp").and_then(serde_json::Value::as_i64);
    match exp {
        None => return Err("the request object has no exp".to_string()),
        Some(exp) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0);
            if exp <= now {
                return Err("the request object has expired".to_string());
            }
        }
    }
    let response_type = claim_str(&claims, "response_type");
    if response_type.as_deref() != Some("code") {
        return Err("the request object's response_type is not code".to_string());
    }
    Ok(AuthorizeRequest {
        client_id,
        redirect_uri: claim_str(&claims, "redirect_uri").unwrap_or_default(),
        scope: claim_string_list(&claims, "scope"),
        code_challenge: claim_str(&claims, "code_challenge"),
        code_challenge_method: claim_str(&claims, "code_challenge_method"),
        state: claim_str(&claims, "state"),
        nonce: claim_str(&claims, "nonce"),
        prompt: claim_str(&claims, "prompt"),
        max_age: claims.get("max_age").and_then(serde_json::Value::as_i64),
        acr_values: claim_string_list(&claims, "acr_values"),
        response_mode: claim_str(&claims, "response_mode"),
        dpop_jkt: claim_str(&claims, "dpop_jkt"),
        authorization_details: claims
            .get("authorization_details")
            .map(|value| value.to_string()),
        resource: claim_string_list(&claims, "resource"),
        session_state: None,
    })
}

/// The origin (`scheme://host[:port]`) of a URL, for the OIDC
/// session state.
fn origin_of(uri: &str) -> String {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return uri.to_owned();
    };
    let host = rest.split('/').next().unwrap_or_default();
    format!("{scheme}://{host}")
}

/// The OIDC session state: `hex(SHA-256(client_id + " " + origin +
/// " " + opbs))`. No RP salt — see the `session_state` field docs
/// on [`AuthorizeRequest`].
fn session_state_value(client_id: i64, origin: &str, opbs: &str) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(
        format!("{client_id} {origin} {opbs}").as_bytes(),
    ))
}

/// The browser-state value (`opbs`) for the session, creating one
/// when the session has none. It is only an identifier the
/// `check_session` iframe and the RP's `session_state` agree on —
/// not a secret — so a hash of the current time and process id is
/// enough entropy for it.
fn browser_state(session: &Session) -> String {
    if let Some(opbs) = session.get::<String>("passport.opbs") {
        return opbs;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let opbs = format!("{:x}", nanos ^ ((std::process::id() as u128) << 64));
    session.put("passport.opbs", opbs.clone());
    opbs
}

/// The authorization response: a code (or an error) delivered in
/// the requested response mode — query (the default), fragment,
/// form_post, or a signed JWT (JARM, RFC 9394-style `response`
/// modes `jwt`, `query.jwt`, `form_post.jwt`, `fragment.jwt`).
/// The JWT carries `iss`, `aud`, `exp`, and the response parameters
/// (`code`/`state`, or `error`/`error_description`) as claims.
fn authorize_response(
    passport: &Passport,
    client: &crate::models::Client,
    request: &AuthorizeRequest,
    code: Option<&str>,
    error: Option<&str>,
    state: Option<&str>,
) -> Response {
    let mode = request.response_mode.as_deref().unwrap_or("query");
    let redirect_uri = request.redirect_uri.as_str();
    match mode {
        "jwt" | "query.jwt" | "fragment.jwt" | "form_post.jwt" => {
            let now = crate::passport::now_unix();
            let mut claims = serde_json::json!({
                "iss": passport.issuer(),
                "aud": client.id.to_string(),
                "exp": now.saturating_add(600),
                "iat": now,
            });
            if let Some(code) = code {
                claims["code"] = json!(code);
            }
            if let Some(error) = error {
                claims["error"] = json!(error);
                claims["error_description"] = json!(error);
            }
            if let Some(state) = state.filter(|state| !state.is_empty()) {
                claims["state"] = json!(state);
            }
            if let Some(session_state) = request.session_state.as_deref() {
                claims["session_state"] = json!(session_state);
            }
            let jwt = match passport.sign_jwt(&claims) {
                Ok(jwt) => jwt,
                Err(_) => {
                    // Signing failed (misconfigured keys): fall back
                    // to the plain query mode rather than failing the
                    // whole authorization.
                    return authorize_query_response(
                        redirect_uri,
                        code,
                        error,
                        state,
                        request.session_state.as_deref(),
                        "query",
                        passport.issuer(),
                    );
                }
            };
            match mode {
                "form_post.jwt" => form_post_response(redirect_uri, &[("response", &jwt)]),
                "fragment.jwt" => {
                    let url = format!("{redirect_uri}#response={}", url_encode(&jwt));
                    Redirect::to(&url).into_response()
                }
                _ => Redirect::to(append_query(redirect_uri, &[("response", jwt.as_str())]))
                    .into_response(),
            }
        }
        "form_post" => {
            let mut fields: Vec<(&str, &str)> = Vec::new();
            if let Some(code) = code {
                fields.push(("code", code));
            }
            if let Some(error) = error {
                fields.push(("error", error));
            }
            // RFC 9207: the issuer travels with the response in
            // every mode, so a client talking to two issuers can
            // tell which one answered.
            fields.push(("iss", passport.issuer()));
            if let Some(state) = state.filter(|state| !state.is_empty()) {
                fields.push(("state", state));
            }
            if let Some(session_state) = request.session_state.as_deref() {
                fields.push(("session_state", session_state));
            }
            form_post_response(redirect_uri, &fields)
        }
        "fragment" => authorize_query_response(
            redirect_uri,
            code,
            error,
            state,
            request.session_state.as_deref(),
            "fragment",
            passport.issuer(),
        ),
        _ => authorize_query_response(
            redirect_uri,
            code,
            error,
            state,
            request.session_state.as_deref(),
            "query",
            passport.issuer(),
        ),
    }
}

/// A code/error response in the query string or the fragment.
fn authorize_query_response(
    redirect_uri: &str,
    code: Option<&str>,
    error: Option<&str>,
    state: Option<&str>,
    session_state: Option<&str>,
    mode: &str,
    iss: &str,
) -> Response {
    let mut params: Vec<(&str, &str)> = Vec::new();
    if let Some(code) = code {
        params.push(("code", code));
    }
    if let Some(error) = error {
        params.push(("error", error));
    }
    // RFC 9207: `iss` on every authorization response — success and
    // error alike — so a client talking to two issuers can tell
    // which one answered (mix-up protection).
    params.push(("iss", iss));
    if let Some(state) = state.filter(|state| !state.is_empty()) {
        params.push(("state", state));
    }
    if let Some(session_state) = session_state {
        params.push(("session_state", session_state));
    }

    let url = if mode == "fragment" {
        let query = params
            .iter()
            .map(|(key, value)| format!("{}={}", url_encode(key), url_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        if query.is_empty() {
            redirect_uri.to_owned()
        } else {
            format!("{redirect_uri}#{query}")
        }
    } else {
        append_query(redirect_uri, &params)
    };
    Redirect::to(&url).into_response()
}

/// Issue a code for `request` (granted scopes already decided) and
/// answer in the request's response mode. The `acr` is only ever
/// the auth-context hook's: echoing the requested `acr_values`
/// would let any client claim a step-up assurance level the user
/// never performed.
async fn issue_code_response(
    passport: &Passport,
    user_id: i64,
    client: &crate::models::Client,
    request: &AuthorizeRequest,
    granted_scopes: &[String],
) -> laravel::Result<Response> {
    let (acr, _) = passport.auth_context_for(user_id).await;
    let redirect_uri = request.redirect_uri.clone();
    // A deleted or suspended user gets no code — the validator hook
    // closes the gap the session middleware cannot see (the session
    // may still be valid after the user was removed). Answered as an
    // `access_denied` redirect, with `iss`, like any other denial.
    if !passport.user_valid(user_id).await {
        return Ok(authorize_response(
            passport,
            client,
            request,
            None,
            Some("access_denied"),
            request.state.as_deref(),
        ));
    }
    let code = passport
        .create_auth_code_with_options(
            user_id,
            client.id,
            granted_scopes,
            Some(redirect_uri),
            request
                .code_challenge
                .clone()
                .filter(|challenge| !challenge.is_empty()),
            request
                .code_challenge_method
                .clone()
                .filter(|method| !method.is_empty()),
            crate::passport::AuthCodeOptions {
                nonce: request.nonce.clone().filter(|nonce| !nonce.is_empty()),
                dpop_jkt: request.dpop_jkt.clone().filter(|jkt| !jkt.is_empty()),
                authorization_details: request.authorization_details.clone(),
                resource: request.resource.clone(),
                acr,
            },
        )
        .await?;
    Ok(authorize_response(
        passport,
        client,
        request,
        Some(&code),
        None,
        request.state.as_deref(),
    ))
}

/// Show the authorization page, or send the user to sign in first.
///
/// Guests are redirected to `login_url`. A bad client, redirect URI,
/// or response type is sent back to the client with an OAuth error,
/// when there is a safe redirect URI to use.
///
/// PKCE is enforced here, where the client can fix it (R-H2, R-H5):
/// a client that must use PKCE gets `invalid_request` when it
/// arrives without a challenge, with a `plain` challenge, or with a
/// challenge method that isn't `S256` or `plain`.
///
/// `prompt=none` never shows a page: it issues a code when the user
/// is already authenticated and has consented, and answers
/// `login_required` / `consent_required` otherwise. `prompt=login`
/// forces re-authentication (redirect to the login URL — the app's
/// login must honour the freshness marker, see the README);
/// `prompt=select_account` sends the user to the login URL with a
/// `select_account=1` marker for the app's account chooser.
/// `max_age` requires the user's authentication to be that fresh,
/// else `login_required`. When the user already consented to the
/// requested scopes (and `prompt` is not `consent`), the consent
/// screen is skipped and the code is issued directly.
pub async fn authorize_get(
    session: Session,
    passport: Inject<Passport>,
    laravel::http::Query(query): laravel::http::Query<AuthorizeQuery>,
) -> laravel::Result<Response> {
    // The authorize parameters, from the query string, a JAR request
    // object (RFC 9101), or a pushed request (RFC 9126). A `request`
    // object must not be combined with plain query parameters —
    // the signed object is the whole request.
    let mut request = if let Some(request_jwt) = query.request.as_deref() {
        let conflicting = query.client_id.is_some()
            || query.redirect_uri.is_some()
            || query.response_type.is_some()
            || query.scope.is_some()
            || query.state.is_some()
            || query.code_challenge.is_some()
            || query.nonce.is_some()
            || query.request_uri.is_some();
        if conflicting {
            laravel::abort!(
                400,
                "request must not be combined with plain authorize parameters"
            );
        }
        match resolve_jar(&passport, request_jwt).await {
            Ok(request) => request,
            Err(message) => laravel::abort!(400, message),
        }
    } else if let Some(request_uri) = query.request_uri.as_deref() {
        // A `request_uri` that is not a PAR value this server issued
        // is rejected here: the server never fetches client-hosted
        // request objects (RFC 9101, deliberate limit).
        if !request_uri.starts_with("urn:ietf:params:oauth:request_uri:") {
            laravel::abort!(400, "unknown request_uri");
        }
        let Some(params) = passport.resolve_par_request(request_uri).await? else {
            laravel::abort!(400, "unknown or expired request_uri");
        };
        AuthorizeRequest {
            client_id: params.client_id,
            redirect_uri: params.redirect_uri,
            scope: params.scope,
            code_challenge: params.code_challenge,
            code_challenge_method: params.code_challenge_method,
            state: params.state,
            nonce: params.nonce,
            prompt: None,
            max_age: None,
            acr_values: None,
            response_mode: None,
            dpop_jkt: None,
            authorization_details: params.authorization_details,
            resource: params.resource,
            session_state: None,
        }
    } else {
        let Some(client_id) = query.client_id else {
            laravel::abort!(400, "client_id is required");
        };
        let Some(redirect_uri) = query.redirect_uri else {
            laravel::abort!(400, "redirect_uri is required");
        };
        AuthorizeRequest {
            client_id,
            redirect_uri,
            scope: query.scope,
            code_challenge: query.code_challenge,
            code_challenge_method: query.code_challenge_method,
            state: query.state,
            nonce: query.nonce,
            prompt: query.prompt,
            max_age: query.max_age,
            acr_values: query.acr_values,
            response_mode: query.response_mode,
            dpop_jkt: query.dpop_jkt,
            authorization_details: query.authorization_details,
            resource: query.resource,
            session_state: None,
        }
    };
    let client = match passport.find_client(request.client_id).await? {
        Some(client) if !client.revoked => client,
        _ => laravel::abort!(400, "unknown or revoked client"),
    };
    let redirect_uri = request.redirect_uri.as_str();
    if !client.allows_redirect_uri(redirect_uri) {
        laravel::abort!(400, "redirect_uri is not registered for this client");
    }
    // The OIDC session state (OIDC Session Management §2): the
    // browser-state value lives in the session; the session state
    // is its hash with the client id and the redirect origin. The
    // `check_session` iframe recomputes the same value.
    let opbs = browser_state(&session);
    let origin = origin_of(redirect_uri);
    request.session_state = Some(session_state_value(client.id, &origin, &opbs));
    let state = request.state.clone();
    // A pushed request or JAR object was already validated for
    // `response_type=code`; only the query-string form needs this
    // check.
    if query.request_uri.is_none()
        && query.request.is_none()
        && query.response_type.as_deref() != Some("code")
    {
        return Ok(error_redirect(
            redirect_uri,
            "unsupported_response_type",
            state.as_deref(),
            passport.issuer(),
        ));
    }
    let scopes = request
        .scope
        .as_deref()
        .map(split_scopes)
        .unwrap_or_default();
    if passport
        .validate_scopes_for_client(&client, &scopes)
        .is_err()
    {
        return Ok(error_redirect(
            redirect_uri,
            "invalid_scope",
            state.as_deref(),
            passport.issuer(),
        ));
    }
    if let Some(details) = request.authorization_details.as_deref() {
        if Passport::validate_authorization_details(details).is_err() {
            return Ok(error_redirect(
                redirect_uri,
                "invalid_request",
                state.as_deref(),
                passport.issuer(),
            ));
        }
    }
    if let Some(resource) = request.resource.as_deref() {
        if passport
            .validate_resources(&split_scopes(resource))
            .is_err()
        {
            return Ok(error_redirect(
                redirect_uri,
                "invalid_target",
                state.as_deref(),
                passport.issuer(),
            ));
        }
    }
    if let Some(mode) = request.response_mode.as_deref() {
        if !matches!(
            mode,
            "query"
                | "fragment"
                | "form_post"
                | "jwt"
                | "query.jwt"
                | "form_post.jwt"
                | "fragment.jwt"
        ) {
            return Ok(error_redirect(
                redirect_uri,
                "invalid_request",
                state.as_deref(),
                passport.issuer(),
            ));
        }
    }
    // PKCE, enforced at the authorize step (fail fast).
    let pkce_required = passport.pkce_required_for(&client);
    let method = request.code_challenge_method.as_deref();
    if let Some(method) = method {
        if method != "S256" && method != "plain" {
            return Ok(error_redirect(
                redirect_uri,
                "invalid_request",
                state.as_deref(),
                passport.issuer(),
            ));
        }
        if pkce_required && method == "plain" {
            return Ok(error_redirect(
                redirect_uri,
                "invalid_request",
                state.as_deref(),
                passport.issuer(),
            ));
        }
    }
    if pkce_required
        && request
            .code_challenge
            .as_deref()
            .is_none_or(|challenge| challenge.is_empty())
    {
        return Ok(error_redirect(
            redirect_uri,
            "invalid_request",
            state.as_deref(),
            passport.issuer(),
        ));
    }
    // The user's authentication time, for `max_age`: recorded on
    // the first authorize request in the session.
    let auth_time = match session.get::<i64>(AUTH_TIME_KEY) {
        Some(auth_time) => auth_time,
        None => {
            let now = crate::passport::now_unix();
            session.put(AUTH_TIME_KEY, now);
            now
        }
    };
    let prompt = request.prompt.as_deref();
    let user_id = current_user_id(&session);
    // `prompt=none` never shows a page or a login screen.
    if prompt == Some("none") {
        let Some(user_id) = user_id else {
            return Ok(error_redirect(
                redirect_uri,
                "login_required",
                state.as_deref(),
                passport.issuer(),
            ));
        };
        if let Some(max_age) = request.max_age {
            if crate::passport::now_unix() - auth_time > max_age {
                return Ok(error_redirect(
                    redirect_uri,
                    "login_required",
                    state.as_deref(),
                    passport.issuer(),
                ));
            }
        }
        let remembered = passport.remembered_consent(user_id, client.id).await?;
        // An empty scope list is a subset of every remembered
        // consent — including none at all — so it must not issue
        // a code to a client the user never consented to: with
        // no scopes asked for, some remembered consent for this
        // client is required.
        let consented = if scopes.is_empty() {
            !remembered.is_empty()
        } else {
            scopes.iter().all(|scope| remembered.contains(scope))
        };
        if !consented {
            return Ok(error_redirect(
                redirect_uri,
                "consent_required",
                state.as_deref(),
                passport.issuer(),
            ));
        }
        return issue_code_response(&passport, user_id, &client, &request, &scopes).await;
    }
    let Some(user_id) = user_id else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    if prompt == Some("login") {
        return Ok(Redirect::to(passport.login_url()).into_response());
    }
    if prompt == Some("select_account") {
        // The app owns the account chooser: the login URL with a
        // marker is the contract (see the README).
        let url = format!("{}?select_account=1", passport.login_url());
        return Ok(Redirect::to(&url).into_response());
    }
    if let Some(max_age) = request.max_age {
        if crate::passport::now_unix() - auth_time > max_age {
            return Ok(Redirect::to(passport.login_url()).into_response());
        }
    }
    // A first-party client with `skip_consent` goes straight to the
    // code — the user is already authenticated (checked above), so
    // there is no consent screen to show. Only for apps the operator
    // controls and trusts; a third-party client with this flag is a
    // security hole (see `Client::skip_consent`). `prompt=consent`
    // still shows the screen (OIDC Core: the prompt MUST trigger
    // the consent UI).
    if client.skip_consent && prompt != Some("consent") {
        return issue_code_response(&passport, user_id, &client, &request, &scopes).await;
    }
    // Remembered consent skips the screen — unless the client asked
    // for it again with `prompt=consent`.
    if prompt != Some("consent") {
        let remembered = passport.remembered_consent(user_id, client.id).await?;
        if !scopes.is_empty() && scopes.iter().all(|scope| remembered.contains(scope)) {
            return issue_code_response(&passport, user_id, &client, &request, &scopes).await;
        }
    }
    // Stash the request the user is about to approve, so the POST
    // cannot substitute a different client, redirect, scope, or
    // challenge (A-M6). The values are stashed exactly as they
    // arrived — an absent challenge stays absent, so the exchange
    // step sees the same request the authorize page showed.
    let client_name = client.name;
    let client_id = client.id;
    let redirect_uri = request.redirect_uri.clone();
    let state = request.state.clone().unwrap_or_default();
    let code_challenge = request.code_challenge.clone().unwrap_or_default();
    let code_challenge_method = request.code_challenge_method.clone().unwrap_or_default();
    let scope_descriptions: Vec<String> = scopes
        .iter()
        .map(|scope| {
            passport
                .scope_description(scope)
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    session.put(AUTHORIZE_REQUEST_KEY, request);
    let action_url = format!("{}/authorize", passport.prefix());
    Ok(view(
        "passport::authorize",
        data! {
            client_name,
            client_id,
            scopes,
            scope_descriptions,
            redirect_uri,
            state,
            code_challenge,
            code_challenge_method,
            action_url,
        },
    )
    .into_response())
}

/// The authorization form: what the user decided. The client,
/// redirect, scopes, and PKCE challenge are *not* taken from this
/// form — they come from the authorize request stashed in the session
/// by the GET (A-M6). Only `decision` — and, when the page showed
/// scope checkboxes, the scopes the user left checked — are read
/// from the POST.
#[laravel::input]
#[validate(anyone)]
pub struct AuthorizeForm {
    /// `allow` or `deny`.
    pub decision: String,
    /// The scopes the user left checked, when the page showed
    /// checkboxes. Absent when the page was submitted without any
    /// scope field (the old form, and the remembered-consent path).
    pub scope: Option<Vec<String>>,
}

/// Handle the authorization decision: issue a code and send the user
/// back, or send them back with `access_denied`.
pub async fn authorize_post(
    session: Session,
    passport: Inject<Passport>,
    Valid(form): Valid<AuthorizeForm>,
) -> laravel::Result<Response> {
    let Some(user_id) = current_user_id(&session) else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    // The request the user approved, from the GET — not from the
    // form's hidden fields. Without it there is no authorization in
    // progress (a direct POST to this endpoint is not a flow).
    let Some(request) = session.pull::<AuthorizeRequest>(AUTHORIZE_REQUEST_KEY) else {
        laravel::abort!(400, "no authorization request in progress");
    };
    let client = match passport.find_client(request.client_id).await? {
        Some(client) if !client.revoked => client,
        _ => laravel::abort!(400, "unknown or revoked client"),
    };
    if form.decision != "allow" {
        return Ok(authorize_response(
            &passport,
            &client,
            &request,
            None,
            Some("access_denied"),
            request.state.as_deref(),
        ));
    }
    let requested_scopes = request
        .scope
        .as_deref()
        .map(split_scopes)
        .unwrap_or_default();
    // The user may uncheck scopes: the granted scopes are the
    // checked ones that were actually requested. An absent scope
    // field means "everything requested".
    let granted_scopes: Vec<String> = match form.scope.as_deref() {
        Some(checked) => requested_scopes
            .iter()
            .filter(|scope| checked.iter().any(|held| held == *scope))
            .cloned()
            .collect(),
        None => requested_scopes.clone(),
    };
    if passport
        .validate_scopes_for_client(&client, &granted_scopes)
        .is_err()
    {
        return Ok(authorize_response(
            &passport,
            &client,
            &request,
            None,
            Some("invalid_scope"),
            request.state.as_deref(),
        ));
    }
    passport
        .grant_consent(user_id, client.id, &granted_scopes)
        .await?;
    issue_code_response(&passport, user_id, &client, &request, &granted_scopes).await
}

/// The token endpoint's form body.
#[laravel::input]
#[validate(anyone)]
pub struct TokenForm {
    /// `authorization_code`, `refresh_token`, or `client_credentials`.
    pub grant_type: Option<String>,
    /// The client ID (or HTTP Basic auth).
    pub client_id: Option<String>,
    /// The client secret (or HTTP Basic auth).
    pub client_secret: Option<String>,
    /// The authorization code, for the authorization-code grant.
    pub code: Option<String>,
    /// Must match the authorization request's redirect URI.
    pub redirect_uri: Option<String>,
    /// The PKCE verifier.
    pub code_verifier: Option<String>,
    /// The refresh token, for the refresh-token grant.
    pub refresh_token: Option<String>,
    /// The device code, for the device authorization grant.
    pub device_code: Option<String>,
    /// The scopes being asked for, space-delimited.
    pub scope: Option<String>,
    /// The client assertion type (RFC 7523), when the client
    /// authenticates with a JWT instead of a secret.
    pub client_assertion_type: Option<String>,
    /// The client assertion JWT (RFC 7523).
    pub client_assertion: Option<String>,
    /// The subject token, for the token exchange grant (RFC 8693).
    pub subject_token: Option<String>,
    /// The subject token type (RFC 8693).
    pub subject_token_type: Option<String>,
    /// The actor token, for the token exchange grant (RFC 8693).
    pub actor_token: Option<String>,
    /// The actor token type (RFC 8693).
    pub actor_token_type: Option<String>,
    /// The requested token type, for the token exchange grant.
    pub requested_token_type: Option<String>,
    /// The `auth_req_id`, for the CIBA grant.
    pub auth_req_id: Option<String>,
    /// The resource indicators (RFC 8707), space-delimited.
    pub resource: Option<String>,
    /// The rich authorization details (RFC 9396), as a JSON array.
    pub authorization_details: Option<String>,
}

/// The client credentials from HTTP Basic auth, or the form body.
///
/// Returns `Ok(None)` when no credentials were provided at all,
/// `Err(message)` when credentials were provided but could not be
/// parsed, and `Ok(Some((id, secret)))` when they parsed. A malformed
/// Basic header or a non-numeric form client_id is a parse error —
/// not "client_id is required" (A-L10).
fn client_credentials(
    request: &Request,
    client_id: Option<&str>,
    client_secret: Option<&str>,
) -> Result<Option<(i64, Option<String>)>, &'static str> {
    if let Some(authorization) = request.header("authorization") {
        if let Some(encoded) = authorization.strip_prefix("Basic ") {
            let decoded = STANDARD
                .decode(encoded)
                .map_err(|_| "the Basic credentials couldn't be decoded")?;
            let text = String::from_utf8(decoded)
                .map_err(|_| "the Basic credentials aren't valid text")?;
            let (id, secret) = text
                .split_once(':')
                .ok_or("the Basic credentials need an id and a secret separated by `:`")?;
            let id = id
                .parse::<i64>()
                .map_err(|_| "the Basic client id isn't a number")?;
            return Ok(Some((id, Some(secret.to_owned()))));
        }
        // An Authorization header that isn't Basic is not client
        // credentials; fall through to the form body.
    }
    let Some(id) = client_id else {
        return Ok(None);
    };
    let id = id.parse::<i64>().map_err(|_| "client_id isn't a number")?;
    Ok(Some((id, client_secret.map(str::to_owned))))
}

/// Authenticate the client for a machine-to-machine endpoint:
/// with a JWT assertion (RFC 7523) when one is presented, else with
/// the client id and secret from Basic auth or the form body.
/// Returns the client, or the error response to send.
async fn authenticate_client_http(
    passport: &Passport,
    request: &Request,
    client_id: Option<&str>,
    client_secret: Option<&str>,
    client_assertion_type: Option<&str>,
    client_assertion: Option<&str>,
) -> Result<crate::models::Client, Response> {
    if let Some(assertion) = client_assertion {
        if client_assertion_type != Some(CLIENT_ASSERTION_TYPE) {
            return Err(no_store(oauth_error_code(
                400,
                "invalid_request",
                "client_assertion_type must be urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
            )));
        }
        return passport
            .authenticate_client_jwt(assertion, &request.url())
            .await
            .map_err(|error| no_store(oauth_error(&error)));
    }
    let (client_id, client_secret) = match client_credentials(request, client_id, client_secret) {
        Ok(Some(credentials)) => credentials,
        Ok(None) => {
            return Err(no_store(oauth_error_code(
                400,
                "invalid_request",
                "client_id is required",
            )));
        }
        Err(message) => {
            return Err(no_store(oauth_error_code(400, "invalid_request", message)));
        }
    };
    passport
        .authenticate_client(client_id, client_secret.as_deref())
        .await
        .map_err(|error| no_store(oauth_error(&error)))
}

/// Whether the request carries any client credentials at all (a
/// client assertion, a form client_id, or a Basic Authorization
/// header). Revocation and introspection answer 401 — not 400 —
/// when there are none (RFC 7009 §2.1, RFC 7662 §2.1).
fn has_client_credentials(
    request: &Request,
    client_id: Option<&str>,
    assertion: Option<&str>,
) -> bool {
    assertion.is_some()
        || client_id.is_some()
        || request
            .header("authorization")
            .is_some_and(|header| header.starts_with("Basic "))
}

/// Whether `client` may use `grant`: a client that registered grant
/// types (RFC 7591) may only use those; a client with no registered
/// list may use any grant this server supports.
fn grant_allowed(client: &crate::models::Client, grant: &str) -> bool {
    match client.grant_types.as_deref() {
        Some(grants) => grants.iter().any(|held| held == grant),
        None => true,
    }
}

/// The token endpoint: authorization-code (with PKCE), refresh-token,
/// and client-credentials grants. Token responses carry
/// `Cache-Control: no-store` (RFC 6749 §5.1).
pub async fn token(passport: Inject<Passport>, request: Request) -> laravel::Result<Response> {
    let form = match request.parse::<TokenForm>() {
        Ok(form) => form,
        Err(_) => {
            return Ok(no_store(oauth_error_code(
                400,
                "invalid_request",
                "the request body couldn't be parsed",
            )));
        }
    };
    let client = match authenticate_client_http(
        &passport,
        &request,
        form.client_id.as_deref(),
        form.client_secret.as_deref(),
        form.client_assertion_type.as_deref(),
        form.client_assertion.as_deref(),
    )
    .await
    {
        Ok(client) => client,
        Err(response) => return Ok(response),
    };
    let scopes = form.scope.as_deref().map(split_scopes).unwrap_or_default();
    let resources = form
        .resource
        .as_deref()
        .map(split_scopes)
        .unwrap_or_default();
    // DPoP (RFC 9449 §5): an optional proof in the `DPoP` header.
    // When present it is validated here — signature with the
    // embedded key, `htm`/`htu` against this request, `iat` in its
    // window, `jti` unused — and the validated proof is passed to
    // the grant, which binds the issued token to the proof's key.
    // An invalid proof is `invalid_dpop_proof`, before the grant
    // itself is attempted.
    let dpop = match request.header("dpop") {
        Some(proof) => match passport
            .validate_dpop_proof(proof, request.method().as_str(), &request.url(), None)
            .await
        {
            Ok(proof) => Some(proof),
            Err(error) => {
                // An invalid proof answers with a fresh `DPoP-Nonce`
                // (RFC 9449 §4.3): the client must include it as the
                // `nonce` claim in its next proof.
                let mut response = no_store(oauth_error(&error));
                if matches!(error, PassportError::InvalidDpopProof(_)) {
                    if let Ok(nonce) = passport.issue_dpop_nonce().await {
                        response = response.with_header("dpop-nonce", nonce);
                    }
                }
                return Ok(response);
            }
        },
        None => None,
    };
    // A client that registered grant types (RFC 7591) may only use
    // those.
    if let Some(grant) = form.grant_type.as_deref() {
        if !grant_allowed(&client, grant) {
            return Ok(no_store(oauth_error(&PassportError::UnauthorizedClient(
                format!("client {} is not allowed the `{grant}` grant", client.id),
            ))));
        }
    }
    let result = match form.grant_type.as_deref() {
        Some("authorization_code") => {
            let Some(code) = form.code.as_deref() else {
                return Ok(no_store(oauth_error_code(
                    400,
                    "invalid_request",
                    "code is required",
                )));
            };
            passport
                .exchange_code_with_dpop(
                    code,
                    &client,
                    form.redirect_uri.as_deref(),
                    form.code_verifier.as_deref(),
                    dpop.as_ref(),
                )
                .await
        }
        Some("refresh_token") => {
            let Some(refresh_token) = form.refresh_token.as_deref() else {
                return Ok(no_store(oauth_error_code(
                    400,
                    "invalid_request",
                    "refresh_token is required",
                )));
            };
            passport
                .refresh_with_dpop_and_details(
                    refresh_token,
                    &client,
                    dpop.as_ref(),
                    form.authorization_details.as_deref(),
                    form.resource.as_deref(),
                )
                .await
        }
        Some("client_credentials") => {
            // No scope asked for means the configured default scopes
            // (empty by default — no scopes, as before).
            let scopes = if scopes.is_empty() {
                passport.default_scopes().to_vec()
            } else {
                scopes
            };
            passport
                .client_credentials_with_dpop_and_details(
                    &client,
                    &scopes,
                    dpop.as_ref(),
                    form.authorization_details.as_deref(),
                    form.resource.as_deref(),
                )
                .await
        }
        Some("urn:ietf:params:oauth:grant-type:device_code") => {
            let Some(device_code) = form.device_code.as_deref() else {
                return Ok(no_store(oauth_error_code(
                    400,
                    "invalid_request",
                    "device_code is required",
                )));
            };
            passport
                .poll_device_code_with_options(
                    device_code,
                    &client,
                    form.authorization_details.as_deref(),
                    form.resource.as_deref(),
                )
                .await
        }
        Some("urn:ietf:params:oauth:grant-type:token-exchange") => {
            let Some(subject_token) = form.subject_token.as_deref() else {
                return Ok(no_store(oauth_error_code(
                    400,
                    "invalid_request",
                    "subject_token is required",
                )));
            };
            let Some(subject_token_type) = form.subject_token_type.as_deref() else {
                return Ok(no_store(oauth_error_code(
                    400,
                    "invalid_request",
                    "subject_token_type is required",
                )));
            };
            passport
                .exchange_token(
                    subject_token,
                    subject_token_type,
                    form.actor_token.as_deref(),
                    form.actor_token_type.as_deref(),
                    form.requested_token_type.as_deref(),
                    &scopes,
                    &resources,
                    &client,
                    dpop.as_ref(),
                )
                .await
        }
        Some("urn:openid:params:grant-type:ciba") => {
            let Some(auth_req_id) = form.auth_req_id.as_deref() else {
                return Ok(no_store(oauth_error_code(
                    400,
                    "invalid_request",
                    "auth_req_id is required",
                )));
            };
            passport
                .poll_ciba(auth_req_id, &client, dpop.as_ref())
                .await
        }
        Some(other) => {
            return Ok(no_store(oauth_error(&PassportError::UnsupportedGrantType(
                other.to_owned(),
            ))));
        }
        None => {
            return Ok(no_store(oauth_error_code(
                400,
                "invalid_request",
                "grant_type is required",
            )));
        }
    };
    match result {
        Ok(pair) => Ok(no_store((StatusCode::OK, Json(pair)).into_response())),
        Err(error) => Ok(no_store(oauth_error(&error))),
    }
}

/// The device authorization request (RFC 8628 §3.1): what a device
/// sends to ask for a code pair.
#[laravel::input]
pub struct DeviceCodeForm {
    /// The client ID (or HTTP Basic auth).
    pub client_id: Option<String>,
    /// The client secret (or HTTP Basic auth).
    pub client_secret: Option<String>,
    /// The scopes being asked for, space-delimited.
    pub scope: Option<String>,
    /// The client assertion type (RFC 7523).
    pub client_assertion_type: Option<String>,
    /// The client assertion JWT (RFC 7523).
    pub client_assertion: Option<String>,
}

/// The device code endpoint (RFC 8628 §3.1): a device asks for a
/// code pair. Client-authenticated, like the token endpoint, and
/// throttled the same way. Returns the `device_code` the device
/// polls with, the `user_code` the user types, and the verification
/// URI — all with no-store headers, like every token response.
pub async fn device_code(
    passport: Inject<Passport>,
    request: Request,
) -> laravel::Result<Response> {
    let form = match request.parse::<DeviceCodeForm>() {
        Ok(form) => form,
        Err(_) => {
            return Ok(no_store(oauth_error_code(
                400,
                "invalid_request",
                "the request body couldn't be parsed",
            )));
        }
    };
    let client = match authenticate_client_http(
        &passport,
        &request,
        form.client_id.as_deref(),
        form.client_secret.as_deref(),
        form.client_assertion_type.as_deref(),
        form.client_assertion.as_deref(),
    )
    .await
    {
        Ok(client) => client,
        Err(response) => return Ok(response),
    };
    let scopes = form.scope.as_deref().map(split_scopes).unwrap_or_default();
    // No scope asked for means the configured default scopes.
    let scopes = if scopes.is_empty() {
        passport.default_scopes().to_vec()
    } else {
        scopes
    };
    match passport.request_device_code(&client, &scopes).await {
        Ok(response) => Ok(no_store((StatusCode::OK, Json(response)).into_response())),
        Err(error) => Ok(no_store(oauth_error(&error))),
    }
}

/// The device verification page's query string: the user code, when
/// the device sent the user here with `verification_uri_complete`.
#[laravel::query]
pub struct DeviceQuery {
    /// The user code to pre-fill.
    pub user_code: Option<String>,
}

/// Show the device verification page, where the user types the code
/// their device showed them. Behind session auth, like the
/// authorize page; guests are sent to sign in first.
pub async fn device_get(
    session: Session,
    passport: Inject<Passport>,
    laravel::http::Query(query): laravel::http::Query<DeviceQuery>,
) -> laravel::Result<Response> {
    if current_user_id(&session).is_none() {
        return Ok(Redirect::to(passport.login_url()).into_response());
    }
    let action_url = format!("{}/device", passport.prefix());
    let user_code = query.user_code.unwrap_or_default();
    let error = "";
    Ok(view(
        "passport::device",
        data! {
            action_url,
            user_code,
            error,
        },
    )
    .into_response())
}

/// The device verification form: the code the user typed, and their
/// decision.
#[laravel::input]
#[validate(anyone)]
pub struct DeviceForm {
    /// The user code, as typed (dashes and case ignored).
    pub user_code: String,
    /// `allow` or `deny`.
    pub decision: String,
}

/// Handle the device decision: approve or deny the pending device
/// request. An unknown or expired code re-shows the form with an
/// error; a decision shows the confirmation page.
pub async fn device_post(
    session: Session,
    passport: Inject<Passport>,
    Valid(form): Valid<DeviceForm>,
) -> laravel::Result<Response> {
    let Some(user_id) = current_user_id(&session) else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    let user_code = form.user_code;
    let outcome = passport
        .approve_device_code(&user_code, user_id, form.decision == "allow")
        .await?;
    let action_url = format!("{}/device", passport.prefix());
    match outcome {
        crate::passport::DeviceApproval::Approved => {
            let approved = true;
            Ok(view("passport::device_done", data! { approved, user_code }).into_response())
        }
        crate::passport::DeviceApproval::Denied => {
            let approved = false;
            Ok(view("passport::device_done", data! { approved, user_code }).into_response())
        }
        crate::passport::DeviceApproval::Unknown => {
            let error =
                "No pending device request matches that code. Check the code and try again.";
            Ok(view(
                "passport::device",
                data! {
                    action_url,
                    user_code,
                    error,
                },
            )
            .into_response())
        }
        crate::passport::DeviceApproval::Expired => {
            let error = "That code has expired. Ask the device for a new one.";
            Ok(view(
                "passport::device",
                data! {
                    action_url,
                    user_code,
                    error,
                },
            )
            .into_response())
        }
    }
}

/// The pushed authorization request (RFC 9126 §2.1): the authorize
/// parameters, sent in the POST body instead of through the browser.
#[laravel::input]
pub struct ParForm {
    /// The client ID (or HTTP Basic auth).
    pub client_id: Option<String>,
    /// The client secret (or HTTP Basic auth).
    pub client_secret: Option<String>,
    /// Where to send the user back.
    pub redirect_uri: Option<String>,
    /// Must be `code`.
    pub response_type: Option<String>,
    /// The scopes being asked for, space-delimited.
    pub scope: Option<String>,
    /// Opaque value the client wants echoed back.
    pub state: Option<String>,
    /// The PKCE challenge.
    pub code_challenge: Option<String>,
    /// The PKCE challenge method (`S256` or `plain`).
    pub code_challenge_method: Option<String>,
    /// The OIDC `nonce`, echoed back in the ID token.
    pub nonce: Option<String>,
    /// The client assertion type (RFC 7523).
    pub client_assertion_type: Option<String>,
    /// The client assertion JWT (RFC 7523).
    pub client_assertion: Option<String>,
    /// The rich authorization details (RFC 9396), as a JSON array.
    pub authorization_details: Option<String>,
    /// The resource indicators (RFC 8707), space-delimited.
    pub resource: Option<String>,
}

/// The pushed authorization request endpoint (RFC 9126 §2.1): a
/// client pushes its authorize parameters and gets a `request_uri`
/// back. Client-authenticated and throttled like the token
/// endpoint. A `client_id` in the body must match the authenticated
/// client — a client cannot push a request for another client.
pub async fn par(passport: Inject<Passport>, request: Request) -> laravel::Result<Response> {
    let form = match request.parse::<ParForm>() {
        Ok(form) => form,
        Err(_) => {
            return Ok(no_store(oauth_error_code(
                400,
                "invalid_request",
                "the request body couldn't be parsed",
            )));
        }
    };
    let client = match authenticate_client_http(
        &passport,
        &request,
        form.client_id.as_deref(),
        form.client_secret.as_deref(),
        form.client_assertion_type.as_deref(),
        form.client_assertion.as_deref(),
    )
    .await
    {
        Ok(client) => client,
        Err(response) => return Ok(response),
    };
    let Some(redirect_uri) = form.redirect_uri else {
        return Ok(no_store(oauth_error_code(
            400,
            "invalid_request",
            "redirect_uri is required",
        )));
    };
    // The `client_id` in the body is the client's claim about who
    // the request is for; the service checks it against the
    // authenticated client. When the body has no (parseable) id —
    // for example when the client authenticated with Basic auth and
    // sent no id — the authenticated id stands.
    let claimed_client_id = form
        .client_id
        .as_deref()
        .and_then(|id| id.parse::<i64>().ok())
        .unwrap_or(client.id);
    let params = crate::passport::ParParams {
        client_id: claimed_client_id,
        redirect_uri,
        scope: form.scope,
        state: form.state,
        code_challenge: form.code_challenge,
        code_challenge_method: form.code_challenge_method,
        nonce: form.nonce,
        authorization_details: form.authorization_details,
        resource: form.resource,
    };
    match passport
        .push_authorization_request(&client, form.response_type.as_deref(), params)
        .await
    {
        Ok(response) => Ok(no_store((StatusCode::OK, Json(response)).into_response())),
        Err(error) => Ok(no_store(oauth_error(&error))),
    }
}

/// The JSON Web Key Set (RFC 7517): the public key clients and
/// resource servers use to verify ID tokens and JWT access tokens.
/// Public metadata — no authentication, no rate limit. The route
/// lives at the app root (`/.well-known/jwks.json`), not under the
/// package prefix, because that is the standard location.
pub async fn jwks(passport: Inject<Passport>) -> laravel::Result<Response> {
    match passport.jwks() {
        Ok(jwks) => Ok((StatusCode::OK, Json(jwks)).into_response()),
        Err(error) => Ok(oauth_error(&error)),
    }
}

/// The OpenID Connect discovery document (OIDC Discovery §3): what
/// this server is and where its endpoints live. Public metadata — no
/// authentication, no rate limit. The route lives at the app root
/// (`/.well-known/openid-configuration`), not under the package
/// prefix, because that is the standard location.
pub async fn discovery(passport: Inject<Passport>) -> laravel::Result<Response> {
    let issuer = passport.issuer().trim_end_matches('/');
    let prefix = passport.prefix();
    Ok((
        StatusCode::OK,
        Json(json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}{prefix}/authorize"),
            "token_endpoint": format!("{issuer}{prefix}/token"),
            "userinfo_endpoint": format!("{issuer}{prefix}/userinfo"),
            "jwks_uri": format!("{issuer}/.well-known/jwks.json"),
            "pushed_authorization_request_endpoint": format!("{issuer}{prefix}/par"),
            "registration_endpoint": format!("{issuer}{prefix}/register"),
            "end_session_endpoint": format!("{issuer}{prefix}/logout"),
            "check_session_iframe": format!("{issuer}{prefix}/check_session"),
            "scopes_supported": passport.scopes_supported(),
            "response_types_supported": ["code"],
            "grant_types_supported": passport.grant_types_supported(),
            "subject_types_supported": if passport.subject_type() == "pairwise" {
                vec!["public", "pairwise"]
            } else {
                vec!["public"]
            },
            "id_token_signing_alg_values_supported": ["RS256"],
            "claims_supported": ["sub", "iss", "aud", "exp", "iat", "auth_time", "nonce", "acr", "amr"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": passport.token_endpoint_auth_methods_supported(),
            "revocation_endpoint": format!("{issuer}{prefix}/revoke"),
            "introspection_endpoint": format!("{issuer}{prefix}/introspect"),
            "dpop_signing_alg_values_supported": ["RS256", "ES256"],
            "request_parameter_supported": true,
            "request_uri_parameter_supported": true,
            "require_pushed_authorization_requests": false,
            "authorization_response_iss_parameter_supported": true,
        })),
    )
        .into_response())
}

/// The OAuth2 authorization server metadata (RFC 8414): what this
/// server is and where its endpoints live. Public metadata — no
/// authentication, no rate limit. The route lives at the app root
/// (`/.well-known/oauth-authorization-server`), next to the OIDC
/// discovery document. The grant types and auth methods listed here
/// are exactly the ones implemented — no more, no less (the
/// deprecated implicit and password grants are absent, and
/// `tls_client_auth` is absent because mTLS is blocked, see
/// `src/mtls.rs`).
pub async fn oauth_metadata(passport: Inject<Passport>) -> laravel::Result<Response> {
    let issuer = passport.issuer().trim_end_matches('/');
    let prefix = passport.prefix();
    Ok((
        StatusCode::OK,
        Json(json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}{prefix}/authorize"),
            "token_endpoint": format!("{issuer}{prefix}/token"),
            "revocation_endpoint": format!("{issuer}{prefix}/revoke"),
            "introspection_endpoint": format!("{issuer}{prefix}/introspect"),
            "userinfo_endpoint": format!("{issuer}{prefix}/userinfo"),
            "jwks_uri": format!("{issuer}/.well-known/jwks.json"),
            "registration_endpoint": format!("{issuer}{prefix}/register"),
            "scopes_supported": passport.scopes_supported(),
            "response_types_supported": ["code"],
            "grant_types_supported": passport.grant_types_supported(),
            "token_endpoint_auth_methods_supported": passport.token_endpoint_auth_methods_supported(),
            "code_challenge_methods_supported": ["S256"],
            "revocation_endpoint_auth_methods_supported": passport.token_endpoint_auth_methods_supported(),
            "introspection_endpoint_auth_methods_supported": passport.token_endpoint_auth_methods_supported(),
            "dpop_signing_alg_values_supported": ["RS256", "ES256"],
        })),
    )
        .into_response())
}

/// The OpenID Connect UserInfo endpoint (OIDC Core §5.3): the claims
/// about the user the bearer token acts for. Always at least `sub`
/// (the user id, as a string); an app that registers a UserInfo
/// claims hook (see `Passport::set_userinfo_claims`) adds its
/// profile claims. A client-credentials token acts for no user, so
/// it gets `invalid_token` — UserInfo is about a user, not a client.
/// The response carries `Cache-Control: no-store`, like the token
/// responses.
pub async fn userinfo(passport: Inject<Passport>, request: Request) -> laravel::Result<Response> {
    let Some(bearer) = request.bearer_token() else {
        return Ok(bearer_unauthorized("a bearer token is required"));
    };
    let Some(token) = passport.validate_token(bearer).await? else {
        return Ok(bearer_unauthorized(
            "the token is unknown, revoked, or expired",
        ));
    };
    // A DPoP-bound token presented as a plain bearer token is
    // rejected: the binding only holds when a fresh proof for the
    // same key is presented with the request (RFC 9449 §7.1), the
    // same check the DPoP middleware runs.
    if let Some(bound) = token.dpop_jkt.as_deref() {
        let proof = request.header("dpop").map(str::to_owned);
        if let Some(error) = passport
            .validate_dpop_for_token(
                bearer,
                bound,
                proof.as_deref(),
                request.method().as_str(),
                &request.url(),
            )
            .await
            .err()
        {
            let message = error.to_string();
            return Ok(no_store(
                oauth_error_code(401, "invalid_dpop_proof", &message).with_header(
                    "www-authenticate",
                    format!("DPoP error=\"invalid_dpop_proof\", error_description=\"{message}\""),
                ),
            ));
        }
    }
    // UserInfo acts for a user, so a token with no user is refused
    // first; then the `openid` scope is required (OIDC Core §5.3):
    // a token for another purpose must not get the user's profile.
    let Some(user_id) = token.user_id else {
        return Ok(bearer_unauthorized("the token acts for no user"));
    };
    if !token.token_can("openid") {
        return Ok(no_store(oauth_error_code(
            403,
            "insufficient_scope",
            "the token does not carry the openid scope",
        )));
    }
    // A deleted or suspended user makes the token unusable here,
    // the same check introspection runs.
    if !passport.user_valid(user_id).await {
        return Ok(bearer_unauthorized(
            "the user is no longer valid (deleted or suspended)",
        ));
    }
    let claims = passport.userinfo_claims_for(user_id).await;
    // Only claims for scopes the token carries are released (OIDC
    // Core §5.4); the rest of the hook's claims are dropped.
    let mut claims = crate::passport::Passport::filter_userinfo_claims(claims, &token);
    // The server's `sub` always wins over anything the hook returned.
    // It is the pairwise subject when `subject_type` is `pairwise`,
    // so it matches the `sub` in the id_token for the same client.
    let sub = match passport.find_client(token.client_id).await? {
        Some(client) => passport.subject_for(user_id, &client),
        None => user_id.to_string(),
    };
    claims["sub"] = json!(sub);
    Ok(no_store((StatusCode::OK, Json(claims)).into_response()))
}

/// The revocation form body.
#[laravel::input]
#[validate(anyone)]
pub struct RevokeForm {
    /// The token to revoke.
    pub token: Option<String>,
    /// `access_token` or `refresh_token` — a hint, not a requirement.
    pub token_type_hint: Option<String>,
    /// The client ID (or HTTP Basic auth).
    pub client_id: Option<String>,
    /// The client secret (or HTTP Basic auth).
    pub client_secret: Option<String>,
    /// The client assertion type (RFC 7523).
    pub client_assertion_type: Option<String>,
    /// The client assertion JWT (RFC 7523).
    pub client_assertion: Option<String>,
}

/// Revoke a token (RFC 7009). Client authentication is required
/// (RFC 7009 §2.1), and a client may only revoke its own tokens
/// (R-H4): revoking without credentials, or revoking another client's
/// token, does nothing. The endpoint always answers 200 — a token's
/// absence must not leak whether it existed.
pub async fn revoke(passport: Inject<Passport>, request: Request) -> laravel::Result<Response> {
    let form = request.parse::<RevokeForm>().unwrap_or(RevokeForm {
        token: None,
        token_type_hint: None,
        client_id: None,
        client_secret: None,
        client_assertion_type: None,
        client_assertion: None,
    });
    if !has_client_credentials(
        &request,
        form.client_id.as_deref(),
        form.client_assertion.as_deref(),
    ) {
        return Ok(oauth_error_code(
            401,
            "invalid_client",
            "client authentication is required",
        ));
    }
    let client = match authenticate_client_http(
        &passport,
        &request,
        form.client_id.as_deref(),
        form.client_secret.as_deref(),
        form.client_assertion_type.as_deref(),
        form.client_assertion.as_deref(),
    )
    .await
    {
        Ok(client) => client,
        Err(response) => return Ok(response),
    };
    if let Some(token) = form.token.as_deref() {
        match form.token_type_hint.as_deref() {
            Some("refresh_token") => {
                let _ = passport
                    .revoke_refresh_token_for_client(token, client.id)
                    .await;
            }
            _ => {
                if !passport
                    .revoke_token_for_client(token, client.id)
                    .await
                    .unwrap_or(false)
                {
                    let _ = passport
                        .revoke_refresh_token_for_client(token, client.id)
                        .await;
                }
            }
        }
    }
    Ok((StatusCode::OK, Json(json!({}))).into_response())
}

/// The introspection form body.
#[laravel::input]
#[validate(anyone)]
pub struct IntrospectForm {
    /// The token to introspect.
    pub token: Option<String>,
    /// The client ID (or HTTP Basic auth).
    pub client_id: Option<String>,
    /// The client secret (or HTTP Basic auth).
    pub client_secret: Option<String>,
    /// The client assertion type (RFC 7523).
    pub client_assertion_type: Option<String>,
    /// The client assertion JWT (RFC 7523).
    pub client_assertion: Option<String>,
}

/// Introspect a token (RFC 7662). Client authentication is required:
/// only the client a token was issued to may ask about it. The
/// response carries `Cache-Control: no-store`.
pub async fn introspect(passport: Inject<Passport>, request: Request) -> laravel::Result<Response> {
    let form = match request.parse::<IntrospectForm>() {
        Ok(form) => form,
        Err(_) => {
            return Ok(no_store(oauth_error_code(
                400,
                "invalid_request",
                "the request body couldn't be parsed",
            )));
        }
    };
    if !has_client_credentials(
        &request,
        form.client_id.as_deref(),
        form.client_assertion.as_deref(),
    ) {
        return Ok(no_store(oauth_error_code(
            401,
            "invalid_client",
            "client authentication is required",
        )));
    }
    let client = match authenticate_client_http(
        &passport,
        &request,
        form.client_id.as_deref(),
        form.client_secret.as_deref(),
        form.client_assertion_type.as_deref(),
        form.client_assertion.as_deref(),
    )
    .await
    {
        Ok(client) => client,
        Err(response) => return Ok(no_store(response)),
    };
    let Some(token) = form.token.as_deref() else {
        return Ok(no_store(oauth_error_code(
            400,
            "invalid_request",
            "token is required",
        )));
    };
    let mut introspection = match passport.introspect(token).await {
        Ok(introspection) => introspection,
        Err(error) => {
            return Ok(no_store(oauth_error(&PassportError::Storage(
                error.to_string(),
            ))));
        }
    };
    // A token only answers to its own client — unless the calling
    // client is a resource server, which may introspect any token
    // (a separate resource server validating tokens). A resource
    // server must check the `aud` and `scope` in the response
    // itself before accepting a token.
    if introspection.active && introspection.client_id != Some(client.id) {
        if client.resource_server {
            // Cross-client introspection by a resource server:
            // audit it, so the trail shows who read whose token.
            passport
                .record_audit(
                    "cross_client_introspection",
                    Some(client.id),
                    introspection.user_id,
                    None,
                    serde_json::json!({"token_client_id": introspection.client_id}),
                )
                .await;
        } else {
            introspection = crate::passport::Introspection {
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
            };
        }
    }
    Ok(no_store(
        (StatusCode::OK, Json(introspection)).into_response(),
    ))
}

/// The RP-initiated logout query (OIDC RP-Initiated Logout §2).
#[laravel::query]
pub struct LogoutQuery {
    /// The ID token of the session to end, when the RP has one.
    pub id_token_hint: Option<String>,
    /// Where to send the user back after logout.
    pub post_logout_redirect_uri: Option<String>,
    /// Opaque value the RP wants echoed back.
    pub state: Option<String>,
}

/// RP-initiated logout (OIDC RP-Initiated Logout §2): validate the
/// `id_token_hint` (signature, issuer, audience, expiry — it must
/// be an ID token this server issued), revoke the user's tokens for
/// that client, end the OP session, notify the client's
/// back-channel logout URI (best-effort), then redirect to the
/// registered `post_logout_redirect_uri` with `state`, or show the
/// logged-out page (which renders front-channel logout iframes). An
/// unknown `post_logout_redirect_uri` is rejected: the page is shown
/// instead, never a redirect to an unregistered URI.
pub async fn logout(
    session: Session,
    passport: Inject<Passport>,
    laravel::http::Query(query): laravel::http::Query<LogoutQuery>,
    request: Request,
) -> laravel::Result<Response> {
    let mut client: Option<crate::models::Client> = None;
    let mut user_id: Option<i64> = None;
    if let Some(hint) = query.id_token_hint.as_deref() {
        if let Ok(claims) = passport.verify_jwt::<crate::passport::IdTokenClaims>(hint) {
            if let (Ok(user), Ok(client_id)) =
                (claims.sub.parse::<i64>(), claims.aud.parse::<i64>())
            {
                user_id = Some(user);
                client = passport.find_client(client_id).await?;
            }
        }
    }
    // An `id_token_hint` names a user; it does not authenticate
    // one. Revoking tokens, ending the session, notifying the
    // client, and honoring the post-logout redirect all require
    // the browser session to belong to the hinted user —
    // otherwise anyone holding a leaked ID token (they are not
    // secret) could log the victim out everywhere, and a
    // cross-site GET could do it to whoever is signed in.
    let session_user = current_user_id(&session);
    let confirmed = match (user_id, session_user) {
        (Some(hint_user), Some(session_user)) => hint_user == session_user,
        _ => false,
    };
    if !confirmed {
        client = None;
        user_id = None;
    }
    // Same-user logout CSRF: a cross-site top-level GET (an
    // `<img>` or a link on an attacker's page, carrying a leaked
    // `id_token_hint` for the signed-in user) must not end the
    // session or revoke tokens. `Sec-Fetch-Site: cross-site`
    // gets a confirmation page instead; its link is same-origin,
    // so a user who really came from the RP confirms with one
    // click and the RP-initiated flow still completes.
    // Same-site, same-origin, `none` (typed/bookmarked), and
    // absent (older browsers, non-browser RPs) proceed as before.
    if confirmed && logout_confirmation_required(request.header("sec-fetch-site")) {
        let mut params: Vec<(&str, &str)> = Vec::new();
        if let Some(hint) = query.id_token_hint.as_deref() {
            params.push(("id_token_hint", hint));
        }
        if let Some(redirect) = query.post_logout_redirect_uri.as_deref() {
            params.push(("post_logout_redirect_uri", redirect));
        }
        if let Some(state) = query.state.as_deref() {
            params.push(("state", state));
        }
        let href = html_escape(&append_query(
            &format!("{}/logout", passport.prefix()),
            &params,
        ));
        return Ok(laravel::axum::response::Html(format!(
            "<!doctype html><html><head><title>Confirm logout</title></head><body><main><h1>Confirm logout</h1><p>Another site asked to sign you out. <a href=\"{href}\">Confirm logout</a> to continue.</p></main></body></html>"
        ))
        .into_response());
    }
    if let (Some(user_id), Some(client)) = (user_id, client.as_ref()) {
        passport
            .revoke_tokens_for_user_client(user_id, client.id)
            .await?;
        passport
            .record_audit(
                "logout",
                Some(client.id),
                Some(user_id),
                None,
                serde_json::json!({}),
            )
            .await;
        // End the OP session too: the user is signed out here, not
        // just at the client — the next authorize request sends them
        // to log in again. A failed invalidation is logged, never
        // fatal: the tokens are already revoked.
        if let Err(error) = session.invalidate() {
            log::warn!("passport: could not invalidate the session on logout: {error}");
        }
        // Back-channel logout (OIDC Back-Channel Logout §2.6):
        // POST the signed logout_token to the client's URI.
        // Best-effort, short timeout — a failed delivery is logged,
        // never fatal to the logout.
        if let Some(uri) = client.backchannel_logout_uri.as_deref() {
            if let Ok(logout_token) = passport.backchannel_logout_token(client.id, user_id, None) {
                let result = crate::passport::server_fetch_client()
                    .post(uri)
                    .form(vec![("logout_token", logout_token)])
                    .timeout(std::time::Duration::from_secs(5))
                    .await;
                if let Err(error) = result {
                    log::warn!("passport: back-channel logout to {uri} failed: {error}");
                }
            }
        }
        if let Some(redirect_uri) = query.post_logout_redirect_uri.as_deref() {
            if client
                .post_logout_redirect_uris
                .iter()
                .any(|uri| uri == redirect_uri)
            {
                let mut params: Vec<(&str, &str)> = Vec::new();
                if let Some(state) = query.state.as_deref() {
                    if !state.is_empty() {
                        params.push(("state", state));
                    }
                }
                return Ok(Redirect::to(append_query(redirect_uri, &params)).into_response());
            }
            log::warn!(
                "passport: post_logout_redirect_uri {redirect_uri} is not registered for client {}",
                client.id
            );
        }
    }
    // The logged-out page, with a hidden iframe per registered
    // front-channel logout URI (OIDC Front-Channel Logout §2).
    let opbs = browser_state(&session);
    let _ = opbs;
    let mut iframes = String::new();
    if let Some(client) = client.as_ref() {
        if let Some(uri) = client.frontchannel_logout_uri.as_deref() {
            let src = append_query(uri, &[("iss", passport.issuer()), ("sid", "")]);
            iframes.push_str(&format!(
                "<iframe src=\"{}\" style=\"display:none\"></iframe>\n",
                html_escape(&src)
            ));
        }
    }
    Ok(laravel::axum::response::Html(format!(
        "<!doctype html><html><head><title>Logged out</title></head><body><main><h1>You are logged out</h1><p>You have been signed out.</p>{iframes}</main></body></html>"
    ))
    .into_response())
}

/// Whether a logout GET must ask for confirmation first: only a
/// cross-site fetch (`Sec-Fetch-Site: cross-site`) is refused the
/// silent path. See the logout handler.
fn logout_confirmation_required(sec_fetch_site: Option<&str>) -> bool {
    sec_fetch_site.is_some_and(|site| site.trim().eq_ignore_ascii_case("cross-site"))
}

/// The OIDC session-management iframe (OIDC Session Management §2):
/// an RP embeds this page and asks it, by `postMessage`, whether
/// the user's session changed. The page answers `changed` or
/// `unchanged` for the `client_id` and `session_state` the RP
/// sends, computing the expected state from the browser-state value
/// in the session — the same formula the authorize response uses
/// (see `session_state_value`). The RP side: embed
/// `{issuer}{prefix}/check_session` in a hidden iframe and post
/// `"<client_id> <session_state>"` to it; it replies with
/// `"<client_id> changed"` or `"<client_id> unchanged"`.
pub async fn check_session(
    session: Session,
    passport: Inject<Passport>,
) -> laravel::Result<Response> {
    let opbs = browser_state(&session);
    let _ = passport;
    Ok(laravel::axum::response::Html(format!(
        "<!doctype html><html><head><title>Session check</title></head><body><script>\n\
        const opbs = {opbs_json};\n\
        async function sessionState(clientId, origin) {{\n\
          const data = new TextEncoder().encode(clientId + ' ' + origin + ' ' + opbs);\n\
          const hash = await crypto.subtle.digest('SHA-256', data);\n\
          return Array.from(new Uint8Array(hash)).map(b => b.toString(16).padStart(2, '0')).join('');\n\
        }}\n\
        window.addEventListener('message', async (event) => {{\n\
          const parts = String(event.data).split(' ');\n\
          if (parts.length !== 2) return;\n\
          const [clientId, received] = parts;\n\
          const expected = await sessionState(clientId, event.origin);\n\
          const status = expected === received ? 'unchanged' : 'changed';\n\
          event.source.postMessage(clientId + ' ' + status, event.origin);\n\
        }});\n\
        </script></body></html>",
        opbs_json = serde_json::to_string(&opbs).unwrap_or_else(|_| "\"\"".into())
    ))
    .into_response())
}

/// The consent-revocation form: which client to forget consent for.
#[laravel::input]
#[validate(anyone)]
pub struct ConsentRevokeForm {
    /// The client whose remembered consent is revoked.
    pub client_id: i64,
}

/// Forget a user's remembered consent for a client, so the next
/// authorization shows the consent screen again. Behind session
/// auth, like the authorize page.
pub async fn consent_revoke(
    session: Session,
    passport: Inject<Passport>,
    Valid(form): Valid<ConsentRevokeForm>,
) -> laravel::Result<Response> {
    let Some(user_id) = current_user_id(&session) else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    passport.revoke_consent(user_id, form.client_id).await?;
    Ok((StatusCode::OK, Json(json!({ "revoked": true }))).into_response())
}

// -- user-facing token management (session auth, JSON API) ------------

/// List the current user's tokens (`GET /oauth/tokens`): personal
/// access tokens and tokens issued to clients for this user, with
/// scopes and expiry. Session auth only — the `Authenticate`
/// middleware the provider attaches is what validates the session.
/// This is a JSON API, not an HTML page: the app builds its own
/// settings UI on top of it.
pub async fn user_tokens(
    session: Session,
    passport: Inject<Passport>,
) -> laravel::Result<Response> {
    let Some(user_id) = current_user_id(&session) else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    let tokens = passport.list_user_tokens(user_id).await?;
    Ok((StatusCode::OK, Json(json!({ "tokens": tokens }))).into_response())
}

/// Revoke one of the current user's tokens
/// (`POST /oauth/tokens/{id}/revoke`). Session auth only — no client
/// credentials needed. Another user's token id reads as "not found".
pub async fn user_token_revoke(
    session: Session,
    passport: Inject<Passport>,
    laravel::routing::Params(id): laravel::routing::Params<String>,
) -> laravel::Result<Response> {
    let Some(user_id) = current_user_id(&session) else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    let revoked = passport.revoke_user_token(user_id, &id).await?;
    if revoked {
        Ok((StatusCode::OK, Json(json!({ "revoked": true }))).into_response())
    } else {
        Ok((StatusCode::NOT_FOUND, Json(json!({ "revoked": false }))).into_response())
    }
}

/// List the clients the current user has authorized
/// (`GET /oauth/authorized-apps`), with the scopes granted and when.
pub async fn authorized_apps(
    session: Session,
    passport: Inject<Passport>,
) -> laravel::Result<Response> {
    let Some(user_id) = current_user_id(&session) else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    let apps = passport.list_authorized_clients(user_id).await?;
    Ok((StatusCode::OK, Json(json!({ "authorized_apps": apps }))).into_response())
}

/// Revoke an authorized app (`POST
/// /oauth/authorized-apps/{client_id}/revoke`): every token for that
/// client+user, and the remembered consent for the client.
pub async fn authorized_app_revoke(
    session: Session,
    passport: Inject<Passport>,
    laravel::routing::Params(client_id): laravel::routing::Params<i64>,
) -> laravel::Result<Response> {
    let Some(user_id) = current_user_id(&session) else {
        return Ok(Redirect::to(passport.login_url()).into_response());
    };
    let revoked = passport.revoke_authorized_app(user_id, client_id).await?;
    Ok((
        StatusCode::OK,
        Json(json!({ "revoked": true, "tokens_revoked": revoked })),
    )
        .into_response())
}

/// A client as JSON, for the registration (RFC 7592) and admin
/// endpoints. The secret is never included.
fn client_json(client: &crate::models::Client) -> serde_json::Value {
    json!({
        "client_id": client.id.to_string(),
        "client_name": client.name,
        "redirect_uris": client.redirect_uris,
        "grant_types": client.grant_types,
        "response_types": client.response_types,
        "scope": client.allowed_scopes.as_ref().map(|scopes| scopes.join(" ")),
        "token_endpoint_auth_method": client.token_endpoint_auth_method,
        "jwks_uri": client.jwks_uri,
        "sector_identifier_uri": client.sector_identifier_uri,
        "frontchannel_logout_uri": client.frontchannel_logout_uri,
        "backchannel_logout_uri": client.backchannel_logout_uri,
        "post_logout_redirect_uris": client.post_logout_redirect_uris,
    })
}

/// The dynamic registration form (RFC 7591). Redirect URIs (and
/// the other list fields) are space- or comma-separated strings —
/// the form body has no arrays.
#[laravel::input]
pub struct RegisterForm {
    /// The client's display name.
    pub client_name: Option<String>,
    /// The redirect URIs, space- or comma-separated. Required.
    pub redirect_uris: Option<String>,
    /// The grant types, space- or comma-separated.
    pub grant_types: Option<String>,
    /// The response types, space- or comma-separated.
    pub response_types: Option<String>,
    /// The scopes, space-delimited.
    pub scope: Option<String>,
    /// The token endpoint auth method (`none` = public client).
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
    /// The post-logout redirect URIs, space- or comma-separated.
    pub post_logout_redirect_uris: Option<String>,
}

/// Dynamic client registration (RFC 7591): a public endpoint — no
/// initial access token is required. When
/// `registration_requires_token` is configured, a bearer token from
/// config gates it instead. Apps that need a gated registry should
/// put this route behind their own check or set that config.
pub async fn register(passport: Inject<Passport>, request: Request) -> laravel::Result<Response> {
    if passport.registration_requires_token()
        && !passport.registration_token_valid(request.bearer_token())
    {
        return Ok(oauth_error_code(
            401,
            "invalid_client",
            "dynamic registration requires a bearer token",
        ));
    }
    let form = match request.parse::<RegisterForm>() {
        Ok(form) => form,
        Err(_) => {
            return Ok(oauth_error_code(
                400,
                "invalid_request",
                "the request body couldn't be parsed",
            ));
        }
    };
    let Some(redirect_uris) = form.redirect_uris.as_deref().map(split_scopes) else {
        return Ok(oauth_error_code(
            400,
            "invalid_request",
            "redirect_uris is required",
        ));
    };
    let params = crate::passport::ClientRegistration {
        client_name: form.client_name,
        redirect_uris,
        grant_types: form.grant_types.as_deref().map(split_scopes),
        response_types: form.response_types.as_deref().map(split_scopes),
        scope: form.scope,
        token_endpoint_auth_method: form.token_endpoint_auth_method,
        jwks_uri: form.jwks_uri,
        jwks: form.jwks,
        sector_identifier_uri: form.sector_identifier_uri,
        frontchannel_logout_uri: form.frontchannel_logout_uri,
        backchannel_logout_uri: form.backchannel_logout_uri,
        post_logout_redirect_uris: form.post_logout_redirect_uris.as_deref().map(split_scopes),
    };
    match passport.register_client(params).await {
        Ok(registration) => Ok((
            StatusCode::CREATED,
            Json(json!({
                "client_id": registration.client_id.to_string(),
                "client_secret": registration.client_secret,
                "client_id_issued_at": registration.client_id_issued_at,
                "client_secret_expires_at": registration.client_secret_expires_at,
                "registration_access_token": registration.registration_access_token,
                "registration_client_uri": registration.registration_client_uri,
            })),
        )
            .into_response()),
        Err(error) => Ok(oauth_error_code(400, "invalid_request", &error.to_string())),
    }
}

/// The registration access token for a request, when the caller
/// presented one — and the client it belongs to, when it belongs to
/// `client_id`.
async fn registration_client(
    passport: &Passport,
    request: &Request,
    client_id: i64,
) -> Option<crate::models::Client> {
    let token = request.bearer_token()?;
    let client = passport.client_for_registration_token(token).await.ok()??;
    if client.id != client_id {
        return None;
    }
    Some(client)
}

/// Read a dynamically registered client (RFC 7592): the
/// registration access token, as a bearer token, must belong to
/// this client.
pub async fn register_get(
    passport: Inject<Passport>,
    laravel::routing::Params(client_id): laravel::routing::Params<i64>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(client) = registration_client(&passport, &request, client_id).await else {
        return Ok(oauth_error_code(
            401,
            "invalid_client",
            "a registration access token for this client is required",
        ));
    };
    Ok((StatusCode::OK, Json(client_json(&client))).into_response())
}

/// Update a dynamically registered client (RFC 7592).
pub async fn register_update(
    passport: Inject<Passport>,
    laravel::routing::Params(client_id): laravel::routing::Params<i64>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(client) = registration_client(&passport, &request, client_id).await else {
        return Ok(oauth_error_code(
            401,
            "invalid_client",
            "a registration access token for this client is required",
        ));
    };
    let form = match request.parse::<RegisterForm>() {
        Ok(form) => form,
        Err(_) => {
            return Ok(oauth_error_code(
                400,
                "invalid_request",
                "the request body couldn't be parsed",
            ));
        }
    };
    let redirect_uris = form.redirect_uris.as_deref().map(split_scopes);
    let mut client = match passport
        .update_registered_client_with_options(
            client.id,
            form.client_name,
            redirect_uris,
            form.token_endpoint_auth_method,
            form.grant_types.as_deref().map(split_scopes),
            form.response_types.as_deref().map(split_scopes),
            form.scope.as_deref().map(split_scopes),
        )
        .await
    {
        Ok(client) => client,
        Err(error) => {
            return Ok(oauth_error_code(400, "invalid_request", &error.to_string()));
        }
    };
    if form.jwks_uri.is_some() || form.jwks.is_some() {
        client = match passport
            .set_client_jwks(client.id, form.jwks_uri, form.jwks)
            .await
        {
            Ok(client) => client,
            Err(error) => {
                return Ok(oauth_error_code(400, "invalid_request", &error.to_string()));
            }
        };
    }
    if form.frontchannel_logout_uri.is_some()
        || form.backchannel_logout_uri.is_some()
        || form.post_logout_redirect_uris.is_some()
    {
        let post_logout = form
            .post_logout_redirect_uris
            .as_deref()
            .map(split_scopes)
            .unwrap_or_else(|| client.post_logout_redirect_uris.clone());
        client = match passport
            .set_client_logout_uris(
                client.id,
                form.frontchannel_logout_uri
                    .or(client.frontchannel_logout_uri.clone()),
                form.backchannel_logout_uri
                    .or(client.backchannel_logout_uri.clone()),
                post_logout,
            )
            .await
        {
            Ok(client) => client,
            Err(error) => {
                return Ok(oauth_error_code(400, "invalid_request", &error.to_string()));
            }
        };
    }
    Ok((StatusCode::OK, Json(client_json(&client))).into_response())
}

/// Delete a dynamically registered client (RFC 7592): revoke it
/// and its tokens.
pub async fn register_delete(
    passport: Inject<Passport>,
    laravel::routing::Params(client_id): laravel::routing::Params<i64>,
    request: Request,
) -> laravel::Result<Response> {
    let Some(client) = registration_client(&passport, &request, client_id).await else {
        return Ok(oauth_error_code(
            401,
            "invalid_client",
            "a registration access token for this client is required",
        ));
    };
    passport.delete_registered_client(client.id).await?;
    Ok((StatusCode::OK, Json(json!({}))).into_response())
}

/// The CIBA backchannel authorization request (CIBA Core §7.1).
#[laravel::input]
pub struct BcAuthorizeForm {
    /// The client ID (or HTTP Basic auth).
    pub client_id: Option<String>,
    /// The client secret (or HTTP Basic auth).
    pub client_secret: Option<String>,
    /// The client assertion type (RFC 7523).
    pub client_assertion_type: Option<String>,
    /// The client assertion JWT (RFC 7523).
    pub client_assertion: Option<String>,
    /// The scopes being asked for, space-delimited.
    pub scope: Option<String>,
    /// The token the client presents when the server notifies it.
    pub client_notification_token: Option<String>,
    /// Where the server POSTs the decision notification.
    pub client_notification_endpoint: Option<String>,
    /// The `acr_values` requested.
    pub acr_values: Option<String>,
    /// The hint identifying the user.
    pub login_hint: Option<String>,
    /// The message the user should see on their device.
    pub binding_message: Option<String>,
    /// The user code the user types.
    pub user_code: Option<String>,
    /// How long the request lives, in seconds (at most 600).
    pub requested_expiry: Option<u64>,
}

/// Start a CIBA flow (OpenID Connect CIBA Core §7.1): the client
/// asks for a backchannel authentication, and gets an
/// `auth_req_id` to poll the token endpoint with. The user is
/// authenticated out-of-band by the app's CIBA authenticator hook
/// (see `Passport::set_ciba_authenticator`) — with no hook, the
/// request stays pending until it expires.
pub async fn bc_authorize(
    passport: Inject<Passport>,
    request: Request,
) -> laravel::Result<Response> {
    let form = match request.parse::<BcAuthorizeForm>() {
        Ok(form) => form,
        Err(_) => {
            return Ok(no_store(oauth_error_code(
                400,
                "invalid_request",
                "the request body couldn't be parsed",
            )));
        }
    };
    let client = match authenticate_client_http(
        &passport,
        &request,
        form.client_id.as_deref(),
        form.client_secret.as_deref(),
        form.client_assertion_type.as_deref(),
        form.client_assertion.as_deref(),
    )
    .await
    {
        Ok(client) => client,
        Err(response) => return Ok(response),
    };
    let scopes = form.scope.as_deref().map(split_scopes).unwrap_or_default();
    match passport
        .create_ciba_request(
            &client,
            &scopes,
            form.login_hint,
            form.binding_message,
            form.user_code,
            form.client_notification_token,
            form.client_notification_endpoint,
            form.requested_expiry,
        )
        .await
    {
        Ok((auth_req_id, expires_in, interval)) => Ok(no_store(
            (
                StatusCode::OK,
                Json(json!({
                    "auth_req_id": auth_req_id,
                    "expires_in": expires_in,
                    "interval": interval,
                })),
            )
                .into_response(),
        )),
        Err(error) => Ok(no_store(oauth_error(&error))),
    }
}

/// The admin API's query string: filters and pagination.
#[laravel::query]
pub struct AdminQuery {
    /// Only tokens/events for this client.
    pub client_id: Option<i64>,
    /// Only tokens/events for this user.
    pub user_id: Option<i64>,
    /// Only audit events with this name.
    pub event: Option<String>,
    /// The page number (1-based).
    pub page: Option<u64>,
    /// The page size.
    pub per_page: Option<u64>,
}

/// The admin API's gate: the API must be enabled (flag on AND a
/// token set) and the bearer token must match. Anything else is a
/// 404 — the API's existence is not advertised to unauthenticated
/// callers.
fn admin_gate(passport: &Passport, request: &Request) -> Option<Response> {
    if passport.admin_token_valid(request.bearer_token()) {
        None
    } else {
        Some((StatusCode::NOT_FOUND, Json(json!({ "error": "not_found" }))).into_response())
    }
}

fn admin_page(query: &AdminQuery) -> (u64, u64) {
    let page = query.page.unwrap_or(1).max(1);
    let per_page = query.per_page.unwrap_or(20).clamp(1, 100);
    (page, per_page)
}

/// List clients (admin API).
pub async fn admin_clients(
    passport: Inject<Passport>,
    laravel::http::Query(query): laravel::http::Query<AdminQuery>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(response) = admin_gate(&passport, &request) {
        return Ok(response);
    }
    let (page, per_page) = admin_page(&query);
    let clients = passport
        .admin_clients(per_page, (page - 1) * per_page)
        .await?;
    Ok((
        StatusCode::OK,
        Json(json!({
            "page": page,
            "per_page": per_page,
            "clients": clients.iter().map(client_json).collect::<Vec<_>>(),
        })),
    )
        .into_response())
}

/// List tokens (admin API), optionally filtered by client or user.
pub async fn admin_tokens(
    passport: Inject<Passport>,
    laravel::http::Query(query): laravel::http::Query<AdminQuery>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(response) = admin_gate(&passport, &request) {
        return Ok(response);
    }
    let (page, per_page) = admin_page(&query);
    let tokens = passport
        .admin_tokens(
            query.client_id,
            query.user_id,
            per_page,
            (page - 1) * per_page,
        )
        .await?;
    Ok((
        StatusCode::OK,
        Json(json!({
            "page": page,
            "per_page": per_page,
            "tokens": tokens,
        })),
    )
        .into_response())
}

/// Statistics (admin API).
pub async fn admin_stats(
    passport: Inject<Passport>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(response) = admin_gate(&passport, &request) {
        return Ok(response);
    }
    Ok((StatusCode::OK, Json(passport.admin_stats().await?)).into_response())
}

/// Audit rows (admin API), with the same filters as
/// `Passport::list_audit_events`.
pub async fn admin_audit(
    passport: Inject<Passport>,
    laravel::http::Query(query): laravel::http::Query<AdminQuery>,
    request: Request,
) -> laravel::Result<Response> {
    if let Some(response) = admin_gate(&passport, &request) {
        return Ok(response);
    }
    let (page, per_page) = admin_page(&query);
    let events = passport
        .list_audit_events_paged(
            crate::passport::AuditFilter {
                event: query.event.clone(),
                client_id: query.client_id,
                user_id: query.user_id,
            },
            per_page,
            (page - 1) * per_page,
        )
        .await?;
    Ok((
        StatusCode::OK,
        Json(json!({
            "page": page,
            "per_page": per_page,
            "events": events,
        })),
    )
        .into_response())
}
