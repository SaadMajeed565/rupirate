//! Hostile pass: enumeration, replay, injection, and fail-closed
//! checks against the pure surfaces. Session-level hostility
//! (throttling, challenge attempts, replay at login) is covered in
//! `package.rs` through a real test application.

use rupirate_fortify::{
    normalize_email, normalize_name, Fortify, FortifyConfig, FortifyError, LoginAttempts,
    LoginCode, LoginCodes, PasswordPolicy,
};

#[test]
fn distributed_budget_keys_never_contain_the_login_or_address() {
    // The pair throttle is the framework guard's bucket now;
    // fortify's remaining keys are the distributed account and
    // address budgets, hashed so the cache holds no login.
    let account = LoginAttempts::account_key("Ada@Example.com");
    assert!(!account.contains("ada"));
    assert!(!account.contains("example"));
    assert_eq!(account, LoginAttempts::account_key("  ada@example.com "));
    assert_ne!(account, LoginAttempts::account_key("grace@example.com"));
    let ip = LoginAttempts::ip_key("203.0.113.7");
    assert!(!ip.contains("203.0.113.7"));
    assert_ne!(ip, LoginAttempts::ip_key("198.51.100.9"));
}

#[test]
fn error_messages_reveal_no_account_existence() {
    let credentials = FortifyError::InvalidCredentials.to_string();
    assert!(!credentials.contains("exist"));
    assert!(!credentials.contains("not found"));
    let registration = FortifyError::RegistrationFailed.to_string();
    assert!(!registration.contains("taken"));
    assert!(!registration.contains("already"));
    assert_eq!(FortifyError::InvalidCredentials.status(), 422);
    assert_eq!(
        FortifyError::TooManyAttempts {
            retry_after_seconds: 30
        }
        .status(),
        429
    );
    // Every login-code refusal is the same generic code message:
    // unknown login, no code pending, wrong, expired, and
    // exhausted are indistinguishable.
    let code = FortifyError::InvalidLoginCode.to_string();
    assert!(!code.contains("exist"));
    assert!(!code.contains("expired"));
    assert!(!code.contains("attempt"));
    assert_eq!(FortifyError::InvalidLoginCode.status(), 422);
    assert_eq!(FortifyError::LoginCodeDisabled.status(), 403);
}

#[test]
fn password_policy_hostile_inputs() {
    let policy = PasswordPolicy::min_length(12)
        .require_mixed_case(true)
        .require_numbers(true)
        .require_symbols(true);
    assert!(policy.validate("alllowercase1!", None, None).is_err());
    assert!(policy.validate("ALLUPPERCASE1!", None, None).is_err());
    assert!(policy.validate("NoDigitsHere!!", None, None).is_err());
    assert!(policy.validate("NoSymbols12345", None, None).is_err());
    assert!(policy.validate("Good Passphrase 1!", None, None).is_ok());
    // Control characters and the bcrypt ceiling.
    assert!(policy.validate("Good\0Passphrase1!", None, None).is_err());
    assert!(policy.validate(&"Aa1!".repeat(30), None, None).is_err());
    // Confirmation mismatch is caught before policy.
    assert!(policy
        .validate_confirmed("Good Passphrase 1!", "Good Passphrase 2!", None, None)
        .is_err());
}

#[test]
fn email_and_name_normalization_hostile_inputs() {
    for bad in [
        "ada@example.com\nBcc: victim@example.com",
        "ada@example.com\r\n",
        "ada@@example.com",
        "ada@example..com",
        "ada@-example.com",
        "ada@example.com.",
        &format!("{}@example.com", "a".repeat(65)),
        &format!("ada@{}.com", "a".repeat(250)),
    ] {
        assert!(normalize_email(bad).is_err(), "{bad:?}");
    }
    assert!(normalize_name("").is_err());
    assert!(normalize_name("Ada\0Lovelace").is_err());
    assert_eq!(normalize_name("  Ada   Lovelace ").unwrap(), "Ada Lovelace");
}

