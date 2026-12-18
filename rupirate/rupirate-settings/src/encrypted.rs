//! Encrypted settings values.
//!
//! A setting stored with [`Settings::set_encrypted`](crate::Settings::set_encrypted)
//! is encrypted with the application's key (`APP_KEY`, via
//! `laravel::crypt`) and stored as a one-key JSON object:
//!
//! ```json
//! {"__rupirate_encrypted": "<ciphertext>"}
//! ```
//!
//! The marker keeps ciphertext recognizable so reads never mistake it
//! for a plain value: `get` on an encrypted key fails with a type
//! error, `all` returns the marker object (never plaintext), and the
//! console commands print `[encrypted]` instead of the value. A plain
//! object that happens to have exactly this one key is treated as
//! encrypted; that shape is reserved, so do not store it by hand.
//!
//! Decryption tries the current key, then each key in
//! `APP_PREVIOUS_KEYS`, so rotating `APP_KEY` keeps old values
//! readable until they are re-saved. Encrypting the same value twice
//! gives different ciphertexts, so the database can't be filtered by
//! an encrypted value.

use serde_json::{Map, Value};

use crate::settings::SettingsError;

/// The marker key in the stored JSON object. Reserved: do not store a
/// plain object with exactly this one key.
pub const ENCRYPTED_MARKER: &str = "__rupirate_encrypted";

/// Wrap ciphertext in its marker object for storage.
pub(crate) fn wrap(ciphertext: String) -> Value {
    let mut map = Map::with_capacity(1);
    map.insert(ENCRYPTED_MARKER.to_owned(), Value::String(ciphertext));
    Value::Object(map)
}

/// The ciphertext inside a stored value, or `None` when the value is
/// not an encrypted marker.
pub(crate) fn unwrap(value: &Value) -> Option<&str> {
    let map = value.as_object()?;
    if map.len() != 1 {
        return None;
    }
    map.get(ENCRYPTED_MARKER)?.as_str()
}

/// Whether `value` is an encrypted marker.
pub(crate) fn is_encrypted_value(value: &Value) -> bool {
    unwrap(value).is_some()
}

/// Encrypt a JSON value for storage.
///
/// Returns [`SettingsError::EncryptionUnavailable`] outside the
/// application (`crypt::encrypt_string` panics there, so this checks
/// for a context first).
pub(crate) fn encrypt_value(value: &Value) -> Result<Value, SettingsError> {
    if laravel::context::Context::current().is_none() {
        return Err(SettingsError::EncryptionUnavailable(
            "encryption needs an application context (a request, a command, or app.scope); \
             a Settings service built outside the app cannot encrypt"
                .to_owned(),
        ));
    }
    let json = serde_json::to_string(value).map_err(|_| {
        SettingsError::EncryptionUnavailable(
            "value can't be stored as JSON, so it can't be encrypted".to_owned(),
        )
    })?;
    let ciphertext = laravel::crypt::encrypt_string(&json).map_err(|error| {
        SettingsError::EncryptionUnavailable(format!("encryption failed: {error}"))
    })?;
    Ok(wrap(ciphertext))
}

/// Decrypt a stored marker object back to its JSON value.
///
/// Fails with [`SettingsError::NotEncrypted`] when the value isn't a
/// marker, and with [`SettingsError::EncryptionUnavailable`] when there
/// is no application context or the ciphertext can't be decrypted
/// (tampered with, or encrypted with a key you no longer have).
pub(crate) fn decrypt_value(key: &str, value: &Value) -> Result<Value, SettingsError> {
    let ciphertext = unwrap(value).ok_or_else(|| SettingsError::NotEncrypted(key.to_owned()))?;
    if laravel::context::Context::current().is_none() {
        return Err(SettingsError::EncryptionUnavailable(
            "decryption needs an application context (a request, a command, or app.scope); \
             a Settings service built outside the app cannot decrypt"
                .to_owned(),
        ));
    }
    let json = laravel::crypt::decrypt_string(ciphertext).map_err(|_| {
        SettingsError::EncryptionUnavailable(
            "value can't be decrypted: it was tampered with, or encrypted with a key you no longer have"
                .to_owned(),
        )
    })?;
    serde_json::from_str(&json).map_err(|_| {
        SettingsError::EncryptionUnavailable(
            "decrypted value isn't valid JSON; the stored ciphertext is corrupt".to_owned(),
        )
    })
}
