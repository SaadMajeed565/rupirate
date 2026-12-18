//! Unit tests for the public API. These need nothing beyond what the
//! crate exports, so they live here in `tests/` — not in `src/` —
//! alongside the integration tests in `package.rs`. The crate-internal
//! helpers are covered separately in `src/tests.rs`.
//!
//! This file is compiled only with the `server` feature on.
#![cfg(feature = "server")]

use rupirate_passport::{Passport, PassportConfig, TokenPair};

#[test]
fn token_pair_debug_redacts_both_tokens() {
    // R-M3: TokenPair holds live tokens; its Debug output must never
    // leak them (same hand-written redaction as ClientRow).
    let pair = TokenPair {
        access_token: "LIVE_ACCESS_TOKEN_VALUE".to_string(),
        token_type: "Bearer".to_string(),
        expires_in: 3600,
        refresh_token: Some("LIVE_REFRESH_TOKEN_VALUE".to_string()),
        scope: Some("read".to_string()),
        id_token: None,
        authorization_details: None,
        resource: None,
    };
    let debug = format!("{pair:?}");
    assert!(
        !debug.contains("LIVE_ACCESS_TOKEN_VALUE"),
        "Debug output leaked the access token: {debug}"
    );
    assert!(
        !debug.contains("LIVE_REFRESH_TOKEN_VALUE"),
        "Debug output leaked the refresh token: {debug}"
    );
    assert!(debug.contains("Bearer"));
}

#[test]
fn scope_validation() {
    let passport = Passport::new(PassportConfig {
        routes: true,
        prefix: "/oauth".into(),
        login_url: "/login".into(),
        access_token_minutes: 60,
        refresh_token_minutes: 20160,
        auth_code_minutes: 10,
        personal_token_minutes: 525600,
        scopes: "read,write".into(),
        pkce_mode: "public".into(),
        refresh_reuse_grace_seconds: 10,
        refresh_reuse_revokes_family: true,
        token_rate_limit_per_minute: 60,
        issuer: "http://localhost:8000".into(),
        jwt_private_key_pem: "".into(),
        jwt_public_key_pem: "".into(),
        jwt_additional_public_keys_pem: "".into(),
        secret_encryption_key: "".into(),
        default_scopes: "".into(),
        access_token_format: "opaque".into(),
        device_code_minutes: 10,
        device_verification_uri: "{prefix}/device".into(),
        par_request_seconds: 60,
        subject_type: "public".into(),
        scope_descriptions: "".into(),
        allowed_resources: "".into(),
        registration_requires_token: false,
        registration_token: "".into(),
        admin_api: false,
        client_auth_max_failures: 10,
        client_auth_failure_window_seconds: 900,
        client_auth_lockout_seconds: 900,
        admin_token: "".into(),
    });
    assert!(passport.validate_scopes(&["read".to_owned()]).is_ok());
    assert!(passport.validate_scopes(&["admin".to_owned()]).is_err());
}
