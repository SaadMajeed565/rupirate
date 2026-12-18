use std::sync::LazyLock;

use laravel::auth::social::{Email, Error, Profile};
use laravel::http::client::Client;
use serde_json::Value;

/// The provider HTTP client: no redirects, so an access token is
/// never forwarded to wherever a profile endpoint points, and no
/// transport retries. This is the same client the framework's
/// built-in drivers use.
static CLIENT: LazyLock<Client> = LazyLock::new(Client::for_provider);

/// The largest profile response a driver reads. A profile is a few
/// kilobytes; anything bigger is not a profile, and reading it
/// unbounded would let a provider (or a host a base URL was pointed
/// at) exhaust memory with one login.
pub(crate) const MAX_PROFILE_BYTES: usize = 1024 * 1024;

/// Fetches a JSON profile from `url`, sending the access token in the
/// `Authorization` header, never in the URL, so it cannot land in a
/// log line or an error message that quotes the URL.
///
/// Errors name the provider and, when there is one, the HTTP status.
/// They never include the response body, the token, or the URL: an
/// error body is provider-controlled text, and echoing it into a
/// `502` response or a log is how tokens and markup leak.
pub(crate) async fn fetch_json(
    label: &str,
    url: String,
    access_token: &str,
) -> Result<Value, Error> {
    use laravel::stream::StreamExt as _;

    let unreachable = || Error::Provider(format!("couldn't reach {label}'s profile endpoint"));
    let response = CLIENT
        .get(url)
        .token(access_token)
        .accept_json()
        .stream()
        .await
        .map_err(|_| unreachable())?;
    if !response.successful() {
        return Err(Error::Provider(format!(
            "{label}'s profile endpoint answered HTTP {}",
            response.status().as_u16()
        )));
    }
    // Read the body as it arrives and stop at the cap, so a
    // hostile endpoint cannot make the login buffer an unbounded
    // response before the size check runs.
    let mut body = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|_| unreachable())?;
        if body.len() + chunk.len() > MAX_PROFILE_BYTES {
            return Err(Error::Provider(format!(
                "{label}'s profile response is too large"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&body)
        .map_err(|_| Error::Provider(format!("{label}'s profile response isn't valid JSON")))?;
    if !value.is_object() {
        return Err(Error::Provider(format!(
            "{label}'s profile response isn't a JSON object"
        )));
    }
    Ok(value)
}

/// A string field, or `None` when it is missing, not a string, or
/// blank. Blank strings become `None` so a provider cannot hand back
/// an empty name or email that later code treats as present.
pub(crate) fn string_field(value: &Value, name: &str) -> Option<String> {
    value
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty() && text.len() <= 4096)
        .map(str::to_owned)
}

/// The profile ID from a string or number field. IDs are not trimmed
/// into a different ID: a value with surrounding whitespace is kept
/// as sent, but a blank one is no ID at all.
pub(crate) fn id_field(value: &Value, name: &str) -> Option<String> {
    match value.get(name) {
        Some(Value::String(id)) if !id.trim().is_empty() && id.len() <= 512 => Some(id.clone()),
        Some(Value::Number(id)) => Some(id.to_string()),
        _ => None,
    }
}

/// The required profile ID, or the login fails. A profile without a
/// stable ID cannot be matched to an account, so it is never
/// returned half-built.
pub(crate) fn require_id(label: &str, value: &Value, name: &str) -> Result<String, Error> {
    id_field(value, name)
        .ok_or_else(|| Error::Provider(format!("{label}'s profile has no `{name}`")))
}

/// An email field with its verification state. `verified` is passed
/// in by the driver from whatever the provider actually said; a
/// driver that does not know passes `false`, because
/// `User::verified_email` links existing accounts by this address.
pub(crate) fn email_field(value: &Value, name: &str, verified: bool) -> Option<Email> {
    string_field(value, name)
        .filter(|address| plausible_email(address))
        .map(|address| Email { address, verified })
}

/// One address, not a list or a header: a single `@`, non-empty
/// parts, no whitespace or controls, and the RFC 5321 length cap.
/// A provider response that fails this is not an address an
/// account should ever be linked by.
fn plausible_email(address: &str) -> bool {
    if address.len() > 320 || address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    match address.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && !domain.is_empty()
                && !domain.contains('@')
                && !local.starts_with('.')
                && !local.ends_with('.')
                && !domain.starts_with(['.', '-'])
                && !domain.ends_with(['.', '-'])
        }
        None => false,
    }
}

