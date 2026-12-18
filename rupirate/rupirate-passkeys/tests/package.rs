mod common;

use common::{passkeys, register, FakeCredential, ORIGIN, RP_ID};
use rupirate_passkeys::{
    Algorithm, AuthenticationOptions, MemoryCredentials, PasskeyError, PasskeyUser, Passkeys,
    PasskeysConfig, RegistrationOptions, UserHandle, UserVerification,
};

#[test]
fn es256_registration_then_discoverable_login() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-es256-0001");
    let (handle, stored) = register(&passkeys, &fake);
    assert_eq!(stored.algorithm, Algorithm::Es256);
    assert_eq!(stored.user_handle, handle.as_str());
    assert!(stored.backup_eligible && stored.backup_state);
    assert_eq!(stored.transports, vec!["internal", "hybrid"]);

    let (options, pending) = passkeys
        .authentication()
        .options(AuthenticationOptions::new())
        .expect("options");
    assert_eq!(options["rpId"], RP_ID);
    assert_eq!(
        options["allowCredentials"].as_array().map(Vec::len),
        Some(0)
    );
    assert_eq!(options["userVerification"], "required");

    let response = fake.authentication_response(&options, Some(&handle));
    assert_eq!(
        rupirate_passkeys::Authentication::credential_id(&response).expect("id"),
        stored.id
    );
    let authenticated = passkeys
        .authentication()
        .finish(pending, &response, &stored)
        .expect("login verifies");
    assert_eq!(authenticated.user_handle, handle.as_str());
    assert!(authenticated.user_verified);
    assert!(authenticated.updated_credential.last_used_at.is_some());
}

#[test]
fn eddsa_registration_then_restricted_login_with_counter() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::eddsa(b"credential-eddsa-0001");
    fake.sign_count = 41;
    let (handle, stored) = register(&passkeys, &fake);
    assert_eq!(stored.algorithm, Algorithm::EdDsa);
    assert_eq!(stored.sign_count, 41);

    let (options, pending) = passkeys
        .authentication()
        .options(AuthenticationOptions::new().allow_credentials(std::slice::from_ref(&stored)))
        .expect("options");
    assert_eq!(options["allowCredentials"][0]["id"], stored.id);
    let response = fake.authentication_response(&options, Some(&handle));
    let authenticated = passkeys
        .authentication()
        .finish(pending, &response, &stored)
        .expect("login verifies");
    assert_eq!(authenticated.updated_credential.sign_count, 42);
}

#[test]
fn registration_options_have_passkey_defaults() {
    let passkeys = passkeys();
    let handle = UserHandle::generate();
    let user = PasskeyUser::new(handle.clone(), "ada@example.com", "Ada").expect("user");
    let (options, _pending) = passkeys
        .registration()
        .options(RegistrationOptions::new(user))
        .expect("options");
    assert_eq!(options["rp"]["id"], RP_ID);
    assert_eq!(options["user"]["id"], handle.as_str());
    assert_eq!(options["attestation"], "none");
    assert_eq!(options["authenticatorSelection"]["residentKey"], "required");
    assert_eq!(
        options["authenticatorSelection"]["userVerification"],
        "required"
    );
    let algs: Vec<i64> = options["pubKeyCredParams"]
        .as_array()
        .expect("params")
        .iter()
        .map(|p| p["alg"].as_i64().expect("alg"))
        .collect();
    assert_eq!(algs, vec![-7, -8]);
    // 32 random bytes, base64url.
    assert_eq!(options["challenge"].as_str().expect("challenge").len(), 43);
}

#[test]
fn user_handles_are_opaque_and_unique() {
    let first = UserHandle::generate();
    let second = UserHandle::generate();
    assert_ne!(first, second);
    assert!(!first.as_str().contains('@'));
    assert!(UserHandle::from_stored(first.as_str()).is_ok());
    // An email or a small integer ID is not a handle.
    assert!(UserHandle::from_stored("ada@example.com").is_err());
    assert!(UserHandle::from_stored("NDI").is_err());
}

#[test]
fn memory_store_enforces_global_uniqueness_and_ownership() {
    let passkeys = passkeys();
    let fake = FakeCredential::es256(b"credential-memory-001");
    let (handle, stored) = register(&passkeys, &fake);
    let store = MemoryCredentials::new();
    store.insert(stored.clone()).expect("insert");
    assert_eq!(
        store.insert(stored.clone()),
        Err(PasskeyError::CredentialAlreadyRegistered)
    );
    assert_eq!(store.for_user(&handle).len(), 1);
    assert_eq!(store.get(&stored.id), Some(stored.clone()));
    let mut moved = stored.clone();
    moved.user_handle = UserHandle::generate().as_str().to_owned();
    assert_eq!(store.update(moved), Err(PasskeyError::UnknownCredential));
    assert!(store.remove(&stored.id));
    assert!(!store.remove(&stored.id));
}

#[test]
fn configuration_validation_fails_closed() {
    let base = PasskeysConfig::default();
    // Unconfigured boots, ceremonies refuse.
    assert!(matches!(Passkeys::from_config(&base), Ok(None)));
    assert_eq!(
        Passkeys::new(&base).err(),
        Some(PasskeyError::NotConfigured)
    );
    let cases = [
        // Half configured.
        ("example.com", ""),
        ("", ORIGIN),
        // Origin outside the RP ID.
        ("example.com", "https://evil.example.net"),
        ("example.com", "https://example.com.evil.net"),
        // Plain HTTP off localhost.
        ("example.com", "http://example.com"),
        // RP ID with scheme, port, or as an IP.
        ("https://example.com", ORIGIN),
        ("example.com:443", ORIGIN),
        ("203.0.113.5", "https://203.0.113.5"),
        // Origin with path or credentials.
        ("example.com", "https://example.com/login"),
        ("example.com", "https://user@example.com"),
    ];
    for (rp_id, origins) in cases {
        let config = PasskeysConfig {
            rp_id: rp_id.to_owned(),
            origins: origins.to_owned(),
            ..PasskeysConfig::default()
        };
        assert!(
            matches!(
                Passkeys::from_config(&config),
                Err(PasskeyError::InvalidConfiguration(_))
            ),
            "rp_id={rp_id} origins={origins} must be refused"
        );
    }
    // Subdomain origins and localhost development are fine.
    for (rp_id, origins) in [
        ("example.com", "https://www.example.com,https://example.com"),
        ("localhost", "http://localhost:3000"),
        ("example.com", "https://example.com:8443"),
    ] {
        let config = PasskeysConfig {
            rp_id: rp_id.to_owned(),
            origins: origins.to_owned(),
            ..PasskeysConfig::default()
        };
        assert!(
            matches!(Passkeys::from_config(&config), Ok(Some(_))),
            "rp_id={rp_id} origins={origins} must be accepted"
        );
    }
}

#[test]
fn ceremony_cannot_weaken_user_verification() {
    let passkeys = passkeys();
    let result = passkeys
        .authentication()
        .options(AuthenticationOptions::new().user_verification(UserVerification::Preferred));
    assert!(matches!(result, Err(PasskeyError::InvalidInput(_))));
}
