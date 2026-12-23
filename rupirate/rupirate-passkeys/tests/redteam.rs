mod common;

use common::{b64, cbor_bytes, cbor_head, cbor_int, cbor_text, passkeys, register, FakeCredential};
use rupirate_passkeys::{
    AuthenticationOptions, PasskeyError, PasskeyUser, PendingAuthentication, RegistrationOptions,
    UserHandle,
};
use serde_json::{json, Value};

fn login_options(passkeys: &rupirate_passkeys::Passkeys) -> (Value, PendingAuthentication) {
    passkeys
        .authentication()
        .options(AuthenticationOptions::new())
        .expect("options")
}

#[test]
fn replayed_response_is_refused() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-replay-001");
    let (handle, stored) = register(&passkeys, &fake);
    let (options, pending) = login_options(&passkeys);
    let response = fake.authentication_response(&options, Some(&handle));
    // Serialize the pending ceremony the way a session would, then
    // consume it twice: the second finish is a replay.
    let saved = pending.to_json().expect("serialize");
    let first = PendingAuthentication::from_json(&saved).expect("restore");
    passkeys
        .authentication()
        .finish(first, &response, &stored)
        .expect("first use verifies");
    // A fresh ceremony has a different challenge, so the captured
    // response fails against it.
    let (_options, pending) = login_options(&passkeys);
    let result = passkeys
        .authentication()
        .finish(pending, &response, &stored);
    assert_eq!(
        result.err(),
        Some(PasskeyError::VerificationFailed("challenge_mismatch"))
    );
}

#[test]
fn wrong_origin_rp_and_type_are_refused() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-origin-001");
    let (handle, stored) = register(&passkeys, &fake);

    for (origin, rp_id, reason) in [
        ("https://evil.example.net", "example.com", "origin_mismatch"),
        ("https://www.example.com", "example.com", "origin_mismatch"),
        (
            "https://example.com",
            "evil.example.net",
            "rp_id_hash_mismatch",
        ),
    ] {
        let (options, pending) = login_options(&passkeys);
        let challenge = options["challenge"].as_str().expect("challenge").to_owned();
        let response = fake.authentication_response_for(&challenge, origin, rp_id, Some(&handle));
        assert_eq!(
            passkeys
                .authentication()
                .finish(pending, &response, &stored)
                .err(),
            Some(PasskeyError::VerificationFailed(reason)),
            "origin={origin} rp={rp_id}"
        );
    }

    // A registration response cannot be finished as a login.
    let (options, pending) = login_options(&passkeys);
    let response = fake.registration_response(&options);
    assert!(passkeys
        .authentication()
        .finish(pending, &response, &stored)
        .is_err());
}

#[test]
fn cross_origin_and_missing_flags_are_refused() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-flags-0001");
    let (handle, stored) = register(&passkeys, &fake);

    // crossOrigin true.
    let (options, pending) = login_options(&passkeys);
    let challenge = options["challenge"].as_str().expect("challenge");
    let client_data = format!(
        "{{\"type\":\"webauthn.get\",\"challenge\":\"{challenge}\",\"origin\":\"https://example.com\",\"crossOrigin\":true}}"
    );
    let mut response = fake.authentication_response(&options, Some(&handle));
    response["response"]["clientDataJSON"] = json!(b64(client_data.as_bytes()));
    assert_eq!(
        passkeys
            .authentication()
            .finish(pending, &response, &stored)
            .err(),
        Some(PasskeyError::VerificationFailed("cross_origin"))
    );

    // Presence without verification, when verification is required.
    fake.flags = 0x01;
    let (options, pending) = login_options(&passkeys);
    let response = fake.authentication_response(&options, Some(&handle));
    assert_eq!(
        passkeys
            .authentication()
            .finish(pending, &response, &stored)
            .err(),
        Some(PasskeyError::VerificationFailed(
            "user_verification_missing"
        ))
    );

    // No presence at all.
    fake.flags = 0x04;
    let (options, pending) = login_options(&passkeys);
    let response = fake.authentication_response(&options, Some(&handle));
    assert_eq!(
        passkeys
            .authentication()
            .finish(pending, &response, &stored)
            .err(),
        Some(PasskeyError::VerificationFailed("user_presence_missing"))
    );

    // Reserved flag bit, and backup state without eligibility.
    for flags in [0x01 | 0x04 | 0x02, 0x01 | 0x04 | 0x10] {
        fake.flags = flags;
        let (options, pending) = login_options(&passkeys);
        let response = fake.authentication_response(&options, Some(&handle));
        assert!(
            passkeys
                .authentication()
                .finish(pending, &response, &stored)
                .is_err(),
            "flags={flags:#x}"
        );
    }
}

