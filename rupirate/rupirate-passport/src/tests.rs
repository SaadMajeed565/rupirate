//! Unit tests for the crate's internals. This file is the only place
//! test code lives inside `src/` — the core files (`models.rs`,
//! `passport.rs`, …) carry no `#[cfg(test)]` blocks. Tests that only
//! need the public API live in `tests/` instead.
//!
//! These tests exercise crate-internal helpers (`hash_token`,
//! `split_scopes`, `constant_time_eq`, `expiry_unix`,
//! `valid_redirect_uri`, `ClientRow`) whose behaviour is not directly
//! observable through the public API: the exact split rules, hash
//! stability, full-length constant-time comparison, lifetime
//! saturation, redirect-URI edge cases, and Debug redaction of the
//! stored secret hash. The same properties are also covered
//! end-to-end by the integration tests in `tests/package.rs` where
//! they surface through the API.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use sha2::{Digest, Sha256};

use crate::jwt::{generate_keypair, jwk_thumbprint, sign_jwt, verify_jwt};
use crate::models::{Client, ClientRow};
use crate::passport::{
    constant_time_eq, expiry_unix, hash_token, split_scopes, valid_client_redirect_uri,
    valid_redirect_uri, valid_server_fetch_uri,
};

#[test]
fn client_row_debug_redacts_the_secret() {
    // L5 (QA): ClientRow holds the client secret; its Debug output
    // must never leak it (same hand-written redaction as the other
    // five secret-bearing types fixed in QA Phase 4).
    let row = ClientRow {
        id: 1,
        user_id: Some(2),
        name: "test-client".to_string(),
        secret: Some("SECRET_CLIENT_VALUE_123".to_string()),
        redirect_uris: "[\"https://example.com/callback\"]".to_string(),
        personal_access_client: false,
        revoked: false,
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
        post_logout_redirect_uris: None,
        tls_client_auth_subject_dn: None,
        secret_encrypted: None,
        skip_consent: None,
        resource_server: None,
    };
    let debug = format!("{row:?}");
    assert!(
        !debug.contains("SECRET_CLIENT_VALUE_123"),
        "Debug output leaked the client secret: {debug}"
    );
    assert!(debug.contains("test-client"));
}

#[test]
fn scopes_split_on_spaces_and_commas() {
    assert_eq!(split_scopes("read write"), vec!["read", "write"]);
    assert_eq!(split_scopes("read,write, read"), vec!["read", "write"]);
    assert_eq!(split_scopes(""), Vec::<String>::new());
}

#[test]
fn token_hashes_are_stable() {
    assert_eq!(hash_token("abc"), hash_token("abc"));
    assert_ne!(hash_token("abc"), hash_token("abd"));
    assert_eq!(hash_token("abc").len(), 64);
}

#[test]
fn pkce_s256_matches_rfc7636() {
    // The RFC 7636 Appendix B example.
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
}

#[test]
fn secret_comparison_is_constant_time_and_full_length() {
    // SECURITY (Phase 3): client secrets and PKCE verifiers must be
    // compared without leaking where they first differ (timing
    // oracle), and over their full length.
    assert!(constant_time_eq(b"abc", b"abc"));
    assert!(constant_time_eq(b"", b""));
    assert!(!constant_time_eq(b"abc", b"abd"));
    assert!(!constant_time_eq(b"abc", b"xbc"));
    assert!(!constant_time_eq(b"abc", b"ab"));
    assert!(!constant_time_eq(b"abc", b"abcd"));
    assert!(!constant_time_eq(b"", b"a"));
}

#[test]
fn expiry_saturates_instead_of_overflowing() {
    // A-L2: an absurd lifetime must clamp, not wrap.
    let (seconds, at) = expiry_unix(1_000_000, u64::MAX);
    assert_eq!(seconds, i64::MAX as u64);
    assert_eq!(at, i64::MAX);
    let (seconds, at) = expiry_unix(1_000_000, 60);
    assert_eq!(seconds, 3600);
    assert_eq!(at, 1_003_600);
}