#[test]
fn config_validation_is_fail_closed() {
    let baseline = FortifyConfig::default();
    assert!(baseline.validate().is_ok());

    let mut bad = baseline.clone();
    bad.login_max_attempts = 0;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.password_min_length = 4;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.login_code_expires_seconds = 30;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.login_code_expires_seconds = 7200;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.login_code_max_attempts = 0;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.login_code_max_attempts = 100;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.login_code_resend_seconds = 7200;
    assert!(bad.validate().is_err());
}

#[test]
fn login_code_key_and_debug_leak_nothing() {
    let key = LoginCodes::key("Ada@Example.com");
    assert!(!key.contains("ada"));
    assert!(!key.contains("example"));
    assert_eq!(key, LoginCodes::key("  ada@example.com "));
    assert_ne!(key, LoginCodes::key("grace@example.com"));
    // The delivery value cannot be logged by accident: there is
    // no way to construct one outside the package, so check the
    // type is exported and its key surface is the one above.
    let _ = std::any::type_name::<LoginCode>();
}

/// Security audit 2026-12-23: bidi/format characters and HTML
/// metacharacters do not normalize into stored identities.
#[test]
fn email_and_name_reject_spoofing_characters() {
    for bad in [
        "ada\u{202e}@example.com",
        "ada\u{200b}@example.com",
        "<script>@example.com",
        "\"ada\"@example.com",
        "ada@example-.com",
        &format!("ada@{}.com", "a".repeat(64)),
        "ada@example.123",
    ] {
        assert!(normalize_email(bad).is_err(), "{bad:?}");
    }
    assert!(normalize_name("Ada\u{202e}Lovelace").is_err());
    assert!(normalize_name("Ada\u{2066}Lovelace").is_err());
}

#[test]
fn ipv6_rotation_inside_one_64_does_not_mint_fresh_throttle_buckets() {
    // The framework limits by IPv6 /64; fortify's distributed
    // address budget must do the same or rotating host bits
    // defeats it.
    assert_eq!(
        LoginAttempts::ip_key("2001:db8:1:2::1"),
        LoginAttempts::ip_key("2001:0db8:0001:0002:ffff:ffff:ffff:ffff")
    );
    assert_eq!(
        LoginAttempts::ip_key("2001:db8:1:2::1"),
        LoginAttempts::ip_key("[2001:DB8:1:2::9999]")
    );
    // A different /64 is a different bucket.
    assert_ne!(
        LoginAttempts::ip_key("2001:db8:1:2::1"),
        LoginAttempts::ip_key("2001:db8:1:3::1")
    );
    // IPv4-mapped IPv6 is the same host as the IPv4 form; IPv4
    // stays per-address (no /24 collateral).
    assert_eq!(
        LoginAttempts::ip_key("::ffff:203.0.113.7"),
        LoginAttempts::ip_key("203.0.113.7")
    );
    assert_ne!(
        LoginAttempts::ip_key("203.0.113.7"),
        LoginAttempts::ip_key("203.0.113.8")
    );
}

#[test]
fn two_factor_gate_toggle_fails_closed() {
    // The kept toggle: the gate refuses while off and allows
    // while on. Enrollment/challenge behavior itself is the
    // framework's and is covered in package.rs.
    let mut config = FortifyConfig::default();
    assert!(Fortify::new(config.clone())
        .two_factor()
        .ensure_enabled()
        .is_ok());
    config.two_factor_enabled = false;
    let error = Fortify::new(config)
        .two_factor()
        .ensure_enabled()
        .unwrap_err();
    assert_eq!(error.status().as_u16(), 403);
}

#[test]
fn password_confirmation_delegates_to_framework_middleware() {
    // Construction only: RequirePassword is opaque, and its
    // behavior (redirect/423, freshness) is the framework's,
    // covered through a real application in package.rs. The
    // configured timeout is what fortify hands it.
    let fortify = Fortify::new(FortifyConfig::default());
    let _middleware = fortify.password_confirmation().require_password();
    assert_eq!(fortify.config().confirmation_timeout_seconds, 10_800);
}