#[test]
fn tampered_signature_and_auth_data_are_refused() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::eddsa(b"credential-tamper-001");
    let (handle, stored) = register(&passkeys, &fake);
    let (options, pending) = login_options(&passkeys);
    let mut response = fake.authentication_response(&options, Some(&handle));
    // Flip the counter inside authData after signing.
    let mut auth_data = fake.auth_data("example.com", false);
    auth_data[36] = 99;
    response["response"]["authenticatorData"] = json!(b64(&auth_data));
    assert_eq!(
        passkeys
            .authentication()
            .finish(pending, &response, &stored)
            .err(),
        Some(PasskeyError::VerificationFailed("signature_invalid"))
    );
}

#[test]
fn counter_rollback_is_clone_detection() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-clone-0001");
    fake.sign_count = 10;
    let (handle, stored) = register(&passkeys, &fake);
    // The clone answers with the same counter the server last saw.
    fake.sign_count = 9; // finish() will see 10 after the fake increments... see below
    let (options, pending) = login_options(&passkeys);
    let response = fake.authentication_response(&options, Some(&handle));
    // Fake incremented 9 to 10; stored is 10; 10 <= 10 is a clone.
    assert_eq!(
        passkeys
            .authentication()
            .finish(pending, &response, &stored)
            .err(),
        Some(PasskeyError::CloneDetected {
            credential_id: stored.id.clone()
        })
    );
}

#[test]
fn user_handle_mismatch_and_allow_list_are_enforced() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-handle-001");
    let (_handle, stored) = register(&passkeys, &fake);
    let other = UserHandle::generate();
    let (options, pending) = login_options(&passkeys);
    let response = fake.authentication_response(&options, Some(&other));
    assert_eq!(
        passkeys
            .authentication()
            .finish(pending, &response, &stored)
            .err(),
        Some(PasskeyError::VerificationFailed("user_handle_mismatch"))
    );

    // A valid credential outside the allowed list is refused.
    let mut second = FakeCredential::es256(b"credential-handle-002");
    let (second_handle, second_stored) = register(&passkeys, &second);
    let (options, pending) = passkeys
        .authentication()
        .options(AuthenticationOptions::new().allow_credentials(std::slice::from_ref(&stored)))
        .expect("options");
    let response = second.authentication_response(&options, Some(&second_handle));
    assert_eq!(
        passkeys
            .authentication()
            .finish(pending, &response, &second_stored)
            .err(),
        Some(PasskeyError::UnknownCredential)
    );
}

#[test]
fn duplicate_registration_and_limit_are_refused() {
    let passkeys = passkeys();
    let fake = FakeCredential::es256(b"credential-dupe-00001");
    let (_handle, stored) = register(&passkeys, &fake);

    // Same credential, different account: still refused.
    let user = PasskeyUser::new(UserHandle::generate(), "eve@example.com", "Eve").expect("user");
    let (options, pending) = passkeys
        .registration()
        .options(RegistrationOptions::new(user))
        .expect("options");
    let response = fake.registration_response(&options);
    assert_eq!(
        passkeys
            .registration()
            .finish(pending, &response, [stored.id.as_str()], 0, "Stolen")
            .err(),
        Some(PasskeyError::CredentialAlreadyRegistered)
    );

    // At the configured limit (10 by default).
    let user = PasskeyUser::new(UserHandle::generate(), "ada@example.com", "Ada").expect("user");
    let (options, pending) = passkeys
        .registration()
        .options(RegistrationOptions::new(user))
        .expect("options");
    let response = FakeCredential::es256(b"credential-limit-0001").registration_response(&options);
    assert_eq!(
        passkeys
            .registration()
            .finish(pending, &response, [], 10, "One too many")
            .err(),
        Some(PasskeyError::CredentialLimitReached)
    );
}