#[test]
fn redirect_uri_validation() {
    // A-M1 / A-L6: https only (http on loopback), no fragment.
    assert!(valid_redirect_uri("https://app.example/callback"));
    assert!(valid_redirect_uri("https://app.example:8443/cb?x=1"));
    assert!(valid_redirect_uri("http://localhost:3000/callback"));
    assert!(valid_redirect_uri("http://127.0.0.1/callback"));
    assert!(valid_redirect_uri("http://[::1]:8080/callback"));
    assert!(valid_redirect_uri("http://[::1]/callback"));
    assert!(!valid_redirect_uri("http://app.example/callback"));
    assert!(!valid_redirect_uri("https://app.example/callback#section"));
    assert!(!valid_redirect_uri(
        "https://app.example/callback with space"
    ));
    assert!(!valid_redirect_uri("app.example/callback"));
    assert!(!valid_redirect_uri(""));
    assert!(!valid_redirect_uri("javascript:alert(1)"));
    assert!(!valid_redirect_uri(
        "data:text/html,<script>alert(1)</script>"
    ));
    assert!(!valid_redirect_uri("file:///etc/passwd"));
    assert!(!valid_redirect_uri("vbscript:msgbox(1)"));
    assert!(!valid_redirect_uri("myapp://callback"));
    assert!(!valid_redirect_uri("com.example.app:/callback"));
}

#[test]
fn client_redirect_uri_validation() {
    // RFC 8252: a public client may use a reverse-domain custom
    // scheme; a confidential client may not, and bare schemes are
    // rejected for everyone.
    assert!(valid_client_redirect_uri("com.example.app:/callback", true));
    assert!(valid_client_redirect_uri(
        "com.example.app:/callback?state=xyz",
        true
    ));
    assert!(valid_client_redirect_uri(
        "https://app.example/callback",
        true
    ));
    assert!(valid_client_redirect_uri(
        "http://[::1]:8080/callback",
        true
    ));
    assert!(!valid_client_redirect_uri(
        "com.example.app:/callback",
        false
    ));
    assert!(!valid_client_redirect_uri("myapp://callback", true));
    assert!(!valid_client_redirect_uri("myapp://callback", false));
    assert!(!valid_client_redirect_uri(
        "com.example.app:/callback#section",
        true
    ));
    assert!(!valid_client_redirect_uri(
        "com.example.app:/call back",
        true
    ));
    assert!(!valid_client_redirect_uri("javascript:alert(1)", true));
    assert!(!valid_client_redirect_uri("data:text/html,x", true));
    assert!(!valid_client_redirect_uri(
        "http://app.example/callback",
        true
    ));
    assert!(!valid_client_redirect_uri("", true));
    assert!(!valid_client_redirect_uri("com.example.app:", true));
}

#[test]
fn allows_redirect_uri_ignores_loopback_port() {
    // RFC 8252 section 7.3: a loopback redirect URI matches whatever
    // the port, because a native app listens on an ephemeral port.
    // Everything else still needs an exact match.
    let client = Client {
        id: 1,
        user_id: None,
        name: "loopback".into(),
        redirect_uris: vec![
            "http://127.0.0.1:9000/callback".to_string(),
            "https://app.example/callback".to_string(),
            "com.example.app:/callback".to_string(),
        ],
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
    };
    assert!(client.allows_redirect_uri("http://127.0.0.1:9000/callback"));
    assert!(client.allows_redirect_uri("http://127.0.0.1:12345/callback"));
    assert!(client.allows_redirect_uri("http://127.0.0.1/callback"));
    assert!(!client.allows_redirect_uri("http://127.0.0.1:9000/other"));
    assert!(!client.allows_redirect_uri("http://localhost:9000/callback"));
    assert!(client.allows_redirect_uri("https://app.example/callback"));
    assert!(!client.allows_redirect_uri("https://app.example/other"));
    assert!(client.allows_redirect_uri("com.example.app:/callback"));
    assert!(!client.allows_redirect_uri("com.example.app:/other"));
}

