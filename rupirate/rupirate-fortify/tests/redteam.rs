//! Hostile pass: enumeration, replay, injection, and fail-closed
//! checks against the pure surfaces. Session-level hostility
//! (throttling, challenge attempts, replay at login) is covered in
//! `package.rs` through a real test application.

use rupirate_fortify::{
    normalize_email, normalize_name, FortifyConfig, FortifyError, LoginAttempts, PasswordPolicy,
    RecoveryCodes, StoredTwoFactor, TotpSecret,
};

#[test]
fn login_throttle_key_never_contains_the_login() {
    let key = LoginAttempts::key("Ada@Example.com", "203.0.113.7");
    assert!(!key.contains("ada"));
    assert!(!key.contains("example"));
    assert!(!key.contains("203.0.113.7"));
    // Case and whitespace do not create a fresh bucket.
    assert_eq!(key, LoginAttempts::key("  ada@example.com ", "203.0.113.7"));
    // A different address is a different bucket, so one attacker
    // cannot lock the account for everyone.
    assert_ne!(key, LoginAttempts::key("ada@example.com", "198.51.100.9"));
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
}

#[test]
fn totp_secret_parsing_refuses_weak_and_malformed() {
    assert!(TotpSecret::parse("").is_err());
    assert!(TotpSecret::parse("JBSWY3DPEBLW").is_err()); // too short
    assert!(TotpSecret::parse("!!!!not-base32!!!!").is_err());
    let secret = TotpSecret::generate();
    let parsed = TotpSecret::parse(&secret.expose().to_lowercase()).unwrap();
    assert_eq!(parsed.expose(), secret.expose());
    // Debug never carries the secret.
    assert!(!format!("{secret:?}").contains(secret.expose()));
}

#[test]
fn otpauth_uri_encodes_issuer_and_account() {
    let secret = TotpSecret::generate();
    let uri = secret.otpauth_uri("Evil&secret=HACKED", "a@b.com?x=1#frag");
    assert!(uri.contains("issuer=Evil%26secret%3DHACKED"), "{uri}");
    assert!(!uri.contains("a@b.com?x=1"), "{uri}");
    assert_eq!(uri.matches("secret=").count(), 1, "{uri}");
}

#[test]
fn totp_window_and_replay() {
    let secret = TotpSecret::generate();
    let at = 1_700_000_100u64;
    let previous = secret.code_at(at - 30);
    // Inside the window, the previous step verifies.
    let counter = secret.verify(&previous, at, 1, None).unwrap();
    // Replayed after acceptance, it does not.
    assert!(secret.verify(&previous, at, 1, Some(counter)).is_none());
    // Outside the window, an old code does not verify.
    let old = secret.code_at(at - 300);
    assert!(secret.verify(&old, at, 1, None).is_none());
    // Oversized and padded codes are refused, not trimmed into shape.
    assert!(secret
        .verify(&format!("{}0", secret.code_at(at)), at, 1, None)
        .is_none());
}

#[test]
fn recovery_codes_have_entropy_and_no_plaintext_storage() {
    let codes = RecoveryCodes::generate(8);
    assert_eq!(codes.len(), 8);
    let unique: std::collections::HashSet<_> = codes.iter().collect();
    assert_eq!(unique.len(), 8);
    let hashes = RecoveryCodes::hash_all(&codes);
    for (code, hash) in codes.iter().zip(&hashes) {
        assert!(!hash.contains(code));
        assert_eq!(hash.len(), 64);
    }
    // Typing without the hyphen and in upper case still spends it.
    let typed = codes[0].replace('-', "").to_uppercase();
    assert!(RecoveryCodes::spend(&hashes, &typed).is_some());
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
fn stored_two_factor_malformed_data_is_an_error_not_a_bypass() {
    assert!(StoredTwoFactor::from_json("not json").is_err());
    assert!(StoredTwoFactor::from_json("{}").is_err());
    assert!(StoredTwoFactor::from_json("null").is_err());
    let stored = StoredTwoFactor {
        encrypted_secret: "ciphertext".to_owned(),
        recovery_hashes: vec!["abc".to_owned()],
        confirmed: true,
        last_counter: Some(42),
    };
    let round_trip = StoredTwoFactor::from_json(&stored.to_json().unwrap()).unwrap();
    assert_eq!(round_trip, stored);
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
    bad.two_factor_window = 10;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.recovery_code_count = 1;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.two_factor_max_attempts = 0;
    assert!(bad.validate().is_err());
    let mut bad = baseline.clone();
    bad.issuer = "evil\nissuer".to_owned();
    assert!(bad.validate().is_err());
}