#[test]
fn malformed_attestation_shapes_are_refused() {
    let passkeys = passkeys();
    let fake = FakeCredential::es256(b"credential-cbor-00001");

    let attempt = |attestation: Vec<u8>| {
        let user =
            PasskeyUser::new(UserHandle::generate(), "ada@example.com", "Ada").expect("user");
        let (options, pending) = passkeys
            .registration()
            .options(RegistrationOptions::new(user))
            .expect("options");
        let challenge = options["challenge"].as_str().expect("challenge");
        let client_data = fake.client_data("webauthn.create", challenge, "https://example.com");
        let response = json!({
            "id": fake.id_b64(),
            "rawId": fake.id_b64(),
            "type": "public-key",
            "response": {
                "clientDataJSON": b64(&client_data),
                "attestationObject": b64(&attestation),
            },
        });
        passkeys
            .registration()
            .finish(pending, &response, [], 0, "Test")
            .err()
    };

    let auth_data = fake.auth_data("example.com", true);
    let build = |fmt: &str, statement_items: u64, auth: &[u8]| {
        let mut out = Vec::new();
        cbor_head(&mut out, 5, 3);
        cbor_text(&mut out, "fmt");
        cbor_text(&mut out, fmt);
        cbor_text(&mut out, "attStmt");
        cbor_head(&mut out, 5, statement_items);
        if statement_items > 0 {
            cbor_text(&mut out, "sig");
            cbor_bytes(&mut out, b"forged");
        }
        cbor_text(&mut out, "authData");
        cbor_bytes(&mut out, auth);
        out
    };

    // Packed attestation we cannot verify is refused, not trusted.
    assert_eq!(
        attempt(build("packed", 1, &auth_data)),
        Some(PasskeyError::VerificationFailed(
            "attestation_format_unsupported"
        ))
    );
    // "none" with a statement is inconsistent.
    assert!(attempt(build("none", 1, &auth_data)).is_some());
    // Trailing bytes after the attestation object.
    let mut trailing = build("none", 0, &auth_data);
    trailing.push(0x00);
    assert!(attempt(trailing).is_some());
    // Duplicate map keys.
    let mut duplicate = Vec::new();
    cbor_head(&mut duplicate, 5, 4);
    cbor_text(&mut duplicate, "fmt");
    cbor_text(&mut duplicate, "none");
    cbor_text(&mut duplicate, "fmt");
    cbor_text(&mut duplicate, "none");
    cbor_text(&mut duplicate, "attStmt");
    cbor_head(&mut duplicate, 5, 0);
    cbor_text(&mut duplicate, "authData");
    cbor_bytes(&mut duplicate, &auth_data);
    assert!(attempt(duplicate).is_some());
    // Indefinite-length map.
    let mut indefinite = vec![0xbf];
    cbor_text(&mut indefinite, "fmt");
    cbor_text(&mut indefinite, "none");
    indefinite.push(0xff);
    assert!(attempt(indefinite).is_some());
    // Deeply nested arrays.
    let mut nested = vec![0x81; 64];
    nested.push(0x00);
    assert!(attempt(nested).is_some());
    // A length prefix claiming far more than the input holds.
    let mut huge = Vec::new();
    cbor_head(&mut huge, 2, 1_000_000);
    huge.extend_from_slice(b"short");
    assert!(attempt(huge).is_some());
    // Truncated authData inside a well-formed object.
    assert!(attempt(build("none", 0, &auth_data[..20])).is_some());
}

