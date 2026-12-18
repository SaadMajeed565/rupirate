//! Tests for the `verify-only` feature: a resource server that
//! validates tokens with no database, no server code, and no
//! framework. This file is compiled only with the feature on —
//! `cargo test -p rupirate-passport --features verify-only --test verify_only`.
//! (The default `cargo test` run skips it: the file is empty without
//! the feature, and the server tests live in `tests/package.rs`.)

#![cfg(feature = "verify-only")]

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use rupirate_passport::verify::{IntrospectionClient, JwtVerifier, VerifiedAccessToken};
use serde_json::json;

/// A fresh RSA keypair and its JWKS (one key), as the server would
/// publish it — the test signs its own tokens with the private half.
fn test_key_and_jwks() -> (String, String) {
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::traits::PublicKeyParts as _;
    let private = rsa::PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
    let private_pem = private
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string();
    let public = rsa::PublicKey::from(&private);
    let n = URL_SAFE_NO_PAD.encode(public.n_bytes());
    let e = URL_SAFE_NO_PAD.encode(public.e_bytes());
    let kid = {
        use sha2::Digest as _;
        let canonical = format!("{{\"e\":\"{e}\",\"kty\":\"RSA\",\"n\":\"{n}\"}}");
        URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(canonical.as_bytes()))
    };
    let jwks =
        json!({ "keys": [{ "kty": "RSA", "use": "sig", "kid": kid, "n": n, "e": e }] }).to_string();
    (private_pem, jwks)
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Sign a JWT access token's claims with the test key.
fn sign_access_token(private_pem: &str, claims: serde_json::Value) -> String {
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(private_pem.as_bytes()).unwrap();
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    // The kid is the JWKS key's kid (recomputed by the caller when
    // needed); here the test uses the only key, so any kid works —
    // the verifier falls back to trying every key.
    header.kid = Some("test".to_string());
    jsonwebtoken::encode(&header, &claims, &key).unwrap()
}

fn access_claims(issuer: &str, exp_offset: i64) -> serde_json::Value {
    json!({
        "iss": issuer,
        "sub": "7",
        "client_id": "42",
        "scope": "read",
        "exp": now_secs() + exp_offset,
        "iat": now_secs(),
        "jti": "test-jti-1",
    })
}

#[test]
fn verifier_accepts_a_token_signed_by_the_server_key() {
    let (private_pem, jwks) = test_key_and_jwks();
    let verifier = JwtVerifier::from_jwks_json(&jwks)
        .unwrap()
        .with_issuer("https://auth.example.com");
    let token = sign_access_token(
        &private_pem,
        access_claims("https://auth.example.com", 3600),
    );
    let claims: VerifiedAccessToken = verifier.verify_access_token(&token).unwrap();
    assert_eq!(claims.client_id, "42");
    assert_eq!(claims.sub.as_deref(), Some("7"));
    assert_eq!(claims.scope, "read");
}

#[test]
fn verifier_rejects_bad_signature_wrong_issuer_and_expired() {
    let (private_pem, jwks) = test_key_and_jwks();
    let verifier = JwtVerifier::from_jwks_json(&jwks)
        .unwrap()
        .with_issuer("https://auth.example.com");
    let good = sign_access_token(
        &private_pem,
        access_claims("https://auth.example.com", 3600),
    );
    // A tampered signature.
    let tampered = format!("{}x", &good[..good.len() - 1]);
    assert!(verifier.verify_access_token(&tampered).is_err());
    // The wrong issuer.
    let wrong_issuer = sign_access_token(
        &private_pem,
        access_claims("https://other.example.com", 3600),
    );
    assert!(verifier.verify_access_token(&wrong_issuer).is_err());
    // An expired token.
    let expired = sign_access_token(&private_pem, access_claims("https://auth.example.com", -10));
    assert!(matches!(
        verifier.verify_access_token(&expired),
        Err(rupirate_passport::verify::VerifyError::Expired)
    ));
    // A JWKS with no usable keys is an error at construction.
    assert!(JwtVerifier::from_jwks_json(r#"{"keys": []}"#).is_err());
    assert!(JwtVerifier::from_jwks_json("not json").is_err());
}

/// A one-shot HTTP server that answers a single request with
/// `body`, for the introspection client test.
fn one_shot_server(body: &str) -> (u16, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = body.to_string();
    let handle = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 4096];
        let _ = stream.read(&mut buffer);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    });
    (port, handle)
}

#[test]
fn introspection_client_reads_active_and_inactive() {
    let (port, handle) = one_shot_server(
        r#"{"active": true, "client_id": 42, "user_id": 7, "scope": "read", "exp": 9999999999, "token_type": "Bearer"}"#,
    );
    let client = IntrospectionClient::new(
        &format!("http://127.0.0.1:{port}/oauth/introspect"),
        "resource-server",
        "secret",
    );
    let result = client.introspect("opaque-token").unwrap();
    assert!(result.active);
    assert_eq!(result.client_id, Some(42));
    assert_eq!(result.user_id, Some(7));
    assert_eq!(result.scope.as_deref(), Some("read"));
    handle.join().unwrap();

    let (port, handle) = one_shot_server(r#"{"active": false}"#);
    let client = IntrospectionClient::new(
        &format!("http://127.0.0.1:{port}/oauth/introspect"),
        "resource-server",
        "secret",
    );
    let result = client.introspect("dead-token").unwrap();
    assert!(!result.active);
    handle.join().unwrap();
}

/// Fix R: when an issuer is configured, a token with NO `iss` claim
/// fails verification instead of slipping past the issuer check.
/// (Decoded as a plain value: the typed access-token claims require
/// `iss` at deserialization, which would mask the validation fix.)
#[test]
fn verifier_rejects_a_token_with_no_issuer_when_one_is_configured() {
    let (private_pem, jwks) = test_key_and_jwks();
    let verifier = JwtVerifier::from_jwks_json(&jwks)
        .unwrap()
        .with_issuer("https://auth.example.com");
    let claims = json!({
        "sub": "7",
        "client_id": "42",
        "scope": "read",
        "exp": now_secs() + 3600,
        "iat": now_secs(),
        "jti": "test-jti-1",
    });
    let token = sign_access_token(&private_pem, claims);
    assert!(verifier.verify::<serde_json::Value>(&token).is_err());
}

/// Fix R: when an audience is configured, a token with NO `aud`
/// claim fails verification instead of slipping past the audience
/// check. (Decoded as a plain value, like the issuer test above.)
#[test]
fn verifier_rejects_a_token_with_no_audience_when_one_is_configured() {
    let (private_pem, jwks) = test_key_and_jwks();
    let verifier = JwtVerifier::from_jwks_json(&jwks)
        .unwrap()
        .with_issuer("https://auth.example.com")
        .with_audience("api.example");
    let token = sign_access_token(
        &private_pem,
        access_claims("https://auth.example.com", 3600),
    );
    assert!(verifier.verify::<serde_json::Value>(&token).is_err());
}