#[test]
fn pkce_requirement_follows_mode_and_override() {
    // R-H2: public clients need PKCE by default; confidential ones do
    // not; a per-client override wins over the mode.
    let confidential = Client {
        id: 1,
        user_id: None,
        name: "conf".into(),
        redirect_uris: vec![],
        personal_access_client: false,
        revoked: false,
        has_secret: true,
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
    };
    let public = Client {
        pkce_required: None,
        has_secret: false,
        ..confidential.clone()
    };
    assert!(!confidential.pkce_required("public"));
    assert!(public.pkce_required("public"));
    assert!(confidential.pkce_required("all"));
    assert!(public.pkce_required("all"));
    assert!(!confidential.pkce_required("off"));
    assert!(!public.pkce_required("off"));
    let forced = Client {
        pkce_required: Some(true),
        ..confidential.clone()
    };
    assert!(forced.pkce_required("off"));
    let exempt = Client {
        pkce_required: Some(false),
        ..public.clone()
    };
    assert!(!exempt.pkce_required("all"));
    // A `none` client with a retained secret still requires
    // PKCE: it presents no credential at the token endpoint.
    let none_client = Client {
        token_endpoint_auth_method: Some("none".into()),
        pkce_required: Some(false),
        ..confidential.clone()
    };
    assert!(none_client.pkce_required("off"));
}

// RSA-2048 generation costs ~2s on this machine, so the JWT tests
// share two lazily-generated keypairs instead of generating one per
// test.
fn test_keys() -> &'static crate::jwt::JwtKeys {
    static KEYS: std::sync::OnceLock<crate::jwt::JwtKeys> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| generate_keypair().expect("key generation works"))
}

fn other_test_keys() -> &'static crate::jwt::JwtKeys {
    static KEYS: std::sync::OnceLock<crate::jwt::JwtKeys> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| generate_keypair().expect("key generation works"))
}

#[test]
fn jwt_sign_and_verify_round_trip() {
    use serde::{Deserialize, Serialize};
    #[derive(Debug, Serialize, Deserialize, PartialEq)]
    struct Claims {
        iss: String,
        sub: String,
        exp: i64,
    }
    let keys = test_keys();
    let claims = Claims {
        iss: "http://localhost:8000".to_string(),
        sub: "7".to_string(),
        exp: 9_999_999_999,
    };
    let token = sign_jwt(keys, &claims).expect("signing works");
    // Three dot-separated parts, RS256 header with our kid.
    assert_eq!(token.split('.').count(), 3);
    let header = jsonwebtoken::decode_header(&token).expect("header decodes");
    assert_eq!(header.alg, jsonwebtoken::Algorithm::RS256);
    assert_eq!(header.kid.as_deref(), Some(keys.kid.as_str()));
    let decoded: Claims =
        verify_jwt(keys, &token, Some("http://localhost:8000")).expect("verification works");
    assert_eq!(decoded, claims);
}

/// Fix R: `verify_jwt` with a configured issuer rejects a token
/// that carries no `iss` claim at all.
#[test]
fn jwt_rejects_a_token_with_no_issuer_when_one_is_configured() {
    use serde::{Deserialize, Serialize};
    #[derive(Debug, Serialize, Deserialize, PartialEq)]
    struct Claims {
        sub: String,
        exp: i64,
    }
    let keys = test_keys();
    let claims = Claims {
        sub: "7".to_string(),
        exp: 9_999_999_999,
    };
    let token = sign_jwt(keys, &claims).expect("signing works");
    let result: Result<Claims, _> = verify_jwt(keys, &token, Some("http://localhost:8000"));
    assert!(result.is_err());
}

#[test]
fn jwt_rejects_a_tampered_token_and_a_wrong_key() {
    use serde::{Deserialize, Serialize};
    #[derive(Debug, Serialize, Deserialize)]
    struct Claims {
        iss: String,
        exp: i64,
    }
    let keys = test_keys();
    let other = other_test_keys();
    let token = sign_jwt(
        keys,
        &Claims {
            iss: "http://localhost:8000".to_string(),
            exp: 9_999_999_999,
        },
    )
    .expect("signing works");
    // Tamper with the payload: flip a character in the middle. The
    // replacement must differ from the character already there, or the
    // "tamper" is a no-op and the token still verifies (a 1-in-64 flake).
    let mut tampered = token.clone();
    let middle = tampered.len() / 2;
    let replacement = if tampered.as_bytes()[middle] == b'A' {
        "B"
    } else {
        "A"
    };
    tampered.replace_range(middle..middle + 1, replacement);
    assert!(
        verify_jwt::<Claims>(keys, &tampered, Some("http://localhost:8000")).is_err(),
        "a tampered token must not verify"
    );
    // A token signed by another key must not verify either.
    assert!(
        verify_jwt::<Claims>(other, &token, Some("http://localhost:8000")).is_err(),
        "a token from another key must not verify"
    );
    // A token from the wrong issuer must not verify.
    assert!(
        verify_jwt::<Claims>(keys, &token, Some("https://other.example")).is_err(),
        "a token from the wrong issuer must not verify"
    );
}