#[test]
fn unsupported_cose_algorithm_is_refused() {
    let passkeys = passkeys();
    let fake = FakeCredential::es256(b"credential-alg-000001");
    // Rewrite the COSE key as RS256 (kty 3, alg -257) inside
    // otherwise genuine authData.
    let mut cose = Vec::new();
    cbor_head(&mut cose, 5, 3);
    cbor_int(&mut cose, 1);
    cbor_int(&mut cose, 3);
    cbor_int(&mut cose, 3);
    cbor_int(&mut cose, -257);
    cbor_int(&mut cose, -1);
    cbor_bytes(&mut cose, &[1, 2, 3]);
    let mut auth_data = Vec::new();
    auth_data.extend_from_slice(&fake.auth_data("example.com", true)[..37]);
    auth_data.extend_from_slice(&[0u8; 16]);
    auth_data.extend_from_slice(&(fake.credential_id.len() as u16).to_be_bytes());
    auth_data.extend_from_slice(&fake.credential_id);
    auth_data.extend_from_slice(&cose);

    let user = PasskeyUser::new(UserHandle::generate(), "ada@example.com", "Ada").expect("user");
    let (options, pending) = passkeys
        .registration()
        .options(RegistrationOptions::new(user))
        .expect("options");
    let challenge = options["challenge"].as_str().expect("challenge");
    let client_data = fake.client_data("webauthn.create", challenge, "https://example.com");
    let mut attestation = Vec::new();
    cbor_head(&mut attestation, 5, 3);
    cbor_text(&mut attestation, "fmt");
    cbor_text(&mut attestation, "none");
    cbor_text(&mut attestation, "attStmt");
    cbor_head(&mut attestation, 5, 0);
    cbor_text(&mut attestation, "authData");
    cbor_bytes(&mut attestation, &auth_data);
    let response = json!({
        "id": fake.id_b64(),
        "type": "public-key",
        "response": {
            "clientDataJSON": b64(&client_data),
            "attestationObject": b64(&attestation),
        },
    });
    assert_eq!(
        passkeys
            .registration()
            .finish(pending, &response, [], 0, "Test")
            .err(),
        Some(PasskeyError::UnsupportedAlgorithm)
    );
}

#[test]
fn oversized_and_noncanonical_fields_are_refused() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-size-00001");
    let (handle, stored) = register(&passkeys, &fake);
    let (options, _pending) = login_options(&passkeys);
    let good = fake.authentication_response(&options, Some(&handle));

    for (field, value) in [
        ("signature", "A".repeat(100_000)),
        ("authenticatorData", "A".repeat(100_000)),
        ("clientDataJSON", "A".repeat(100_000)),
        // Standard-alphabet base64 and padding are not base64url.
        ("signature", "ab+cd/ef==".to_owned()),
        ("signature", String::new()),
    ] {
        let (_options, pending) = login_options(&passkeys);
        let mut response = good.clone();
        response["response"][field] = json!(value);
        assert!(
            passkeys
                .authentication()
                .finish(pending, &response, &stored)
                .is_err(),
            "field={field}"
        );
    }

    // rawId disagreeing with id.
    let (_options, pending) = login_options(&passkeys);
    let mut response = good.clone();
    response["rawId"] = json!(b64(b"some-other-credential"));
    assert!(passkeys
        .authentication()
        .finish(pending, &response, &stored)
        .is_err());
}

#[test]
fn expired_and_garbage_pending_ceremonies_are_refused() {
    assert_eq!(
        PendingAuthentication::from_json("not json").err(),
        Some(PasskeyError::ChallengeExpired)
    );
    assert_eq!(
        PendingAuthentication::from_json(&"x".repeat(100_000)).err(),
        Some(PasskeyError::ChallengeExpired)
    );
    let passkeys = passkeys();
    let (_options, pending) = login_options(&passkeys);
    let mut saved: Value =
        serde_json::from_str(&pending.to_json().expect("serialize")).expect("json");
    saved["expires_at"] = json!(1);
    assert_eq!(
        PendingAuthentication::from_json(&saved.to_string()).err(),
        Some(PasskeyError::ChallengeExpired)
    );
}

