//! A software authenticator for tests: real ES256 and Ed25519 keys
//! from ring, real CBOR attestation objects, real signatures. It
//! proves the verification steps against genuine cryptographic
//! material; it does not prove any physical authenticator or
//! browser behaves, which no test here can.

use ring::digest::{digest, SHA256};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use rupirate_passkeys::{
    PasskeyUser, Passkeys, PasskeysConfig, RegistrationOptions, StoredCredential, UserHandle,
};
use serde_json::{json, Value};

pub const RP_ID: &str = "example.com";
pub const ORIGIN: &str = "https://example.com";

pub fn passkeys() -> Passkeys {
    let config = PasskeysConfig {
        rp_id: RP_ID.to_owned(),
        rp_name: "Example".to_owned(),
        origins: ORIGIN.to_owned(),
        ..PasskeysConfig::default()
    };
    Passkeys::new(&config).expect("valid test configuration")
}

pub fn b64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut buf = [0u8; 3];
        buf[..chunk.len()].copy_from_slice(chunk);
        let n = u32::from_be_bytes([0, buf[0], buf[1], buf[2]]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

// Minimal canonical CBOR encoding for the shapes an authenticator emits.
pub fn cbor_head(out: &mut Vec<u8>, major: u8, value: u64) {
    let major = major << 5;
    if value < 24 {
        out.push(major | value as u8);
    } else if value <= u64::from(u8::MAX) {
        out.push(major | 24);
        out.push(value as u8);
    } else if value <= u64::from(u16::MAX) {
        out.push(major | 25);
        out.extend_from_slice(&(value as u16).to_be_bytes());
    } else {
        out.push(major | 26);
        out.extend_from_slice(&(value as u32).to_be_bytes());
    }
}

pub fn cbor_int(out: &mut Vec<u8>, value: i64) {
    if value >= 0 {
        cbor_head(out, 0, value as u64);
    } else {
        cbor_head(out, 1, (-1 - value) as u64);
    }
}

pub fn cbor_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    cbor_head(out, 2, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

pub fn cbor_text(out: &mut Vec<u8>, text: &str) {
    cbor_head(out, 3, text.len() as u64);
    out.extend_from_slice(text.as_bytes());
}

enum Key {
    Es256(EcdsaKeyPair),
    EdDsa(Ed25519KeyPair),
}

/// One credential on a fake authenticator.
pub struct FakeCredential {
    key: Key,
    pub credential_id: Vec<u8>,
    pub sign_count: u32,
    pub flags: u8,
}

impl FakeCredential {
    pub fn es256(credential_id: &[u8]) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).expect("keygen");
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng)
            .expect("key parse");
        Self {
            key: Key::Es256(key),
            credential_id: credential_id.to_vec(),
            sign_count: 0,
            // UP | UV | BE | BS, a synced passkey.
            flags: 0x01 | 0x04 | 0x08 | 0x10,
        }
    }

    pub fn eddsa(credential_id: &[u8]) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("keygen");
        let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("key parse");
        Self {
            key: Key::EdDsa(key),
            credential_id: credential_id.to_vec(),
            sign_count: 0,
            flags: 0x01 | 0x04,
        }
    }

    pub fn id_b64(&self) -> String {
        b64(&self.credential_id)
    }

    fn cose_key(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match &self.key {
            Key::Es256(key) => {
                let public = key.public_key().as_ref();
                cbor_head(&mut out, 5, 5);
                cbor_int(&mut out, 1);
                cbor_int(&mut out, 2);
                cbor_int(&mut out, 3);
                cbor_int(&mut out, -7);
                cbor_int(&mut out, -1);
                cbor_int(&mut out, 1);
                cbor_int(&mut out, -2);
                cbor_bytes(&mut out, &public[1..33]);
                cbor_int(&mut out, -3);
                cbor_bytes(&mut out, &public[33..65]);
            }
            Key::EdDsa(key) => {
                cbor_head(&mut out, 5, 4);
                cbor_int(&mut out, 1);
                cbor_int(&mut out, 1);
                cbor_int(&mut out, 3);
                cbor_int(&mut out, -8);
                cbor_int(&mut out, -1);
                cbor_int(&mut out, 6);
                cbor_int(&mut out, -2);
                cbor_bytes(&mut out, key.public_key().as_ref());
            }
        }
        out
    }

    pub fn auth_data(&self, rp_id: &str, attested: bool) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(digest(&SHA256, rp_id.as_bytes()).as_ref());
        let mut flags = self.flags;
        if attested {
            flags |= 0x40;
        }
        out.push(flags);
        out.extend_from_slice(&self.sign_count.to_be_bytes());
        if attested {
            out.extend_from_slice(&[0u8; 16]);
            out.extend_from_slice(&(self.credential_id.len() as u16).to_be_bytes());
            out.extend_from_slice(&self.credential_id);
            out.extend_from_slice(&self.cose_key());
        }
        out
    }

    pub fn client_data(&self, kind: &str, challenge: &str, origin: &str) -> Vec<u8> {
        format!(
            "{{\"type\":\"{kind}\",\"challenge\":\"{challenge}\",\"origin\":\"{origin}\",\"crossOrigin\":false}}"
        )
        .into_bytes()
    }

    /// A registration response for the given options JSON.
    pub fn registration_response(&self, options: &Value) -> Value {
        let challenge = options["challenge"].as_str().expect("challenge");
        self.registration_response_for(challenge, ORIGIN, RP_ID)
    }

    pub fn registration_response_for(&self, challenge: &str, origin: &str, rp_id: &str) -> Value {
        let client_data = self.client_data("webauthn.create", challenge, origin);
        let auth_data = self.auth_data(rp_id, true);
        let mut attestation = Vec::new();
        cbor_head(&mut attestation, 5, 3);
        cbor_text(&mut attestation, "fmt");
        cbor_text(&mut attestation, "none");
        cbor_text(&mut attestation, "attStmt");
        cbor_head(&mut attestation, 5, 0);
        cbor_text(&mut attestation, "authData");
        cbor_bytes(&mut attestation, &auth_data);
        json!({
            "id": self.id_b64(),
            "rawId": self.id_b64(),
            "type": "public-key",
            "response": {
                "clientDataJSON": b64(&client_data),
                "attestationObject": b64(&attestation),
                "transports": ["internal", "hybrid"],
            },
            "authenticatorAttachment": "platform",
            "clientExtensionResults": {},
        })
    }

    fn sign(&self, message: &[u8]) -> Vec<u8> {
        match &self.key {
            Key::Es256(key) => key
                .sign(&SystemRandom::new(), message)
                .expect("sign")
                .as_ref()
                .to_vec(),
            Key::EdDsa(key) => key.sign(message).as_ref().to_vec(),
        }
    }

    /// An authentication response for the given options JSON.
    pub fn authentication_response(
        &mut self,
        options: &Value,
        user_handle: Option<&UserHandle>,
    ) -> Value {
        let challenge = options["challenge"].as_str().expect("challenge").to_owned();
        self.authentication_response_for(&challenge, ORIGIN, RP_ID, user_handle)
    }

    pub fn authentication_response_for(
        &mut self,
        challenge: &str,
        origin: &str,
        rp_id: &str,
        user_handle: Option<&UserHandle>,
    ) -> Value {
        if self.sign_count > 0 {
            self.sign_count += 1;
        }
        let client_data = self.client_data("webauthn.get", challenge, origin);
        let auth_data = self.auth_data(rp_id, false);
        let mut message = auth_data.clone();
        message.extend_from_slice(digest(&SHA256, &client_data).as_ref());
        let signature = self.sign(&message);
        json!({
            "id": self.id_b64(),
            "rawId": self.id_b64(),
            "type": "public-key",
            "response": {
                "clientDataJSON": b64(&client_data),
                "authenticatorData": b64(&auth_data),
                "signature": b64(&signature),
                "userHandle": user_handle.map(|h| h.as_str()),
            },
            "clientExtensionResults": {},
        })
    }
}

/// Register `fake` for a fresh account and return everything.
pub fn register(passkeys: &Passkeys, fake: &FakeCredential) -> (UserHandle, StoredCredential) {
    let handle = UserHandle::generate();
    let user = PasskeyUser::new(handle.clone(), "ada@example.com", "Ada").expect("user");
    let (options, pending) = passkeys
        .registration()
        .options(RegistrationOptions::new(user))
        .expect("options");
    let response = fake.registration_response(&options);
    let stored = passkeys
        .registration()
        .finish(pending, &response, [], 0, "Test device")
        .expect("registration finishes");
    (handle, stored)
}