/// An avatar URL field, kept only when it is an `https` URL. A
/// provider response is untrusted input that ends up in an `<img>`
/// tag; a `javascript:` or `data:` value must not survive mapping.
pub(crate) fn avatar_field(value: &Value, name: &str) -> Option<String> {
    string_field(value, name).filter(|url| {
        url.len() <= 2048
            && url.strip_prefix("https://").is_some_and(|rest| {
                !rest.is_empty()
                    && !rest.starts_with(['/', '?', '#'])
                    && !url.chars().any(|c| {
                        c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\')
                    })
            })
    })
}

/// Checks a driver scope list a caller replaced the defaults with.
/// A scope is one token; whitespace inside one would smuggle a
/// second scope into the authorization request.
pub(crate) fn check_scopes(scopes: &[&str]) {
    assert!(!scopes.is_empty(), "a driver needs at least one scope");
    assert!(scopes.len() <= 32, "a driver asks for at most 32 scopes");
    for scope in scopes {
        assert!(
            !scope.is_empty()
                && scope.len() <= 128
                && scope
                    .chars()
                    .all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\\')),
            "invalid scope {scope:?}: a scope is a single printable token"
        );
    }
}

/// Maps an OpenID Connect userinfo response. The framework has a
/// helper for this, but it passes the `picture` claim through
/// unchecked; mapping here keeps the same avatar and email rules
/// as every other driver. `email_verified` counts only as the
/// boolean `true`, never as a truthy string.
// Only the GitLab, LinkedIn, and Twitch drivers map OIDC userinfo;
// `test` keeps the mapping covered at default features.
#[cfg(any(feature = "gitlab", feature = "linkedin", feature = "twitch", test))]
pub(crate) fn map_oidc(label: &str, raw: Value) -> Result<Profile, Error> {
    let id = require_id(label, &raw, "sub")?;
    let verified = raw.get("email_verified").and_then(Value::as_bool) == Some(true);
    let mut mapped = profile(id, raw.clone());
    mapped.name = string_field(&raw, "name");
    mapped.nickname =
        string_field(&raw, "preferred_username").or_else(|| string_field(&raw, "nickname"));
    mapped.email = email_field(&raw, "email", verified);
    mapped.avatar = avatar_field(&raw, "picture");
    Ok(mapped)
}