#[test]
fn jwt_kid_is_the_jwk_thumbprint() {
    // RFC 7638: the thumbprint is base64url(SHA-256 of the canonical
    // JWK JSON). The kid must be exactly that, and stable.
    let keys = test_keys();
    assert_eq!(keys.kid, jwk_thumbprint(&keys.n, &keys.e));
    assert_eq!(keys.kid.len(), 43, "base64url of 32 bytes is 43 chars");
    assert_ne!(
        keys.kid,
        other_test_keys().kid,
        "each keypair has its own kid"
    );
}

#[test]
fn load_keypair_accepts_pkcs1() {
    // `openssl genrsa` produces PKCS#1 ("BEGIN RSA PRIVATE KEY");
    // a configured key in that form must load, not just PKCS#8
    // ("BEGIN PRIVATE KEY"). The same key in both forms loads to
    // the same keypair.
    use rsa::pkcs1::EncodeRsaPrivateKey as _;
    use rsa::pkcs8::EncodePrivateKey as _;
    let private = rsa::PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
    let pkcs1 = private
        .to_pkcs1_pem(rsa::pkcs1::LineEnding::LF)
        .unwrap()
        .to_string();
    assert!(pkcs1.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
    let keys = crate::jwt::load_keypair(&pkcs1, "").unwrap();
    let pkcs8 = private
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string();
    assert!(pkcs8.starts_with("-----BEGIN PRIVATE KEY-----"));
    let keys8 = crate::jwt::load_keypair(&pkcs8, "").unwrap();
    assert_eq!(keys.kid, keys8.kid);
    assert_eq!(keys.n, keys8.n);
    // Garbage is still refused, with the updated message.
    let error = match crate::jwt::load_keypair("not a key", "") {
        Ok(_) => panic!("garbage should not load as a key"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("PKCS#8 or PKCS#1"));
}

#[test]
fn additional_public_keys_parse_both_formats() {
    // The additional-keys config accepts concatenated PEM blocks or
    // a JSON array of PEM strings.
    let keys = generate_keypair().unwrap();
    let parsed = crate::jwt::parse_additional_public_keys(&keys.public_pem);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].kid, keys.kid);
    let json = serde_json::to_string(&vec![keys.public_pem.clone()]).unwrap();
    let parsed = crate::jwt::parse_additional_public_keys(&json);
    assert_eq!(parsed.len(), 1);
    assert_eq!(crate::jwt::parse_additional_public_keys("").len(), 0);
}

/// Security audit 2026-12-23: the loopback port exception must not
/// swallow userinfo. `http://localhost:123@evil.com/cb` is a URL
/// whose host is evil.com; it must never match a registered
/// loopback redirect URI, or the authorization code is delivered
/// to the attacker.
#[test]
fn loopback_redirect_never_matches_userinfo_or_bad_ports() {
    let client = Client {
        id: 1,
        user_id: None,
        name: "loopback".into(),
        redirect_uris: vec!["http://localhost/callback".to_string()],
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
    };
    assert!(client.allows_redirect_uri("http://localhost:49152/callback"));
    for bad in [
        "http://localhost:123@evil.com/callback",
        "http://localhost@evil.com/callback",
        "http://localhost:abc/callback",
        "http://localhost:99999/callback",
        "http://localhost:0/callback",
        "http://localhost:/callback",
        "http://localhost:123\\@evil.com/callback",
    ] {
        assert!(!client.allows_redirect_uri(bad), "{bad}");
        assert!(!valid_redirect_uri(bad), "{bad}");
    }
    // Authority-shaped holes in the strict validator.
    for bad in [
        "https:///callback",
        "https://?callback",
        "https://app.example@evil.com/callback",
        "https://evil.com\\@app.example/callback",
        "https://app.example:99999/callback",
        "https://app.example:abc/callback",
        "http://localhost:123@evil.com/callback",
    ] {
        assert!(!valid_redirect_uri(bad), "{bad}");
    }
}