#[test]
fn tampered_stored_credential_fails_closed() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-row-000001");
    let (handle, stored) = register(&passkeys, &fake);
    let (options, pending) = login_options(&passkeys);
    let response = fake.authentication_response(&options, Some(&handle));
    let mut tampered = stored.clone();
    tampered.public_key = b64(&[0x04; 10]);
    assert!(passkeys
        .authentication()
        .finish(pending, &response, &tampered)
        .is_err());
}

/// Security audit 2026-12-23: backup eligibility is a property of
/// the credential and must not flip between registration and
/// authentication; a device-bound credential that suddenly claims
/// to be synced is a clone/export signal.
#[test]
fn backup_eligibility_flip_is_refused() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::eddsa(b"credential-beflip-001");
    // Registered device-bound: UP | UV, no BE/BS.
    let (handle, stored) = register(&passkeys, &fake);
    assert!(!stored.backup_eligible);
    // The same key now claims BE | BS.
    fake.flags = 0x01 | 0x04 | 0x08 | 0x10;
    let (options, pending) = login_options(&passkeys);
    let response = fake.authentication_response(&options, Some(&handle));
    assert!(passkeys
        .authentication()
        .finish(pending, &response, &stored)
        .is_err());
}

/// Security audit 2026-12-23: a per-ceremony timeout override
/// cannot leave the validated configuration range.
#[test]
fn timeout_override_is_bounded() {
    let passkeys = passkeys();
    for timeout in [0, 1, u64::MAX] {
        assert!(passkeys
            .authentication()
            .options(AuthenticationOptions::new().timeout_ms(timeout))
            .is_err());
        let handle = UserHandle::generate();
        let user = PasskeyUser::new(handle, "ada@example.com", "Ada").unwrap();
        assert!(passkeys
            .registration()
            .options(RegistrationOptions::new(user).timeout_ms(timeout))
            .is_err());
    }
}

/// Security audit 2026-12-23: a pending ceremony restored from
/// storage cannot carry a far-future expiry, and its Debug form
/// does not carry the challenge.
#[test]
fn pending_ceremony_expiry_and_debug_are_bounded() {
    let passkeys = passkeys();
    let (options, pending) = login_options(&passkeys);
    let challenge = options["challenge"].as_str().unwrap().to_owned();
    assert!(!format!("{pending:?}").contains(&challenge));

    let mut saved: Value = serde_json::from_str(&pending.to_json().unwrap()).unwrap();
    saved["expires_at"] = json!(u64::MAX);
    assert!(PendingAuthentication::from_json(&saved.to_string()).is_err());
}

/// Security audit 2026-12-23: the in-memory store's update cannot
/// swap key material or rewind the signature counter for an
/// existing credential.
#[test]
fn memory_store_update_cannot_swap_keys_or_rewind_counter() {
    use rupirate_passkeys::MemoryCredentials;
    let passkeys = passkeys();
    let fake = FakeCredential::es256(b"credential-memswap-01");
    let (_handle, stored) = register(&passkeys, &fake);
    let other_fake = FakeCredential::es256(b"credential-memswap-02");
    let (_other_handle, other) = register(&passkeys, &other_fake);

    let store = MemoryCredentials::new();
    let mut row = stored.clone();
    row.sign_count = 10;
    store.insert(row).unwrap();

    let mut swapped = stored.clone();
    swapped.public_key = other.public_key.clone();
    swapped.sign_count = 11;
    assert!(store.update(swapped).is_err());

    let mut rewound = stored.clone();
    rewound.sign_count = 0;
    assert!(store.update(rewound).is_err());
}

/// Security audit 2026-12-23: an oversized response document is
/// refused before it is cloned and deserialized field by field.
#[test]
fn oversized_response_is_refused() {
    let passkeys = passkeys();
    let mut fake = FakeCredential::es256(b"credential-oversize-1");
    let (handle, stored) = register(&passkeys, &fake);
    let (options, pending) = login_options(&passkeys);
    let mut response = fake.authentication_response(&options, Some(&handle));
    response["clientExtensionResults"] = json!({ "blob": "x".repeat(500_000) });
    assert!(passkeys
        .authentication()
        .finish(pending, &response, &stored)
        .is_err());
}