/// A profile with only an ID and the raw response, for drivers to
/// fill in field by field.
pub(crate) fn profile(id: String, raw: Value) -> Profile {
    Profile {
        id,
        name: None,
        nickname: None,
        email: None,
        avatar: None,
        raw,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn blank_and_wrong_type_fields_are_absent() {
        let value = json!({"name": "  ", "email": 42, "id": "", "n": 7});
        assert_eq!(string_field(&value, "name"), None);
        assert_eq!(string_field(&value, "email"), None);
        assert_eq!(id_field(&value, "id"), None);
        assert_eq!(id_field(&value, "n").as_deref(), Some("7"));
        assert!(require_id("Test", &value, "id").is_err());
    }

    #[test]
    fn avatar_must_be_https() {
        for bad in [
            "javascript:alert(1)",
            "data:image/png;base64,x",
            "http://x/y.png",
            "//x/y",
        ] {
            let value = json!({"avatar": bad});
            assert_eq!(avatar_field(&value, "avatar"), None, "{bad}");
        }
        let value = json!({"avatar": "https://cdn.example.com/a.png"});
        assert_eq!(
            avatar_field(&value, "avatar").as_deref(),
            Some("https://cdn.example.com/a.png")
        );
    }

    #[test]
    fn email_must_be_one_plausible_address() {
        for bad in [
            "ada@example.com, victim@example.com",
            "ada@example.com victim@example.com",
            "ada@@example.com",
            "@example.com",
            "ada@",
            "ada@example.com\r\nBcc: victim@example.com",
        ] {
            let value = json!({"email": bad});
            assert_eq!(email_field(&value, "email", true), None, "{bad:?}");
        }
        let value = json!({"email": "ada@example.com"});
        assert!(email_field(&value, "email", true).unwrap().verified);
    }

    #[test]
    fn oidc_mapping_checks_avatar_and_verified() {
        let mapped = map_oidc(
            "Test",
            json!({
                "sub": "42",
                "name": "Ada",
                "preferred_username": "ada",
                "email": "ada@example.com",
                "email_verified": "true",
                "picture": "javascript:alert(1)"
            }),
        )
        .unwrap();
        assert_eq!(mapped.id, "42");
        assert_eq!(mapped.nickname.as_deref(), Some("ada"));
        assert!(
            !mapped.email.unwrap().verified,
            "only boolean true verifies"
        );
        assert_eq!(mapped.avatar, None);
        assert!(map_oidc("Test", json!({"name": "Ada"})).is_err());
    }

    #[test]
    #[should_panic(expected = "single printable token")]
    fn scope_with_whitespace_is_rejected() {
        check_scopes(&["email admin"]);
    }

    /// The framework HTTP client only runs inside an application
    /// context, as it does during a real login callback.
    async fn fetch_in_app(label: &str, url: String, token: &str) -> Result<Value, Error> {
        let app = laravel::Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create();
        app.scope(async || fetch_json(label, url, token).await)
            .await
    }

    /// Serves one canned HTTP response on loopback and returns its
    /// URL plus the request head the server received.
    async fn serve_once(status: &str, body: Vec<u8>) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let status = status.to_owned();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 8192];
            let read = socket.read(&mut request).await.unwrap();
            let head = String::from_utf8_lossy(&request[..read]).into_owned();
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
            head
        });
        (format!("http://{address}/me"), handle)
    }

    #[tokio::test]
    async fn fetch_sends_the_token_in_the_header_not_the_url() {
        let (url, server) = serve_once("200 OK", br#"{"id":"1"}"#.to_vec()).await;
        let value = fetch_in_app("Test", url, "secret-token-value")
            .await
            .unwrap();
        assert_eq!(value["id"], "1");
        let head = server.await.unwrap();
        assert!(
            head.contains("authorization: Bearer secret-token-value"),
            "{head}"
        );
        let request_line = head.lines().next().unwrap();
        assert!(
            !request_line.contains("secret-token-value"),
            "{request_line}"
        );
    }

    #[tokio::test]
    async fn fetch_errors_echo_neither_body_nor_token() {
        let body = br#"{"error":"bad token secret-token-value <script>"}"#.to_vec();
        let (url, _server) = serve_once("401 Unauthorized", body).await;
        let error = fetch_in_app("Test", url, "secret-token-value")
            .await
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("401"), "{message}");
        assert!(!message.contains("secret-token-value"), "{message}");
        assert!(!message.contains("<script>"), "{message}");
    }

    #[tokio::test]
    async fn fetch_rejects_oversized_and_non_object_bodies() {
        let (url, _server) = serve_once("200 OK", vec![b'x'; MAX_PROFILE_BYTES + 1]).await;
        let error = fetch_in_app("Test", url, "token").await.unwrap_err();
        assert!(error.to_string().contains("too large"), "{error}");

        let (url, _server) = serve_once("200 OK", b"[1,2,3]".to_vec()).await;
        assert!(fetch_in_app("Test", url, "token").await.is_err());

        let (url, _server) = serve_once("200 OK", b"not json".to_vec()).await;
        assert!(fetch_in_app("Test", url, "token").await.is_err());
    }
}