/// Security audit 2026-12-23: an empty configured registration
/// token never validates, even against an empty bearer value.
#[test]
fn empty_registration_token_never_validates() {
    let config = crate::config::PassportConfig {
        registration_requires_token: true,
        registration_token: String::new(),
        ..crate::config::PassportConfig::default()
    };
    let passport = crate::passport::Passport::new(config);
    assert!(!passport.registration().token_valid(Some("")));
    assert!(!passport.registration().token_valid(None));
}

/// Security audit 2026-12-23: secret-bearing response types do
/// not leak through Debug.
#[test]
fn dynamic_registration_and_device_codes_redact_debug() {
    let registration = crate::passport::DynamicRegistration {
        client_id: 1,
        client_secret: Some("SECRET_CLIENT_VALUE_123".to_string()),
        client_id_issued_at: 0,
        client_secret_expires_at: 0,
        registration_access_token: "SECRET_REGISTRATION_VALUE_123".to_string(),
        registration_client_uri: "https://example.com/oauth/register/1".to_string(),
    };
    let debug = format!("{registration:?}");
    assert!(!debug.contains("SECRET_CLIENT_VALUE_123"), "{debug}");
    assert!(!debug.contains("SECRET_REGISTRATION_VALUE_123"), "{debug}");

    let device = crate::models::DeviceCodeResponse {
        device_code: "SECRET_DEVICE_VALUE_123".to_string(),
        user_code: "SECRET-USER".to_string(),
        verification_uri: "/oauth/device".to_string(),
        verification_uri_complete: "/oauth/device?user_code=SECRET-USER".to_string(),
        expires_in: 600,
        interval: 5,
    };
    let debug = format!("{device:?}");
    assert!(!debug.contains("SECRET_DEVICE_VALUE_123"), "{debug}");
    assert!(!debug.contains("SECRET-USER"), "{debug}");
}

/// Security audit 2026-12-23: rich authorization details and
/// scope lists are size-bounded before they are stored or echoed.
#[test]
fn authorization_details_and_scopes_are_bounded() {
    let huge = format!(
        "[{{\"type\":\"payment\",\"pad\":\"{}\"}}]",
        "a".repeat(100_000)
    );
    assert!(crate::passport::Passport::validate_authorization_details(&huge).is_err());
    let many: Vec<String> = (0..10_000).map(|i| format!("s{i}")).collect();
    assert!(split_scopes(&many.join(" ")).len() <= 256);
}

#[test]
fn server_fetch_uri_refuses_numeric_and_transition_ssrf() {
    // SECURITY: non-canonical numeric IPv4 and transition IPv6
    // forms embedding a private address used to pass as
    // "hostnames".
    for uri in [
        "https://0x7f000001/jwks.json",
        "https://2130706433/jwks.json",
        "https://0177.0.0.1/jwks.json",
        "https://127.1/jwks.json",
        "https://0/jwks.json",
        "https://0x7f.0.0.1/jwks.json",
        "https://[::127.0.0.1]/jwks.json",
        "https://[::ffff:127.0.0.1]/jwks.json",
        "https://[64:ff9b::a9fe:a9fe]/jwks.json",
        "https://[2002:7f00:1::]/jwks.json",
        "https://[2001:0:4136:e378:8000:63bf:3fff:fdd2]/jwks.json",
        "https://localhost./jwks.json",
        "https://metadata/jwks.json",
        "https://198.18.0.1/jwks.json",
        "https://240.0.0.1/jwks.json",
    ] {
        assert!(!valid_server_fetch_uri(uri), "{uri}");
    }
    for uri in [
        "https://keys.example.com/jwks.json",
        "https://8.8.8.8/jwks.json",
        "https://[2606:4700:4700::1111]/jwks.json",
    ] {
        assert!(valid_server_fetch_uri(uri), "{uri}");
    }
}
