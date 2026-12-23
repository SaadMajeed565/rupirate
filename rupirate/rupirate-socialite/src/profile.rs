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
        .filter(|text| {
            !text.is_empty()
                && text.len() <= 4096
                && !text.chars().any(|c| {
                    c.is_control()
                        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
                })
        })
        .map(str::to_owned)
}

/// The profile ID from a string or number field. IDs are
/// account-linking keys and get logged, so only one canonical
/// shape survives: a trimmed string with no whitespace or
/// controls (never a whitespace variant of another ID), or a
/// non-negative integer number (never `-1`, `1.5`, or `1e100`
/// minting a distinct identity).
pub(crate) fn id_field(value: &Value, name: &str) -> Option<String> {
    match value.get(name) {
        Some(Value::String(id))
            if !id.is_empty()
                && id.len() <= 255
                && id.trim() == id
                && !id.chars().any(|c| c.is_whitespace() || c.is_control()) =>
        {
            Some(id.clone())
        }
        Some(Value::Number(id)) => id.as_u64().map(|id| id.to_string()),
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
    if address.len() > 320 || !address.is_ascii() {
        return false;
    }
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b))
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && domain
            .rsplit('.')
            .next()
            .is_some_and(|tld| tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// An avatar URL field, kept only when it is an `https` URL. A
/// provider response is untrusted input that ends up in an `<img>`
/// tag; a `javascript:` or `data:` value must not survive mapping.
pub(crate) fn avatar_field(value: &Value, name: &str) -> Option<String> {
    string_field(value, name).filter(|url| {
        url.len() <= 2048
            && url.strip_prefix("https://").is_some_and(|rest| {
                let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
                !authority.is_empty()
                    && !authority.contains('@')
                    && !authority.starts_with('.')
                    && !url.chars().any(|c| {
                        c.is_whitespace()
                            || c.is_control()
                            || matches!(c, '"' | '\'' | '`' | '<' | '>' | '\\')
                    })
                    && !is_private_host(authority)
            })
    })
}

/// Whether an avatar authority names a loopback/private host.
/// Avatars render in browsers, but a private-host URL in a
/// profile is a probe target for whoever renders it server-side.
fn is_private_host(authority: &str) -> bool {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else {
        authority
            .rsplit_once(':')
            .map(|(host, _)| host)
            .unwrap_or(authority)
    }
    .trim_matches(['[', ']'])
    .trim_end_matches('.')
    .to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
    {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => !ipv4_is_public(v4),
        Ok(std::net::IpAddr::V6(v6)) => !ipv6_is_public(v6),
        // Not an address literal: a non-canonical numeric form
        // (`0x7f000001`, `2130706433`, `0177.0.0.1`, `127.1`,
        // `0`) some resolvers still read as an address, or a
        // single-label intranet name, is private for this
        // purpose.
        Err(_) => noncanonical_numeric_host(&host) || !host.contains('.'),
    }
}

/// Whether `host` is a non-canonical numeric IPv4 form (single
/// number, hex, short dotted, leading-zero octets). A canonical
/// dotted quad is judged as an address instead. Local copy of
/// the passport SSRF check.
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
    !(parts.len() == 4
        && parts.iter().all(|part| {
            !part.starts_with("0x")
                && (part.len() == 1 || !part.starts_with('0'))
                && part.parse::<u32>().is_ok_and(|n| n <= 255)
        }))
}

/// The IPv4 embedded in a transition IPv6 form (mapped,
/// translated, compatible, NAT64 well-known prefix, 6to4).
fn embedded_ipv4(v6: std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    let s = v6.segments();
    let from = |hi: u16, lo: u16| {
        std::net::Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8)
    };
    if let Some(v4) = v6.to_ipv4_mapped() {
        return Some(v4);
    }
    if s[0..5] == [0, 0, 0, 0, 0] && s[5] == 0 {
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

fn ipv4_is_public(v4: std::net::Ipv4Addr) -> bool {
    !v4.is_private()
        && !v4.is_loopback()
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

fn ipv6_is_public(v6: std::net::Ipv6Addr) -> bool {
    if let Some(v4) = embedded_ipv4(v6) {
        return ipv4_is_public(v4);
    }
    let s = v6.segments();
    !v6.is_loopback()
        && !v6.is_unspecified()
        && !v6.is_multicast()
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
    fn audit_profile_ids_emails_and_avatars_are_canonical() {
        // IDs are account-linking keys: whitespace/control variants
        // and non-integer numbers must not mint distinct or
        // log-forging identities.
        for bad in [
            json!({"id": " 42"}),
            json!({"id": "42 "}),
            json!({"id": "4\n2"}),
            json!({"id": -1}),
            json!({"id": 1.5}),
            json!({"id": 1e100}),
        ] {
            assert_eq!(id_field(&bad, "id"), None, "{bad}");
        }
        assert_eq!(id_field(&json!({"id": 42}), "id").as_deref(), Some("42"));
        for bad in [
            "ada@localhost",
            "a..b@example.com",
            "ada@exam..ple.com",
            "ada@-example.com",
            "ada@example-.com",
            "ada@example.123",
            "ada,admin@example.com",
        ] {
            assert_eq!(
                email_field(&json!({"email": bad}), "email", true),
                None,
                "{bad}"
            );
        }
        for bad in [
            "https://user:pass@cdn.example.com/a.png",
            "https://cdn.example.com/a.png' onerror='x",
            "https://127.0.0.1/a.png",
            "https://[::1]/a.png",
            // Non-canonical numeric loopback and transition
            // forms embedding a private address.
            "https://0x7f000001/a.png",
            "https://2130706433/a.png",
            "https://0177.0.0.1/a.png",
            "https://127.1/a.png",
            "https://0/a.png",
            "https://[::127.0.0.1]/a.png",
            "https://[64:ff9b::a9fe:a9fe]/a.png",
            "https://[2002:7f00:1::]/a.png",
            "https://localhost./a.png",
        ] {
            assert_eq!(
                avatar_field(&json!({"avatar": bad}), "avatar"),
                None,
                "{bad}"
            );
        }
        // Names cannot carry controls or bidi overrides into logs/UI.
        assert_eq!(
            string_field(&json!({"name": "Ada\u{202e}evil"}), "name"),
            None
        );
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
